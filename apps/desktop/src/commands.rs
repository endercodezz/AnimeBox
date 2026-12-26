//! Команды для интерфейса. Логики здесь нет: только разбор аргументов и вызов ядра.

use animebox_core::{
    Checked, Core, FreshShelf, HistoryItem, Imported, Job, LibraryTitle, List, ListedTitle, Playable,
    Rescanned, Settings, SourceInfo, SourceResult, TitlePage, Voice,
};
use tauri::{AppHandle, Manager, State};
use tauri_plugin_dialog::DialogExt;

use crate::{
    discord::{Discord, Watching},
    player::{Media, Player},
    session::Session,
};

/// Ошибка — готовый текст для пользователя.
type Answer<T> = Result<T, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[tauri::command]
pub async fn search(core: State<'_, Core>, query: String) -> Answer<Vec<SourceResult>> {
    Ok(core.search(&query).await)
}

#[tauri::command]
pub async fn discover(core: State<'_, Core>) -> Answer<Vec<FreshShelf>> {
    Ok(core.discover().await)
}

#[tauri::command]
pub async fn title(core: State<'_, Core>, id: String) -> Answer<TitlePage> {
    core.title(&id).await.map_err(text)
}

#[tauri::command]
pub async fn voices(core: State<'_, Core>, id: String, number: f64) -> Answer<Vec<Voice>> {
    core.voices(&id, number).await.map_err(text)
}

/// Находит видео и открывает его. `None` — пока искали, пользователь передумал.
/// `quality` — если качество выбрали в плеере. `failed` — плеер, видео из которого не открылось.
#[tauri::command]
#[expect(clippy::too_many_arguments, reason = "это поля запроса от интерфейса")]
pub async fn play(
    core: State<'_, Core>,
    player: State<'_, Player>,
    session: State<'_, Session>,
    discord: State<'_, Discord>,
    id: String,
    number: f64,
    voice: Option<String>,
    quality: Option<u32>,
    failed: Option<String>,
) -> Answer<Option<Playable>> {
    let (turn, cleared) = session.next_turn(&core, || {
        discord.stop();
        player.close().and_then(|()| player.show())
    });
    cleared.map_err(text)?;
    if let Some(host) = failed.filter(|host| !host.is_empty()) {
        core.report_failure(&host);
    }
    let found = core.play(&id, number, voice.as_deref(), quality).await.map_err(text)?;
    let settings = core.settings().map_err(text)?;
    let media = Media {
        url: found.url.clone(),
        headers: found.headers.clone(),
        start: found.position,
        // Другие виды прокси mpv не поддерживает.
        proxy: settings.proxy.filter(|proxy| !found.local && proxy.starts_with("http://")),
    };
    let (title, poster) = core.title_name(&id).map_err(text)?.unwrap_or_default();
    let watching = Watching { title, poster, number, voice: found.voice.clone() };
    let open = || {
        discord.start(watching);
        player.set_volume(settings.volume).and_then(|()| player.open(media))
    };
    match session.start(turn, &id, number, &found.voice, open) {
        None => Ok(None),
        Some(opened) => opened.map(|()| Some(found)).map_err(text),
    }
}

#[tauri::command]
pub fn stop(
    core: State<'_, Core>,
    player: State<'_, Player>,
    session: State<'_, Session>,
    discord: State<'_, Discord>,
) -> Answer<()> {
    let hide = || {
        discord.stop();
        player.hide()
    };
    session.next_turn(&core, hide).1.map_err(text)
}

#[tauri::command]
pub fn pause(player: State<'_, Player>, value: bool) -> Answer<()> {
    player.set_pause(value).map_err(text)
}

#[tauri::command]
pub fn seek(player: State<'_, Player>, seconds: f64) -> Answer<()> {
    player.seek(seconds).map_err(text)
}

#[tauri::command]
pub fn speed(player: State<'_, Player>, discord: State<'_, Discord>, value: f64) -> Answer<()> {
    discord.speed(value);
    player.set_speed(value).map_err(text)
}

#[tauri::command]
pub fn audio_track(player: State<'_, Player>, track: i64) -> Answer<()> {
    player.set_audio(track).map_err(text)
}

/// `None` — без субтитров.
#[tauri::command]
pub fn subtitle_track(player: State<'_, Player>, track: Option<i64>) -> Answer<()> {
    player.set_subtitles(track).map_err(text)
}

#[tauri::command]
pub fn volume(player: State<'_, Player>, value: f64) -> Answer<()> {
    player.set_volume(value).map_err(text)
}

#[tauri::command]
pub async fn download(
    core: State<'_, Core>,
    id: String,
    numbers: Vec<f64>,
    voice: Option<String>,
) -> Answer<usize> {
    core.download(&id, &numbers, voice.as_deref()).await.map_err(text)
}

#[tauri::command(async)]
pub fn jobs(core: State<'_, Core>) -> Answer<Vec<Job>> {
    core.jobs().map_err(text)
}

