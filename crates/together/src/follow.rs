//! Как догнать комнату незаметно для зрителя.

/// Дальше этого догоняем перемоткой: скоростью было бы слишком долго.
const JUMP: f64 = 2.0;
/// Большую разницу уже слышно, если друзья одновременно созвонились. Между двумя людьми она может быть вдвое больше.
const START: f64 = 0.08;
const STOP: f64 = 0.03;
/// На столько можно изменить скорость, не испортив звук.
const MAX_NUDGE: f64 = 0.08;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Follow {
    Seek(f64),
    /// Скорость с поправкой.
    Speed(f64),
}

/// `behind` — на сколько секунд плеер отстал. `nudging` — уже догоняем скоростью.
pub fn follow(target: f64, time: f64, speed: f64, nudging: bool) -> Follow {
    let behind = target - time;
    if behind.abs() > JUMP {
        return Follow::Seek(target);
    }
    if behind.abs() < if nudging { STOP } else { START } {
        return Follow::Speed(speed);
    }
    let nudge = (behind * 0.25).clamp(-MAX_NUDGE, MAX_NUDGE);
    // Совсем маленькая поправка догоняла бы минутами.
    let nudge = if nudge.abs() < 0.02 { 0.02_f64.copysign(nudge) } else { nudge };
    Follow::Speed(speed * (1.0 + nudge))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_gap_closes_without_a_jump() {
        for gap in [-1.9, -0.5, 0.2, 1.5] {
            let (mut time, mut speed, mut worst) = (100.0 - gap, 1.0, 0.0_f64);
            for step in 0..240 {
                let target = 100.0 + f64::from(step) * 0.25;
                match follow(target, time, 1.0, speed != 1.0) {
                    Follow::Speed(value) => speed = value,
                    Follow::Seek(_) => panic!("лишняя перемотка при {gap}"),
                }
                worst = worst.max((speed - 1.0).abs());
                time += 0.25 * speed;
            }
            assert!((160.0 - time).abs() < 0.1, "{gap}: осталось {}", 160.0 - time);
            assert_eq!(speed, 1.0);
            assert!(worst <= MAX_NUDGE + 1e-9);
        }
    }

    #[test]
    fn big_gap_needs_a_jump() {
        assert_eq!(follow(500.0, 100.0, 1.0, false), Follow::Seek(500.0));
        assert_eq!(follow(100.0, 100.05, 1.5, false), Follow::Speed(1.5));
    }
}
