//! Прототип: libmpv под прозрачным webview. Проверяет выбранный стек, в приложение не входит.

mod output;
mod player;

use player::Player;
use tauri::{Emitter, Manager, RunEvent, State};

type CommandResult = Result<(), String>;

#[tauri::command]
fn open(player: State<'_, Player>, target: String, referrer: String) -> CommandResult {
    player.open(&target, &referrer).map_err(|e| e.to_string())
}

#[tauri::command]
fn toggle_pause(player: State<'_, Player>) -> CommandResult {
    player.toggle_pause().map_err(|e| e.to_string())
}

#[tauri::command]
fn seek(player: State<'_, Player>, seconds: f64) -> CommandResult {
    player.seek(seconds).map_err(|e| e.to_string())
}

#[tauri::command]
fn snapshot(player: State<'_, Player>) -> player::Snapshot {
    player.snapshot()
}

fn main() -> anyhow::Result<()> {
    tauri::Builder::default()
        .setup(|app| {
            let window = app
                .get_webview_window("main")
                .ok_or("в tauri.conf.json нет окна main")?;
            let mpv = output::create(&window)?;
            let events = app.handle().clone();
            let player = Player::new(mpv, move |event| events.emit("player", event).is_ok())?;

            // Для проверок: video-prototype <файл или ссылка> [referrer]
            let mut args = std::env::args().skip(1);
            if let Some(target) = args.next() {
                player.open(&target, &args.next().unwrap_or_default())?;
            }
            app.manage(player);

            let handle = app.handle().clone();
            output::attach(&window, mpv, move || {
                if let Err(error) = handle.state::<Player>().mark_ready() {
                    eprintln!("не удалось открыть файл: {error}");
                }
            })?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![open, toggle_pause, seek, snapshot])
        .build(tauri::generate_context!())?
        .run(|app, event| {
            if let RunEvent::Exit = event {
                app.state::<Player>().stop();
            }
        });
    Ok(())
}