#[tauri::command]
pub async fn pause_job(core: State<'_, Core>, job: i64) -> Answer<()> {
    core.pause(job).await.map_err(text)
}

/// Асинхронная, потому что загрузка запускается внутри tokio.
#[tauri::command]
pub async fn resume_job(core: State<'_, Core>, job: i64) -> Answer<()> {
    core.resume(job).map_err(text)
}

#[tauri::command]
pub async fn remove_job(core: State<'_, Core>, job: i64) -> Answer<()> {
    core.remove_job(job).await.map_err(text)
}

#[tauri::command(async)]
pub fn library(core: State<'_, Core>) -> Answer<Vec<LibraryTitle>> {
    core.library().map_err(text)
}

#[tauri::command]
pub async fn rescan(app: AppHandle, core: State<'_, Core>) -> Answer<Rescanned> {
    let worker = core.inner().clone();
    let done = tauri::async_runtime::spawn_blocking(move || worker.rescan()).await;
    allow_saved_posters(&app, &core);
    done.map_err(text)?.map_err(text)
}

#[tauri::command(async)]
pub fn delete_episode(core: State<'_, Core>, id: String, number: f64) -> Answer<()> {
    core.delete_episode(&id, number).map_err(text)
}

#[tauri::command(async)]
pub fn history(core: State<'_, Core>) -> Answer<Vec<HistoryItem>> {
    core.history().map_err(text)
}

#[tauri::command(async)]
pub fn forget(core: State<'_, Core>, id: String) -> Answer<()> {
    core.forget(&id).map_err(text)
}

#[tauri::command(async)]
pub fn lists(core: State<'_, Core>) -> Answer<Vec<ListedTitle>> {
    core.lists().map_err(text)
}

#[tauri::command(async)]
pub fn set_list(core: State<'_, Core>, id: String, list: Option<List>) -> Answer<()> {
    core.set_list(&id, list).map_err(text)
}

#[tauri::command(async)]
pub fn mark_watched(core: State<'_, Core>, id: String, numbers: Vec<f64>, watched: bool) -> Answer<()> {
    core.mark_watched(&id, &numbers, watched).map_err(text)
}

#[tauri::command(async)]
pub fn settings(core: State<'_, Core>) -> Answer<Settings> {
    core.settings().map_err(text)
}

#[tauri::command]
pub async fn save_settings(
    app: AppHandle,
    core: State<'_, Core>,
    discord: State<'_, Discord>,
    settings: Settings,
) -> Answer<Settings> {
    let saved = core.save_settings(settings).map_err(text)?;
    discord.configure(&saved);
    allow_posters(&app, &saved);
    Ok(saved)
}

/// Собрана ли программа с номером приложения Discord.
#[tauri::command]
pub fn discord_available() -> bool {
    Discord::available()
}

#[tauri::command(async)]
pub fn sources(core: State<'_, Core>) -> Answer<Vec<SourceInfo>> {
    core.sources().map_err(text)
}

#[tauri::command]
pub async fn check_source(core: State<'_, Core>, id: String) -> Answer<Checked> {
    core.check_source(&id).await.map_err(text)
}

#[tauri::command]
pub async fn diagnostics(core: State<'_, Core>, player: State<'_, Player>) -> Answer<String> {
    let version = player.version().unwrap_or_else(|error| error.to_string());
    Ok(format!("{version}\n{}", core.diagnostics().await.map_err(text)?))
}

#[tauri::command]
pub async fn pick_folder(app: AppHandle) -> Answer<Option<String>> {
    let (send, receive) = tokio::sync::oneshot::channel();
    app.dialog().file().pick_folder(move |folder| {
        let _ = send.send(folder);
    });
    Ok(receive.await.map_err(text)?.map(|folder| folder.to_string()))
}

#[tauri::command]
pub async fn import_old(app: AppHandle, core: State<'_, Core>, folder: String) -> Answer<Imported> {
    let worker = core.inner().clone();
    let work = move || worker.import_old(std::path::Path::new(&folder));
    let done = tauri::async_runtime::spawn_blocking(work).await.map_err(text)?.map_err(text)?;
    allow_posters(&app, &core.settings().map_err(text)?);
    allow_saved_posters(&app, &core);
    Ok(done)
}

/// Перенесённые серии могут лежать вне выбранной папки: открываем только сами постеры.
pub fn allow_saved_posters(app: &AppHandle, core: &Core) {
    for title in core.library().unwrap_or_default() {
        if let Some(poster) = title.poster_file {
            let _ = app.asset_protocol_scope().allow_file(poster);
        }
    }
}

/// Интерфейсу видны только файлы библиотеки: из неё он берёт постеры.
pub fn allow_posters(app: &AppHandle, settings: &Settings) {
    if let Err(error) = app.asset_protocol_scope().allow_directory(&settings.library, true) {
        tracing::error!("постеры библиотеки недоступны: {error}");
    }
}
