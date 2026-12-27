//! Обновление из релизов GitHub. Скачиваем в фоне, ставим, когда программу закрывают.

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use animebox_core::{Core, Error, Settings};
use anyhow::{Context, Result};
use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager, Url, async_runtime};
use tauri_plugin_updater::{Update, UpdaterExt};

const NEXT_CHECK: Duration = Duration::from_secs(6 * 60 * 60);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);
const READ_TIMEOUT: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum State {
    #[default]
    Unknown,
    Checking,
    Latest,
    /// Новая версия вышла, но без спроса мы её не скачиваем: автообновление выключено.
    Available {
        version: String,
    },
    Loading {
        version: String,
        percent: u64,
    },
    Ready {
        version: String,
    },
    Failed {
        /// Что мешает на этом компьютере. `None` — скорее всего, сеть.
        reason: Option<String>,
    },
}

/// Как программа попала на компьютер: от этого зависит, какой пакет ей нужен.
enum Place {
    Installed,
    /// Распакованный zip. Плагин такие не обновляет, файлы меняем сами.
    #[cfg(windows)]
    Portable(PathBuf),
    AppImage,
    MacApp,
}

impl Place {
    /// `None` — сборка разработчика или пакет дистрибутива, такие не трогаем.
    fn find() -> Option<Self> {
        if cfg!(debug_assertions) {
            return None;
        }
        if cfg!(target_os = "linux") {
            // В NixOS переменная бывает пустой: там пакет распакован, и обновляет его система.
            return env::var_os("APPIMAGE").filter(|path| Path::new(path).is_file()).map(|_| Self::AppImage);
        }
        let program = env::current_exe().ok()?;
        if cfg!(target_os = "macos") {
            return updatable_app(&program).then_some(Self::MacApp);
        }
        if program.with_file_name("uninstall.exe").is_file() {
            return Some(Self::Installed);
        }
        #[cfg(windows)]
        if program.with_file_name("LICENSE-ffmpeg.txt").is_file() {
            return Some(Self::Portable(program));
        }
        None
    }

    /// Имя пакета в `latest.json`. Его пишет `xtask/src/manifest.rs`.
    fn target(&self) -> &'static str {
        match self {
            Self::Installed => "windows-x86_64-nsis",
            #[cfg(windows)]
            Self::Portable(_) => "windows-x86_64-portable",
            Self::AppImage => "linux-x86_64-appimage",
            Self::MacApp => "darwin-aarch64-app",
        }
    }
}

/// Заменить можно только программу, которую перенесли с образа диска. Скачанную и не перенесённую
/// macOS запускает из временной папки `AppTranslocation`, там запись закрыта.
fn updatable_app(program: &Path) -> bool {
    let path = program.to_string_lossy();
    path.contains(".app/Contents/MacOS/")
        && !path.starts_with("/Volumes/")
        && !path.contains("/AppTranslocation/")
}

pub struct Updates {
    place: Option<Place>,
    /// Здесь пакет ждёт установки: в памяти он занимал бы больше ста мегабайт.
    folder: PathBuf,
    state: Mutex<State>,
    ready: Mutex<Option<(Update, PathBuf)>>,
    working: AtomicBool,
    closing: AtomicBool,
    restarting: AtomicBool,
}

impl Updates {
    pub fn new(app: &AppHandle, data: &Path) -> Self {
        let place = Place::find();
        if place.is_some() {
            remove_leftovers(&app.package_info().name);
        }
        Self {
            place,
            folder: data.join("update"),
            state: Mutex::default(),
            ready: Mutex::default(),
            working: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            restarting: AtomicBool::new(false),
        }
    }

    /// `None` — эта сборка сама не обновляется.
    pub fn state(&self) -> Option<State> {
        self.place.as_ref().map(|_| lock(&self.state).clone())
    }

    fn set(&self, app: &AppHandle, state: State) {
        let mut current = lock(&self.state);
        if *current != state {
            *current = state.clone();
            let _ = app.emit("update", state);
        }
    }

    /// Ищет новую версию и, если `download`, сразу скачивает. Вторая проверка одновременно с первой не начинается.
    pub async fn check(&self, app: &AppHandle, download: bool) {
        let Some(place) = &self.place else { return };
        if self.working.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Err(error) = self.fetch(app, place, download).await {
            tracing::warn!("обновление: {error:#}");
            // Уже скачанное обновление остаётся в силе.
            let ready = lock(&self.ready).as_ref().map(|(update, _)| update.version.clone());
            self.set(
                app,
                ready.map_or_else(
                    || State::Failed { reason: reason(&error) },
                    |version| State::Ready { version },
                ),
            );
        }
        self.working.store(false, Ordering::Release);
    }

