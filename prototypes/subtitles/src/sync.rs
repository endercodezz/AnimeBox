//! Насколько реплики сдвинуты относительно речи в звуке. Идея как у ffsubsync: два графика «говорят или молчат»
//! прикладываем друг к другу с разным сдвигом и ищем лучший.

use crate::ass::Line;

/// Отсчётов в секунду.
pub const RATE: usize = 25;
/// Ищем сдвиг в этих пределах, секунды.
pub const REACH: f64 = 120.0;

#[derive(Clone, Copy, Debug)]
pub struct Fit {
    /// На сколько секунд нужно задержать субтитры.
    pub shift: f64,
    /// Насколько лучший сдвиг выделяется среди остальных, в стандартных отклонениях.
    pub sure: f64,
}

/// `speech` — громкость речи по отсчётам, `range` — какой отрезок субтитров брать, в секундах.
pub fn fit(speech: &[f32], lines: &[Line], range: (f64, f64), around: f64, reach: f64) -> Option<Fit> {
    let rate = RATE as f64;
    let (from, to) = ((range.0 * rate) as i64, (range.1 * rate) as i64);
    let mut talk = vec![0f32; (to - from).max(0) as usize];
    for (start, end) in lines {
        for index in (start * rate) as i64..(end * rate) as i64 {
            if (from..to).contains(&index) {
                talk[(index - from) as usize] = 1.0;
            }
        }
    }
    let share = talk.iter().sum::<f32>() / talk.len().max(1) as f32;
    if !(0.05..0.95).contains(&share) {
        return None;
    }
    let talk = level(&talk, RATE * 60);
    let lags: Vec<i64> = (((around - reach) * rate) as i64..=((around + reach) * rate) as i64).collect();
    let scores: Vec<f32> = lags.iter().map(|lag| correlation(speech, &talk, from + lag)).collect();
    let best = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b]))?;
    // Соседи лучшего сдвига похожи на него, фоном их не считаем.
    let rest: Vec<f32> =
        (0..scores.len()).filter(|i| i.abs_diff(best) > 3 * RATE).map(|i| scores[i]).collect();
    let mean = rest.iter().sum::<f32>() / rest.len() as f32;
    let spread = (rest.iter().map(|s| (s - mean).powi(2)).sum::<f32>() / rest.len() as f32).sqrt();
    Some(Fit { shift: lags[best] as f64 / rate, sure: ((scores[best] - mean) / spread.max(1e-6)) as f64 })
}

fn correlation(speech: &[f32], talk: &[f32], offset: i64) -> f32 {
    let first = (-offset).max(0) as usize;
    let last = talk.len().min((speech.len() as i64 - offset).max(0) as usize);
    if last <= first + RATE * 30 {
        return 0.0;
    }
    let heard = &speech[(first as i64 + offset) as usize..(last as i64 + offset) as usize];
    let (mut product, mut a, mut b) = (0f32, 0f32, 0f32);
    for (x, y) in heard.iter().zip(&talk[first..last]) {
        product += x * y;
        a += x * x;
        b += y * y;
    }
    product / (a * b).sqrt().max(1e-6)
}

/// Убирает медленные изменения: музыку и тихие сцены.
pub fn level(values: &[f32], window: usize) -> Vec<f32> {
    let mut sums = vec![0f64];
    for value in values {
        sums.push(sums[sums.len() - 1] + f64::from(*value));
    }
    (0..values.len())
        .map(|i| {
            let (from, to) = (i.saturating_sub(window / 2), (i + window / 2).min(values.len()));
            values[i] - ((sums[to] - sums[from]) / (to - from).max(1) as f64) as f32
        })
        .collect()
}

/// Моно 8 кГц, 16 бит → громкость по отсчётам, без медленных изменений.
pub fn speech(pcm: &[u8]) -> Vec<f32> {
    let samples: Vec<f32> =
        pcm.as_chunks().0.iter().map(|b| f32::from(i16::from_le_bytes(*b)) / 32768.0).collect();
    let loud: Vec<f32> = samples
        .chunks(8000 / RATE)
        .map(|frame| {
            let power = frame.iter().map(|s| s * s).sum::<f32>() / frame.len() as f32;
            10.0 * (power + 1e-6).log10()
        })
        .collect();
    level(&loud, RATE * 20).into_iter().map(|v| v.clamp(-15.0, 15.0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_shift_is_found() {
        // Реплики неравной длины с неравными паузами, звук отстаёт на 7,4 секунды.
        let mut lines = Vec::new();
        let (mut time, mut seed) = (5.0, 7u32);
        while time < 1200.0 {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            let length = 1.0 + f64::from(seed >> 16 & 31) / 10.0;
            lines.push((time, time + length));
            time += length + 0.5 + f64::from(seed >> 21 & 63) / 10.0;
        }
        let mut heard = vec![0f32; 1300 * RATE];
        for (start, end) in &lines {
            let at = |time: &f64| ((time + 7.4) * RATE as f64) as usize;
            heard[at(start)..at(end)].fill(1.0);
        }
        let fit = fit(&level(&heard, RATE * 20), &lines, (0.0, 1200.0), 0.0, REACH).unwrap();
        assert!((fit.shift - 7.4).abs() < 0.1 && fit.sure > 8.0, "{fit:?}");
    }
}
