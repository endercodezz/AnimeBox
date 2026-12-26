//! Проверка собранного прототипа: настоящее окно, снимки экрана и клики мышью.
//!
//!     cargo test --test window
//!
//! На Windows проверки занимают экран и мышь, поэтому включаются отдельно: `-- --include-ignored`.
//! На Linux экран виртуальный и работе не мешает.
//! Снимки упавших проверок — в `target/screenshots`.

#[path = "window/app.rs"]
mod app;
#[path = "window/picture.rs"]
mod picture;
#[path = "window/screen.rs"]
mod screen;
#[path = "window/server.rs"]
mod server;

use std::{thread, time::Duration};

use app::App;
use picture::STRIPES;
use screen::Screen;

/// Каждая проверка идёт на каждом виде экрана.
macro_rules! checks {
    ($($screen:ident: $($check:ident)*;)*) => {$(
        mod $screen {
            $(
                #[test]
                #[cfg_attr(windows, ignore = "займёт экран и мышь")]
                fn $check() {
                    super::$check(&mut super::App::new(super::screen::$screen(), stringify!($screen), stringify!($check)));
                }
            )*
        }
    )*};
}

macro_rules! on_screens {
    ($($screen:ident)*) => {
        checks! {$(
            $screen: video_is_under_translucent_panel click_pauses_seeks_and_resumes plays_hevc_10_bit
                plays_hls_with_referrer hls_without_referrer_reports_error;
        )*}
    };
}

#[cfg(windows)]
on_screens!(windows);
#[cfg(target_os = "linux")]
on_screens!(x11 wayland);

const REFERRER: &str = "https://player.example/";

fn media(name: &str) -> String {
    format!("{}/test/media/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn video_is_under_translucent_panel(app: &mut App<impl Screen>) {
    app.launch(&[&media("h264.mp4")]);
    app.wait_for_picture();
    app.close();
}

fn click_pauses_seeks_and_resumes(app: &mut App<impl Screen>) {
    app.launch(&[&media("h264.mp4")]);
    app.wait_for_picture();
    assert!(app.is_moving());

    app.click_pause();
    app.wait("клик не поставил паузу", |app| !app.is_moving());

    let paused = app.middle();
    app.click_back();
    app.wait("перемотка не сменила кадр", |app| app.middle() != paused);
    thread::sleep(Duration::from_secs(1));
    assert!(!app.is_moving(), "перемотка сняла паузу");

    app.click_pause();
    app.wait("повторный клик не продолжил просмотр", App::is_moving);
    app.close();
}

fn plays_hevc_10_bit(app: &mut App<impl Screen>) {
    app.launch(&[&media("hevc10.mkv")]);
    app.wait_for_picture();
    assert!(app.log().contains("HEVC"));
    app.close();
}

fn plays_hls_with_referrer(app: &mut App<impl Screen>) {
    let address = server::start(REFERRER);
    app.launch(&[&format!("{address}/hls/index.m3u8"), REFERRER]);
    app.wait_for_picture();
    app.close();
}

fn hls_without_referrer_reports_error(app: &mut App<impl Screen>) {
    let address = server::start(REFERRER);
    app.launch(&[&format!("{address}/hls/index.m3u8")]);
    app.wait("нет сообщения об ошибке", |app| app.log().contains("ошибка mpv"));
    assert_ne!(app.screenshot().stripes(), STRIPES);
    app.close();
}