    async fn fetch(&self, app: &AppHandle, place: &Place, download: bool) -> Result<()> {
        if lock(&self.ready).is_none() {
            self.set(app, State::Checking);
        }
        let mut builder = app
            .updater_builder()
            .target(place.target())
            .configure_client(|client| client.connect_timeout(CONNECT_TIMEOUT).read_timeout(READ_TIMEOUT));
        // Как и вся сеть программы: прокси только из настроек, не из системы.
        builder = match app.state::<Core>().settings()?.proxy {
            Some(proxy) => builder.proxy(Url::parse(&proxy).context("адрес прокси")?),
            None => builder.no_proxy(),
        };
        let Some(update) = builder.build()?.check().await? else {
            lock(&self.ready).take();
            // Установщик Windows завершает нас раньше, чем мы уберём пакет за собой.
            let folder = self.folder.clone();
            let _ = async_runtime::spawn_blocking(move || fs::remove_dir_all(folder)).await;
            self.set(app, State::Latest);
            return Ok(());
        };
        let version = update.version.clone();
        if lock(&self.ready).as_ref().is_some_and(|(ready, _)| ready.version == version) {
            return Ok(());
        }
        let file = self.folder.join(format!("{version}.package"));
        // Пакет мог остаться с прошлого раза: например, компьютер выключили.
        let saved = {
            let (update, file) = (update.clone(), file.clone());
            let check = move || fs::read(file).is_ok_and(|bytes| update.verify(&bytes).is_ok());
            async_runtime::spawn_blocking(check).await?
        };
        if !saved {
            if !download {
                self.set(app, State::Available { version });
                return Ok(());
            }
            self.download(app, &update, &file).await?;
        }
        tracing::info!("обновление {version} готово");
        *lock(&self.ready) = Some((update, file.clone()));
        self.set(app, State::Ready { version });
        // Прошлый пакет был нужен, пока новый не готов.
        let folder = self.folder.clone();
        async_runtime::spawn_blocking(move || clear(&folder, &[file])).await?;
        Ok(())
    }

    /// Пакет пишем на диск по ходу загрузки: если программу закрыть, в следующий раз он докачается.
    async fn download(&self, app: &AppHandle, update: &Update, file: &Path) -> Result<()> {
        let version = &update.version;
        tracing::info!("скачиваем обновление {version}");
        self.set(app, State::Loading { version: version.clone(), percent: 0 });
        let part = file.with_extension("part");
        let mut keep = vec![part.clone(), part.with_extension("etag")];
        // Пока новый пакет не скачан, при выходе встанет прошлый.
        keep.extend(lock(&self.ready).as_ref().map(|(_, ready)| ready.clone()));
        let (folder, package, whole, target) =
            (self.folder.clone(), update.clone(), part.clone(), file.to_owned());
        let start = move || -> Result<bool> {
            fs::create_dir_all(&folder)?;
            clear(&folder, &keep);
            // Скачать успели, а проверить нет.
            let done = fs::read(&whole).is_ok_and(|bytes| package.verify(&bytes).is_ok());
            if done {
                fs::rename(&whole, &target)?;
            }
            Ok(done)
        };
        if async_runtime::spawn_blocking(start).await?? {
            return Ok(());
        }

        let progress = |share: Option<f64>| {
            let percent = (share.unwrap_or(0.0) * 100.0) as u64;
            self.set(app, State::Loading { version: version.clone(), percent });
        };
        app.state::<Core>().fetch_package(update.download_url.as_str(), &part, progress).await?;

        let (update, file) = (update.clone(), file.to_owned());
        let check = move || -> Result<()> {
            if let Err(error) = update.verify(&fs::read(&part)?) {
                // Продолжать испорченный пакет нельзя: в следующий раз начнём сначала.
                fs::remove_file(&part)?;
                return Err(error.into());
            }
            fs::rename(&part, &file)?;
            Ok(())
        };
        async_runtime::spawn_blocking(check).await?.context("пакет не сохранился")
    }

    /// Закрывает программу, ставит обновление и открывает новую версию.
    pub fn restart(&self, app: &AppHandle) {
        if lock(&self.ready).is_none() {
            return;
        }
        self.restarting.store(true, Ordering::Release);
        match self.place {
            // После установки программу откроет установщик.
            Some(Place::Installed) => app.exit(0),
            _ => app.request_restart(),
        }
    }

    /// Окно закрывают. При выключении компьютера этого события нет, и установку мы не начинаем.
    pub fn closing(&self) {
        self.closing.store(true, Ordering::Release);
    }

