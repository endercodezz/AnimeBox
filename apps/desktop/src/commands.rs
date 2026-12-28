//! Команды для интерфейса. Логики здесь нет: только разбор аргументов и вызов ядра.

use std::path::{Path, PathBuf};

use animebox_core::{
    Checked, Core, FreshShelf, HistoryItem, Imported, Job, LibraryTitle, List, ListedTitle, Playable,
    Rescanned, Settings, SourceInfo, SourceResult, TitlePage, Updated, Voice,
};
use animebox_together as together;
use animebox_together::{Pass, Rooms, View};
use tauri::{AppHandle, Manager, State, ipc::Channel};
use tauri_plugin_dialog::DialogExt;
use tokio::io::AsyncReadExt;

use crate::{
    discord::{Discord, Place, Watching},
    lan::{Lan, Nearby, Role, Shared},
    mcp::{self, Mcp},
    player::{Media, Player},
    session::Session,
    update::{self, Updates},
};

/// Ошибка — готовый текст для пользователя.
type Answer<T> = Result<T, String>;

fn text(error: impl std::fmt::Display) -> String {
    error.to_string()
}

#[tauri::command]
pub async fn search(
    core: State<'_, Core>,
    query: String,
    found: Channel<SourceResult>,
) -> Answer<Vec<SourceResult>> {
    // Ошибка значит только то, что страницу уже закрыли.
    Ok(core.search(&query, |result| _ = found.send(result.clone())).await)
}

#[tauri::command]
pub async fn discover(core: State<'_, Core>) -> Answer<Vec<FreshShelf>> {
    Ok(core.discover().await)
}

