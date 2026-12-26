//! Запущенный прототип и ожидание того, что появится на экране.

use std::{
    fs::{self, File},
    path::PathBuf,
    process::{Child, Command},
    sync::{Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use crate::{
    picture::{Picture, STRIPES},
    screen::Screen,
};

const TIMEOUT: Duration = Duration::from_secs(60);
/// Экран и мышь одни на всех, поэтому проверки идут по очереди.
static TURN: Mutex<()> = Mutex::new(());

pub struct App<S: Screen> {
    screen: S,
    name: String,
    folder: PathBuf,
    process: Option<Child>,
    _turn: MutexGuard<'static, ()>,
}

impl<S: Screen> App<S> {
    pub fn new(start: impl FnOnce() -> S, screen: &str, check: &str) -> Self {
        let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
        let name = format!("{screen}-{check}");
        // Свои папки профиля и кэша: каждый запуск — как первый, данные пользователя не затронуты.
        let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(&name);
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        Self { screen: start(), name, folder, process: None, _turn: turn }
    }

    pub fn launch(&mut self, args: &[&str]) {
        let log = File::create(self.folder.join("app.log")).unwrap();
        let mut command = Command::new(env!("CARGO_BIN_EXE_video-prototype"));
        command
            .args(args)
            .env("WEBVIEW2_USER_DATA_FOLDER", self.folder.join("webview2"))
            .env("XDG_DATA_HOME", self.folder.join("data"))
            .env("XDG_CACHE_HOME", self.folder.join("cache"))
            .env("LIBGL_ALWAYS_SOFTWARE", "1")
            .env("MPV_LOG", self.folder.join("mpv.log"))
            .stdout(log.try_clone().unwrap())
            .stderr(log);
        self.screen.set_env(&mut command);
        self.process = Some(command.spawn().unwrap());
        self.wait("окно не появилось", |app| app.screen.find_window());
    }

    /// Вывод программы и команды, которые дошли до mpv.
    pub fn log(&self) -> String {
        let read = |name: &str| {
            let bytes = fs::read(self.folder.join(name)).unwrap_or_default();
            String::from_utf8_lossy(&bytes).into_owned()
        };
        let mpv = read("mpv.log");
        let commands = mpv.lines().filter(|line| line.contains("Run command:"));
        std::iter::once(read("app.log").as_str()).chain(commands).collect::<Vec<_>>().join("\n")
    }

    #[track_caller]
    pub fn wait(&mut self, problem: &str, mut ready: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + TIMEOUT;
        while !ready(self) {
            if let Some(status) = self.process.as_mut().unwrap().try_wait().unwrap() {
                panic!("программа завершилась сама, {status}\n{}", self.log());
            }
            assert!(Instant::now() < deadline, "{problem}\n{}", self.log());
            thread::sleep(Duration::from_millis(200));
        }
    }

    /// Ждёт и видео, и панель: страница загружается отдельно и бывает позже видео.
    #[track_caller]
    pub fn wait_for_picture(&mut self) {
        self.wait(
            "нет видео с полупрозрачной панелью поверх него",
            |app| {
                let picture = app.screenshot();
                picture.stripes() == STRIPES && picture.has_translucent_panel()
            },
        );
    }

    pub fn screenshot(&mut self) -> Picture {
        self.screen.screenshot()
    }

    pub fn middle(&mut self) -> Picture {
        self.screenshot().middle()
    }

    pub fn is_moving(&mut self) -> bool {
        let before = self.middle();
        thread::sleep(Duration::from_millis(700));
        before != self.middle()
    }

    // Кнопки нижней панели; ширина зависит от шрифта, поэтому берём точки ближе к левому краю.
    pub fn click_back(&mut self) {
        self.click(70);
    }

    pub fn click_pause(&mut self) {
        self.click(160);
    }

    fn click(&mut self, x: usize) {
        let y = self.screenshot().height - 55;
        self.screen.click(x, y);
    }

    #[track_caller]
    pub fn close(&mut self) {
        self.screen.close_window();
        let mut process = self.process.take().unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(status) = process.try_wait().unwrap() {
                assert!(status.success(), "программа завершилась с ошибкой, {status}\n{}", self.log());
                return;
            }
            if Instant::now() > deadline {
                let _ = process.kill();
                panic!("программа не закрылась\n{}", self.log());
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl<S: Screen> Drop for App<S> {
    fn drop(&mut self) {
        // Проверка упала раньше, чем закрыла окно.
        if let Some(mut process) = self.process.take() {
            let folder = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/screenshots");
            if process.try_wait().is_ok_and(|status| status.is_none()) && self.screen.find_window() {
                let _ = fs::create_dir_all(&folder);
                self.screen.screenshot().save(&folder.join(format!("{}.png", self.name)));
            }
            let _ = process.kill();
            let _ = process.wait();
        }
    }
}