    /// Последнее действие программы: установщик Windows завершает процесс сам.
    pub fn install(&self, settings: Option<Settings>) {
        let restart = self.restarting.load(Ordering::Acquire);
        let automatic = settings.is_some_and(|settings| settings.auto_update);
        if !(restart || automatic && self.closing.load(Ordering::Acquire)) {
            return;
        }
        let (Some(place), Some((update, file))) = (&self.place, lock(&self.ready).take()) else { return };
        tracing::info!("ставим обновление {}", update.version);
        let done = fs::read(&file).map_err(anyhow::Error::from).and_then(|bytes| match place {
            Place::Installed | Place::AppImage | Place::MacApp => {
                Ok(update.restart_after_install(restart).install(bytes)?)
            }
            #[cfg(windows)]
            Place::Portable(program) => {
                update.verify(&bytes)?;
                portable::replace(&bytes, program)
            }
        });
        match done {
            Ok(()) => _ = fs::remove_dir_all(&self.folder),
            Err(error) => tracing::error!("обновление не встало: {error:#}"),
        }
    }
}

/// Убирает из папки всё, кроме `keep`. Занятый файл обновлению не мешает: уберём в другой раз.
fn clear(folder: &Path, keep: &[PathBuf]) {
    for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        if keep.contains(&path) {
            continue;
        }
        let removed = if path.is_dir() { fs::remove_dir_all(&path) } else { fs::remove_file(&path) };
        if let Err(error) = removed {
            tracing::warn!("старый пакет не удалился: {error}");
        }
    }
}

/// Причина, которую исправит только сам человек.
fn reason(error: &anyhow::Error) -> Option<String> {
    match error.downcast_ref::<Error>() {
        Some(error @ (Error::NoSpace | Error::File(_))) => Some(error.to_string()),
        _ => error.downcast_ref::<std::io::Error>().map(|error| format!("ошибка файла: {error}")),
    }
}

/// Проверяет сразу при запуске и потом каждые несколько часов. Без автообновления только сообщает о новой версии.
pub fn watch(app: AppHandle) {
    async_runtime::spawn(async move {
        loop {
            let automatic = app.state::<Core>().settings().is_ok_and(|settings| settings.auto_update);
            app.state::<Updates>().check(&app, automatic).await;
            tokio::time::sleep(NEXT_CHECK).await;
        }
    });
}

