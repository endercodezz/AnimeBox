//! Управление плеером на настоящем libmpv, но без окна, видеокарты и интернета.

#[path = "../src/player.rs"]
mod player;

use std::{
    sync::mpsc::{Receiver, channel},
    time::{Duration, Instant},
};

use libmpv2::Mpv;
use player::{Player, PlayerEvent, common_options};

const MINUTE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/test/media/h264.mp4");
const SHORT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/test/media/hevc10.mkv");
const TIMEOUT: Duration = Duration::from_secs(20);

/// Останавливает mpv в конце теста, даже если тест упал.
struct Running(Player);

impl std::ops::Deref for Running {
    type Target = Player;

    fn deref(&self) -> &Player {
        &self.0
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.0.stop();
    }
}

fn player() -> (Running, Receiver<PlayerEvent>) {
    let mpv = Mpv::with_initializer(|init| {
        common_options(&init)?;
        init.set_option("vo", "null")?;
        init.set_option("ao", "null")
    })
    .unwrap();
    let (sender, events) = channel();
    let player = Player::new(Box::leak(Box::new(mpv)), move |event| {
        sender.send(event).is_ok()
    })
    .unwrap();
    (Running(player), events)
}

#[track_caller]
fn wait_for(events: &Receiver<PlayerEvent>, expected: impl Fn(&PlayerEvent) -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    let mut seen = Vec::new();
    while let Ok(event) = events.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        if expected(&event) {
            return;
        }
        seen.push(event);
    }
    panic!("событие не пришло; были: {seen:?}");
}

fn loaded(event: &PlayerEvent) -> bool {
    matches!(event, PlayerEvent::Loaded { .. })
}

#[test]
fn file_opened_early_waits_for_video_output() {
    let (player, events) = player();
    player.open(SHORT, "").unwrap();
    player.open(MINUTE, "").unwrap();

    std::thread::sleep(Duration::from_millis(500));
    assert!(
        !events.try_iter().any(|event| loaded(&event)),
        "файл открылся до готовности вывода"
    );

    player.mark_ready().unwrap();
    wait_for(&events, loaded);
    // Открыться должна последняя просьба, а не первая.
    assert_eq!(player.snapshot().duration, 60.0);
}

#[test]
fn file_opens_at_once_when_output_is_ready() {
    let (player, events) = player();
    player.mark_ready().unwrap();
    player.open(SHORT, "").unwrap();
    wait_for(&events, loaded);
    assert_eq!(player.snapshot().duration, 20.0);
}

#[test]
fn pause_toggles_and_new_file_resumes() {
    let (player, events) = player();
    player.mark_ready().unwrap();
    player.open(MINUTE, "").unwrap();
    wait_for(&events, loaded);

    player.toggle_pause().unwrap();
    wait_for(&events, |e| matches!(e, PlayerEvent::Pause { value: true }));
    assert!(player.snapshot().pause);

    player.open(SHORT, "").unwrap();
    wait_for(&events, loaded);
    assert!(!player.snapshot().pause, "новый файл остался на паузе");
}

#[test]
fn seek_moves_both_ways() {
    let (player, events) = player();
    player.mark_ready().unwrap();
    player.open(MINUTE, "").unwrap();
    wait_for(&events, loaded);
    player.toggle_pause().unwrap();

    player.seek(20.0).unwrap();
    wait_for(&events, loaded);
    let forward = player.snapshot().time;
    assert!((20.0..25.0).contains(&forward), "время {forward}");

    player.seek(-10.0).unwrap();
    wait_for(&events, loaded);
    let back = player.snapshot().time;
    assert!((forward - back - 10.0).abs() < 0.1, "{forward} -> {back}");
}

#[test]
fn missing_file_reports_error_and_player_survives() {
    let (player, events) = player();
    player.mark_ready().unwrap();
    player.open("нет-такого-файла.mkv", "").unwrap();
    wait_for(&events, |e| matches!(e, PlayerEvent::Error { .. }));

    player.open(MINUTE, "").unwrap();
    wait_for(&events, loaded);
}