#[tauri::command]
pub async fn art(
    core: State<'_, Core>,
    title: String,
    original: Option<String>,
    year: Option<u16>,
) -> Answer<Option<PathBuf>> {
    Ok(core.art(&title, original.as_deref(), year).await)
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
    rooms: State<'_, Rooms>,
    lan: State<'_, Lan>,
    id: String,
    number: f64,
    voice: Option<String>,
    quality: Option<u32>,
    failed: Option<String>,
) -> Answer<Option<Playable>> {
    let (turn, cleared) = session.next_turn(&core, || {
        discord.stop();
        rooms.unload();
        player.close().and_then(|()| player.show())
    });
    cleared.map_err(text)?;
    if let Some(host) = failed.filter(|host| !host.is_empty()) {
        core.report_failure(&host);
    }
    let near = lan.play(&core, &id, number).await;
    // Рядом у серии одна озвучка — та, что скачал хозяин.
    let voice = voice.filter(|_| near.is_none());
    let nearby = near.is_some();
    let mut found = match near {
        Some(found) => found?,
        None => core.play(&id, number, voice.as_deref(), quality).await.map_err(text)?,
    };
    let settings = core.settings().map_err(text)?;
    let mut media = Media {
        url: found.url.clone(),
        headers: found.headers.clone(),
        start: found.position,
        paused: false,
        // Другие виды прокси mpv не поддерживает.
        proxy: settings.proxy.filter(|proxy| !found.local && !nearby && proxy.starts_with("http://")),
    };
    let (title, poster) = core.title_name(&id).map_err(text)?.unwrap_or_default();
    let shared = together::Media { id: id.clone(), number, voice: found.voice.clone(), title: title.clone() };
    let watching = Watching { title, poster, number, voice: found.voice.clone() };
    let used = found.voice.clone();
    let open = || {
        discord.start(watching);
        // В лобби место и начало общие.
        if let Some(start) = rooms.open(shared, voice.as_deref(), found.position) {
            (media.start, media.paused) = (start, true);
            found.position = start;
        }
        player.set_volume(settings.volume).and_then(|()| player.open(media))
    };
    match session.start(turn, &id, number, &used, open) {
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
    rooms: State<'_, Rooms>,
) -> Answer<()> {
    let hide = || {
        discord.stop();
        rooms.unload();
        // Лобби могло ждать, пока у нас загрузится видео.
        rooms.skip();
        player.hide()
    };
    session.next_turn(&core, hide).1.map_err(text)
}

#[tauri::command]
pub fn pause(player: State<'_, Player>, rooms: State<'_, Rooms>, value: bool) -> Answer<()> {
    if rooms.pause(value) {
        return Ok(());
    }
    player.set_pause(value).map_err(text)
}

#[tauri::command]
pub fn seek(player: State<'_, Player>, rooms: State<'_, Rooms>, seconds: f64) -> Answer<()> {
    if rooms.seek(seconds) {
        return Ok(());
    }
    player.seek(seconds).map_err(text)
}

#[tauri::command]
pub fn speed(
    player: State<'_, Player>,
    discord: State<'_, Discord>,
    rooms: State<'_, Rooms>,
    value: f64,
) -> Answer<()> {
    discord.speed(value);
    if rooms.speed(value) {
        return Ok(());
    }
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
    agent: State<'_, Mcp>,
    settings: Settings,
) -> Answer<Settings> {
    // Пропуск меняет только `open_pass`, ключ агента создаём здесь: устаревшие настройки с экрана их не сотрут.
    let Settings { room_pass, mut mcp_key, mcp_port, .. } = core.settings().map_err(text)?;
    if settings.mcp && mcp_key.is_empty() {
        mcp_key = mcp::new_key()?;
    }
    let saved = core.save_settings(Settings { room_pass, mcp_key, mcp_port, ..settings }).map_err(text)?;
    discord.configure(&saved);
    allow_posters(&app, &saved);
    agent.configure(&app, &saved).await;
    Ok(saved)
}

/// По какому адресу программу ждёт ИИ-агент и всё ли включилось.
#[tauri::command(async)]
pub fn agent_status(core: State<'_, Core>, agent: State<'_, Mcp>) -> Answer<mcp::Status> {
    Ok(agent.status(&core.settings().map_err(text)?))
}

/// Интерфейс выполнил просьбу агента. `error` — не вышло и почему.
#[tauri::command]
pub fn agent_answer(agent: State<'_, Mcp>, id: u64, value: serde_json::Value, error: Option<String>) {
    agent.answered(id, error.map_or(Ok(value), Err));
}

/// Собрана ли программа с номером приложения Discord.
#[tauri::command]
pub fn discord_available() -> bool {
    Discord::available()
}

/// Чем человек занят вне плеера.
#[tauri::command]
pub fn show_place(discord: State<'_, Discord>, place: Place) {
    discord.place(place);
}

/// Хост выравнивает всех по своему времени. `false` — не вышло: серия ещё не открыта или мы не хост.
#[tauri::command]
pub fn gather(rooms: State<'_, Rooms>) -> bool {
    rooms.gather()
}

/// Лобби, в котором мы сейчас.
#[tauri::command]
pub fn room(rooms: State<'_, Rooms>) -> Option<View> {
    rooms.view()
}

#[derive(serde::Serialize)]
pub struct Server {
    address: String,
    lobbies: Vec<together::Lobby<together::Media>>,
}

/// Открывает файл пропуска паролем. Если сервер его принял, запоминает: пароль нужен один раз.
#[tauri::command]
pub async fn open_pass(
    core: State<'_, Core>,
    rooms: State<'_, Rooms>,
    file: String,
    password: String,
) -> Answer<()> {
    let open = move || Pass::unlock(&file, &password);
    let pass = tauri::async_runtime::spawn_blocking(open).await.map_err(text)?.map_err(text)?;
    rooms.lobbies(&pass).await.map_err(text)?;
    let settings = core.settings().map_err(text)?;
    core.save_settings(Settings { room_pass: pass.text(), ..settings }).map_err(text)?;
    Ok(())
}

/// Какие лобби есть на сервере, к которому мы подключены.
#[tauri::command]
pub async fn lobbies(core: State<'_, Core>, rooms: State<'_, Rooms>) -> Answer<Server> {
    let pass = Pass::parse(&core.settings().map_err(text)?.room_pass).map_err(text)?;
    let lobbies = rooms.lobbies(&pass).await.map_err(text)?;
    Ok(Server { address: pass.address.text(), lobbies })
}

/// Без `code` создаёт новое лобби с названием `title`.
#[tauri::command]
pub async fn join_room(
    core: State<'_, Core>,
    rooms: State<'_, Rooms>,
    name: String,
    code: Option<String>,
    title: String,
) -> Answer<View> {
    let settings = core.settings().map_err(text)?;
    let pass = Pass::parse(&settings.room_pass).map_err(text)?;
    remember_name(&core, &name)?;
    rooms.join(&pass, &name, code.as_deref(), &title).await.map_err(text)
}

fn remember_name(core: &Core, name: &str) -> Answer<()> {
    let settings = core.settings().map_err(text)?;
    if settings.room_name != name {
        core.save_settings(Settings { room_name: name.to_owned(), ..settings }).map_err(text)?;
    }
    Ok(())
}

/// Лобби в этой же сети. `sweep` — искать старательнее.
#[tauri::command]
pub async fn nearby(lan: State<'_, Lan>, sweep: bool) -> Answer<Nearby> {
    Ok(lan.search(sweep).await)
}

/// Кто мы в лобби рядом. `None` — лобби нет или оно на сервере.
#[tauri::command]
pub fn nearby_role(lan: State<'_, Lan>) -> Option<Role> {
    lan.role()
}

/// Создаёт лобби для тех, кто рядом.
#[tauri::command]
pub async fn host_nearby(
    app: AppHandle,
    core: State<'_, Core>,
    rooms: State<'_, Rooms>,
    lan: State<'_, Lan>,
    name: String,
) -> Answer<View> {
    remember_name(&core, &name)?;
    lan.host(app, &core, &rooms, &name).await
}

/// Просится в лобби рядом и ждёт решения хозяина. `None` — передумали.
#[tauri::command]
pub async fn enter_nearby(
    core: State<'_, Core>,
    rooms: State<'_, Rooms>,
    lan: State<'_, Lan>,
    id: String,
    name: String,
) -> Answer<Option<View>> {
    remember_name(&core, &name)?;
    lan.enter(&rooms, &id, &name).await
}

#[tauri::command]
pub fn cancel_nearby(lan: State<'_, Lan>) {
    lan.cancel();
}

/// Хозяин решает, впустить ли гостя.
#[tauri::command]
pub fn answer_knock(lan: State<'_, Lan>, id: u64, allow: bool) {
    lan.answer(id, allow);
}

/// Аниме, которое смотрят рядом: у хозяина — из библиотеки, у гостя — от хозяина.
#[tauri::command]
pub async fn shared(core: State<'_, Core>, lan: State<'_, Lan>, id: String) -> Answer<Shared> {
    lan.shared(&core, &id).await
}

/// «Сохранить себе»: серии хозяина идут в загрузки гостя.
#[tauri::command]
pub async fn save_nearby(
    core: State<'_, Core>,
    lan: State<'_, Lan>,
    id: String,
    numbers: Vec<f64>,
) -> Answer<usize> {
    lan.save(&core, &id, &numbers).await
}

/// Содержимое выбранного файла `.animebox`.
#[tauri::command]
pub async fn pick_pass(app: AppHandle) -> Answer<Option<String>> {
    let (send, receive) = tokio::sync::oneshot::channel();
    app.dialog().file().add_filter("Пропуск AnimeBox", &[together::EXTENSION]).pick_file(move |file| {
        let _ = send.send(file);
    });
    let Some(file) = receive.await.map_err(text)? else { return Ok(None) };
    read_pass(&file.into_path().map_err(text)?).await.map(Some)
}

pub async fn read_pass(file: &Path) -> Answer<String> {
    // Пропуск — одна строка. Большой файл выбрали по ошибке, целиком его не читаем.
    let read = async {
        let mut pass = Vec::new();
        tokio::fs::File::open(file).await?.take(4096).read_to_end(&mut pass).await?;
        std::io::Result::Ok(pass)
    };
    let pass = read.await.map_err(|error| format!("файл не читается: {error}"))?;
    Ok(String::from_utf8_lossy(&pass).into_owned())
}

#[tauri::command]
pub async fn leave_room(
    rooms: State<'_, Rooms>,
    discord: State<'_, Discord>,
    lan: State<'_, Lan>,
) -> Answer<()> {
    rooms.leave();
    discord.company(0);
    lan.close().await;
    Ok(())
}

/// Лобби включило другую серию, а мы её не открываем: выбираем аниме.
#[tauri::command]
pub fn skip_media(rooms: State<'_, Rooms>) {
    rooms.skip();
}

#[tauri::command]
pub fn say(rooms: State<'_, Rooms>, text: String) {
    rooms.say(&text);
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

#[derive(serde::Serialize)]
pub struct Program {
    version: String,
    /// `None` — эта сборка сама не обновляется.
    update: Option<update::State>,
}

#[tauri::command]
pub fn update_state(app: AppHandle, updates: State<'_, Updates>) -> Program {
    Program { version: app.package_info().version.to_string(), update: updates.state() }
}

/// О ходе проверки рассказывают события `update`.
#[tauri::command]
pub async fn check_update(app: AppHandle, updates: State<'_, Updates>, download: bool) -> Answer<()> {
    updates.check(&app, download).await;
    Ok(())
}

/// Программу обновили, а «Что нового» человек ещё не видел.
#[tauri::command]
pub async fn updated(app: AppHandle, core: State<'_, Core>) -> Answer<Option<Updated>> {
    let core = core.inner().clone();
    let version = app.package_info().version.to_string();
    let work = move || core.updated(&version);
    tauri::async_runtime::spawn_blocking(work).await.map_err(text)?.map_err(text)
}

#[tauri::command]
pub async fn news_seen(app: AppHandle, core: State<'_, Core>) -> Answer<()> {
    let core = core.inner().clone();
    let version = app.package_info().version.to_string();
    let work = move || core.news_seen(&version);
    tauri::async_runtime::spawn_blocking(work).await.map_err(text)?.map_err(text)
}

#[tauri::command]
pub fn restart_to_update(app: AppHandle, updates: State<'_, Updates>) {
    updates.restart(&app);
}

/// Страницы, которые программа открывает в браузере. Адрес интерфейс не передаёт: чужой так не открыть.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Page {
    Repository,
    Author,
    Issues,
}

impl Page {
    fn address(&self) -> &'static str {
        match self {
            Self::Repository => "https://github.com/endercodezz/AnimeBox",
            Self::Author => "https://github.com/endercodezz",
            Self::Issues => "https://github.com/endercodezz/AnimeBox/issues",
        }
    }
}

#[tauri::command(async)]
pub fn open_page(page: Page) -> Answer<()> {
    open::that_detached(page.address()).map_err(|error| format!("браузер не открылся: {error}"))
}

/// Перенесённые серии могут лежать вне выбранной папки: открываем только сами постеры.
pub fn allow_saved_posters(app: &AppHandle, core: &Core) {
    for title in core.library().unwrap_or_default() {
        if let Some(poster) = title.poster_file {
            let _ = app.asset_protocol_scope().allow_file(poster);
        }
    }
}

/// Крупные постеры лежат вместе с данными программы: открываем только их папку.
pub fn allow_arts(app: &AppHandle, core: &Core) {
    if let Err(error) = app.asset_protocol_scope().allow_directory(core.art_folder(), true) {
        tracing::error!("крупные постеры недоступны: {error}");
    }
}

/// Из остальных файлов интерфейсу видны только файлы библиотеки: из неё он берёт постеры.
pub fn allow_posters(app: &AppHandle, settings: &Settings) {
    if let Err(error) = app.asset_protocol_scope().allow_directory(&settings.library, true) {
        tracing::error!("постеры библиотеки недоступны: {error}");
    }
}