/// Прошлая версия не может удалить себя сама, а плагин оставляет установщик во временной папке.
#[cfg_attr(not(windows), expect(unused_variables, reason = "в Linux и macOS убирать нечего"))]
fn remove_leftovers(program: &str) {
    #[cfg(windows)]
    {
        if let Some(folder) = env::current_exe().ok().as_deref().and_then(Path::parent) {
            let _ = fs::remove_dir_all(folder.join(portable::OLD));
        }
        for entry in fs::read_dir(env::temp_dir()).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name.starts_with(&format!("{program}-")) && name.contains("-updater-") {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> =
            entries.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn cleaning_keeps_the_ready_and_the_unfinished_package() {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path();
        for name in ["3.1.0.package", "3.1.1.package", "3.1.1.etag", "3.1.2.part", "3.1.2.etag"] {
            fs::write(folder.join(name), name).unwrap();
        }
        fs::create_dir(folder.join("чужая папка")).unwrap();
        let keep = ["3.1.1.package", "3.1.2.part", "3.1.2.etag"];
        clear(folder, &keep.map(|name| folder.join(name)));
        assert_eq!(names(folder), ["3.1.1.package", "3.1.2.etag", "3.1.2.part"]);
        clear(&folder.join("такой нет"), &[]);
    }

    #[cfg(windows)]
    #[test]
    fn busy_file_does_not_stop_cleaning() {
        use std::os::windows::fs::OpenOptionsExt;
        let home = tempfile::tempdir().unwrap();
        for name in ["1.package", "2.package", "3.package"] {
            fs::write(home.path().join(name), name).unwrap();
        }
        // Файл открыт без права удаления.
        let _open =
            fs::OpenOptions::new().read(true).share_mode(1).open(home.path().join("1.package")).unwrap();
        clear(home.path(), &[]);
        assert_eq!(names(home.path()), ["1.package"]);
    }

    #[test]
    fn full_disk_is_not_blamed_on_the_network() {
        assert_eq!(reason(&Error::NoSpace.into()).as_deref(), Some("не хватает места на диске"));
        assert!(reason(&std::io::Error::other("занят").into()).is_some());
        assert_eq!(reason(&Error::Download("сервер ответил 502".into()).into()), None);
    }

    #[test]
    fn mac_app_updates_only_where_it_can_be_replaced() {
        let updatable = |path: &str| updatable_app(Path::new(path));
        assert!(updatable("/Applications/AnimeBox.app/Contents/MacOS/animebox"));
        assert!(!updatable("/Volumes/AnimeBox/AnimeBox.app/Contents/MacOS/animebox"));
        assert!(!updatable(
            "/private/var/folders/x/T/AppTranslocation/1/d/AnimeBox.app/Contents/MacOS/animebox"
        ));
        assert!(!updatable("/Users/anna/AnimeBox/target/release/animebox"));
    }
}

#[cfg(windows)]
mod portable {
    use std::{ffi::OsString, fs, io, path::Path};

    use anyhow::{Context, Result};
    use zip::ZipArchive;

    pub const OLD: &str = ".old";
    const NEW: &str = ".new";
    const PROGRAM: &str = "AnimeBox.exe";

    /// Меняет файлы программы на файлы из архива. Windows не даёт удалить запущенную программу,
    /// но даёт её переименовать. Чужие файлы в папке не трогаем.
    pub fn replace(archive: &[u8], program: &Path) -> Result<()> {
        let folder = program.parent().context("папка программы")?;
        let (new, old) = (folder.join(NEW), folder.join(OLD));
        for temporary in [&new, &old] {
            if temporary.exists() {
                fs::remove_dir_all(temporary)?;
            }
            fs::create_dir(temporary)?;
        }
        // Сначала распаковываем всё: если кончится место, старая версия останется целой.
        let done = unpack(archive, &new, program).and_then(|names| swap(&names, folder, &new, &old));
        let _ = fs::remove_dir_all(&new);
        done
    }

    fn unpack(archive: &[u8], new: &Path, program: &Path) -> Result<Vec<OsString>> {
        let mut archive = ZipArchive::new(io::Cursor::new(archive))?;
        let mut names = Vec::new();
        for index in 0..archive.len() {
            let mut file = archive.by_index(index)?;
            if file.is_dir() {
                continue;
            }
            // Внутри архива одна папка с версией в имени, все файлы лежат прямо в ней.
            let path = file.enclosed_name().context("путь в архиве")?;
            let name = path.file_name().context("имя в архиве")?;
            // Программу могли переименовать.
            let name = if name == PROGRAM {
                program.file_name().context("имя программы")?
            } else {
                name
            };
            io::copy(&mut file, &mut fs::File::create(new.join(name))?)?;
            names.push(name.to_owned());
        }
        Ok(names)
    }

    fn swap(names: &[OsString], folder: &Path, new: &Path, old: &Path) -> Result<()> {
        for (done, name) in names.iter().enumerate() {
            let target = folder.join(name);
            let moved = if target.exists() { fs::rename(&target, old.join(name)) } else { Ok(()) };
            if let Err(error) = moved.and_then(|()| fs::rename(new.join(name), &target)) {
                for name in &names[..=done] {
                    if old.join(name).exists() {
                        let _ = fs::rename(old.join(name), folder.join(name));
                    }
                }
                return Err(error).with_context(|| format!("не заменился {}", name.display()));
            }
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use std::{io::Write, os::windows::fs::OpenOptionsExt};

        use super::*;

        fn archive(files: &[(&str, &str)]) -> Vec<u8> {
            let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
            for (name, text) in files {
                let options = zip::write::SimpleFileOptions::default();
                zip.start_file(format!("AnimeBox-9.0.0-Windows-x64/{name}"), options).unwrap();
                zip.write_all(text.as_bytes()).unwrap();
            }
            zip.finish().unwrap().into_inner()
        }

        #[test]
        fn replaces_only_its_own_files() {
            let folder = tempfile::tempdir().unwrap();
            let read = |name: &str| fs::read_to_string(folder.path().join(name)).unwrap();
            let program = folder.path().join("Аниме.exe");
            fs::write(&program, "старая").unwrap();
            fs::write(folder.path().join("заметки.txt"), "мои").unwrap();
            let archive = archive(&[("AnimeBox.exe", "новая"), ("libmpv-2.dll", "видео")]);
            // Второй раз — поверх остатков первого.
            for _ in 0..2 {
                replace(&archive, &program).unwrap();
                assert_eq!((read("Аниме.exe"), read("libmpv-2.dll")), ("новая".into(), "видео".into()));
            }
            assert_eq!(read("заметки.txt"), "мои");
            assert!(!folder.path().join("AnimeBox.exe").exists() && !folder.path().join(NEW).exists());
        }

        #[test]
        fn failure_keeps_the_old_version() {
            let folder = tempfile::tempdir().unwrap();
            let program = folder.path().join("AnimeBox.exe");
            let busy = folder.path().join("ffmpeg.exe");
            fs::write(&program, "старая").unwrap();
            fs::write(&busy, "старый").unwrap();
            // Файл открыт без права переименования.
            let _open = fs::OpenOptions::new().read(true).share_mode(1).open(&busy).unwrap();
            let archive = archive(&[("AnimeBox.exe", "новая"), ("ffmpeg.exe", "новый")]);
            assert!(replace(&archive, &program).is_err());
            assert_eq!(fs::read_to_string(&program).unwrap(), "старая");
            assert_eq!(fs::read_to_string(&busy).unwrap(), "старый");
        }
    }
}
