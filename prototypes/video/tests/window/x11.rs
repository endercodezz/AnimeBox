//! X11 на виртуальном экране Xvfb.

use std::{
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    thread,
    time::Duration,
};

use x11rb::{
    connection::Connection,
    protocol::{
        xproto::{
            AtomEnum, BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ClientMessageEvent, ConnectionExt, EventMask,
            ImageFormat, MOTION_NOTIFY_EVENT, MapState, Window,
        },
        xtest::ConnectionExt as _,
    },
    rust_connection::RustConnection,
};

use super::{Screen, TITLE};
use crate::picture::Picture;

const SIZE: (u16, u16) = (1280, 800);

pub struct X11 {
    server: Child,
    display: String,
    connection: RustConnection,
    root: Window,
    window: Window,
}

impl X11 {
    pub fn start() -> Self {
        // Номер экрана Xvfb выбирает сам и пишет в stdout.
        let mut server = Command::new("Xvfb")
            .args(["-displayfd", "1", "-screen", "0", &format!("{}x{}x24", SIZE.0, SIZE.1)])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("нужен Xvfb");
        let mut number = String::new();
        BufReader::new(server.stdout.take().unwrap()).read_line(&mut number).unwrap();
        assert!(!number.is_empty(), "Xvfb не запустился");
        let display = format!(":{}", number.trim());
        let (connection, number) = x11rb::connect(Some(&display)).unwrap();
        let root = connection.setup().roots[number].root;
        Self { server, display, connection, root, window: 0 }
    }

    fn atom(&self, name: &str) -> u32 {
        self.connection.intern_atom(false, name.as_bytes()).unwrap().reply().unwrap().atom
    }

    /// Оконного менеджера нет, поэтому окно программы лежит прямо на корневом.
    /// Окно могло исчезнуть, пока мы о нём спрашиваем: такие пропускаем.
    fn search(&self) -> Option<Window> {
        let (name, utf8) = (self.atom("_NET_WM_NAME"), self.atom("UTF8_STRING"));
        let windows = self.connection.query_tree(self.root).ok()?.reply().ok()?.children;
        windows.into_iter().rev().find(|&window| {
            let title = self.connection.get_property(false, window, name, utf8, 0, 1024);
            let titled =
                title.ok().and_then(|title| title.reply().ok()).is_some_and(|t| t.value == TITLE.as_bytes());
            let state = self.connection.get_window_attributes(window);
            titled
                && state.ok().and_then(|s| s.reply().ok()).is_some_and(|s| s.map_state == MapState::VIEWABLE)
        })
    }

    fn input(&self, kind: u8, detail: u8, x: usize, y: usize) {
        self.connection.xtest_fake_input(kind, detail, 0, self.root, x as i16, y as i16, 0).unwrap();
        self.connection.flush().unwrap();
        thread::sleep(Duration::from_millis(100));
    }
}

impl Screen for X11 {
    fn set_env(&self, command: &mut Command) {
        command.env("DISPLAY", &self.display).env("GDK_BACKEND", "x11").env_remove("WAYLAND_DISPLAY");
    }

    fn find_window(&mut self) -> bool {
        self.window = self.search().unwrap_or_default();
        self.window != 0
    }

    fn screenshot(&mut self) -> Picture {
        let image = self.connection.get_image(ImageFormat::Z_PIXMAP, self.root, 0, 0, SIZE.0, SIZE.1, !0);
        Picture::from_bgrx(SIZE.0.into(), SIZE.1.into(), &image.unwrap().reply().unwrap().data)
    }

    fn click(&mut self, x: usize, y: usize) {
        self.input(MOTION_NOTIFY_EVENT, 0, x, y);
        thread::sleep(Duration::from_millis(100));
        self.input(BUTTON_PRESS_EVENT, 1, 0, 0);
        self.input(BUTTON_RELEASE_EVENT, 1, 0, 0);
    }

    /// Просит окно закрыться, как это делает оконный менеджер.
    fn close_window(&mut self) {
        let data = [self.atom("WM_DELETE_WINDOW"), x11rb::CURRENT_TIME, 0, 0, 0];
        let message = ClientMessageEvent::new(32, self.window, self.atom("WM_PROTOCOLS"), data);
        self.connection.send_event(false, self.window, EventMask::NO_EVENT, message).unwrap();
        self.connection.flush().unwrap();
        // Ответ сервера значит, что сообщение дошло.
        let _ = self
            .connection
            .get_property(false, self.root, AtomEnum::WM_NAME, AtomEnum::ANY, 0, 1)
            .unwrap()
            .reply();
    }
}

impl Drop for X11 {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
    }
}
