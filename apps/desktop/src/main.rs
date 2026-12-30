#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod discord;
mod drop;
mod lan;
mod mcp;
#[cfg(target_os = "macos")]
mod menu;
mod output;
mod player;
mod room;
mod session;
mod update;

use std::path::PathBuf;

use animebox_core::{Core, LOG_FILE, Paths};
use animebox_together::Rooms;
use anyhow::Context;
use discord::Discord;
use lan::Lan;
use mcp::Mcp;
use player::Player;
use session::Session;
use tauri::{App, AppHandle, Emitter, Manager, RunEvent, async_runtime, webview::PageLoadEvent};
use tokio::sync::broadcast::error::RecvError;
use tracing::Level;
use tracing_subscriber::{filter::Targets, layer::SubscriberExt, util::SubscriberInitExt};
use update::Updates;

fn main() -> anyhow::Result<()> {
    let mut builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    {
        builder = builder.menu(menu::create).on_menu_event(menu::on_event);
    }
    // Проверкам нужна отдельная копия рядом с открытым приложением.
    if std::env::var_os("ANIMEBOX_HOME").is_none() {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _, _| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }));
    }
    builder
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .on_page_load(|_, page| {
            if page.event() == PageLoadEvent::Finished {
                tracing::info!("интерфейс загружен");
            }
        })
        .on_window_event(drop::on_event)
        .setup(|app| Ok(setup(app)?))
        .invoke_handler(tauri::generate_handler![
            commands::search,
            commands::discover,
            commands::art,
            commands::title,
            commands::voices,
            commands::play,
            commands::stop,
            commands::pause,
            commands::seek,
            commands::speed,
            commands::audio_track,
            commands::subtitle_track,
            commands::volume,
            commands::download,
            commands::jobs,
            commands::pause_job,
            commands::resume_job,
            commands::remove_job,
            commands::library,
            commands::rescan,
            commands::delete_episode,
            commands::history,
            commands::forget,
            commands::lists,
            commands::set_list,
            commands::mark_watched,
            commands::settings,
            commands::save_settings,
            commands::agent_status,
            commands::agent_answer,
            commands::discord_available,
            commands::show_place,
            commands::room,
            commands::lobbies,
            commands::gather,
            commands::pick_pass,
            commands::open_pass,
            commands::join_room,
            commands::leave_room,
            commands::nearby,
            commands::nearby_role,
            commands::host_nearby,
            commands::enter_nearby,
            commands::cancel_nearby,
            commands::answer_knock,
            commands::shared,
            commands::save_nearby,
            commands::skip_media,
            commands::say,
            commands::sources,
            commands::check_source,
            commands::diagnostics,
            commands::pick_folder,
            commands::import_old,
            commands::update_state,
            commands::check_update,
            commands::updated,
            commands::news_seen,
            commands::restart_to_update,
            commands::open_page,
        ])
        .build(tauri::generate_context!())?
        .run(|app, event| match event {
            RunEvent::ExitRequested { .. } => app.state::<Updates>().closing(),
            RunEvent::Exit => {
                let core = app.state::<Core>();
                app.state::<Session>().next_turn(&core, || ());
                app.state::<Rooms>().leave();
                async_runtime::block_on(app.state::<Lan>().close());
                app.state::<Player>().quit();
                async_runtime::block_on(core.shutdown());
                app.state::<Updates>().install(core.settings().ok());
            }
            _ => {}
        });
    Ok(())
}

fn setup(app: &mut App) -> anyhow::Result<()> {
    let paths = paths(app.handle())?;
    start_log(&paths)?;
    app.manage(Updates::new(app.handle(), &paths.data));
    let core = async_runtime::block_on(async { Core::open(paths) })?;
    commands::allow_posters(app.handle(), &core.settings()?);
    commands::allow_saved_posters(app.handle(), &core);
    commands::allow_arts(app.handle(), &core);
    log_versions(&core);
    app.manage(core.clone());
    app.manage(Session::default());
    app.manage(Discord::new(&core.settings()?));
    app.manage(Lan::default());
    app.manage(Mcp::default());
    app.manage(room::rooms(app.handle()));
    forward_core_events(app.handle().clone(), &core);
    update::watch(app.handle().clone());

    let window = app.get_webview_window("main").context("в tauri.conf.json нет окна main")?;
    let mpv = output::create(&window)?;
    let handle = app.handle().clone();
    app.manage(Player::new(mpv, move |event| {
        handle.state::<Session>().on_event(&core, &event);
        handle.state::<Discord>().on_event(&event);
        room::on_event(&handle.state::<Rooms>(), &event);
        handle.emit("player", event).is_ok()
    })?);
    let handle = app.handle().clone();
    output::attach(&window, mpv, move || match handle.state::<Player>().mark_ready() {
        Ok(()) => tracing::info!("видео готово"),
        Err(error) => tracing::error!("не удалось открыть видео: {error}"),
    })?;
    // Последним: агенту нужно всё остальное.
    let handle = app.handle().clone();
    async_runtime::spawn(async move {
        match handle.state::<Core>().settings() {
            Ok(settings) => handle.state::<Mcp>().configure(&handle, &settings).await,
            Err(error) => tracing::error!("настройки MCP не прочитаны: {error}"),
        }
    });
    Ok(())
}

/// С этого начинается журнал. По этим же строкам `cargo xtask smoke` узнаёт, что программа запустилась.
fn log_versions(core: &Core) {
    let core = core.clone();
    async_runtime::spawn(async move {
        match core.ffmpeg_version().await {
            Ok(version) => tracing::info!("AnimeBox {}, {version}", env!("CARGO_PKG_VERSION")),
            Err(error) => tracing::error!("ffmpeg: {error}"),
        }
    });
}

fn paths(app: &AppHandle) -> anyhow::Result<Paths> {
    let (data, library) = match std::env::var_os("ANIMEBOX_HOME").map(PathBuf::from) {
        Some(home) => (home.join("data"), home.join("library")),
        None => {
            let videos = app.path().video_dir().or_else(|_| app.path().home_dir())?;
            (app.path().app_data_dir()?, videos.join("AnimeBox"))
        }
    };
    Ok(Paths { data, library, ffmpeg: ffmpeg() })
}

/// ffmpeg рядом с программой, иначе системный.
fn ffmpeg() -> PathBuf {
    let name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
    let beside = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(name)));
    beside.filter(|path| path.is_file()).unwrap_or_else(|| name.into())
}

/// Журнал последнего запуска: у оконной программы нет консоли.
fn start_log(paths: &Paths) -> anyhow::Result<()> {
    std::fs::create_dir_all(&paths.data)?;
    let file = std::fs::File::create(paths.data.join(LOG_FILE))?;
    // Крейт MCP пишет по три строки на каждую просьбу агента и вытеснил бы из журнала остальное.
    let levels = Targets::new().with_default(Level::INFO).with_target("rmcp", Level::WARN);
    let lines = tracing_subscriber::fmt::layer().with_ansi(false).with_writer(std::sync::Mutex::new(file));
    tracing_subscriber::registry().with(lines).with(levels).init();
    Ok(())
}

fn forward_core_events(app: AppHandle, core: &Core) {
    let mut events = core.events();
    async_runtime::spawn(async move {
        loop {
            match events.recv().await {
                Ok(event) => _ = app.emit("core", event),
                // Пропустили часть событий о ходе загрузки: следующие всё исправят.
                Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            }
        }
    });
}
