//! Wayland: sway без монитора. Мышь — по протоколу wlr-virtual-pointer.

use std::{
    fs,
    io::{Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use super::{Screen, TITLE};
use crate::picture::Picture;

const SIZE: (u32, u32) = (1280, 800);

pub struct Wayland {
    folder: PathBuf,
    server: Child,
    display: String,
    control: String,
    /// Живёт всё время проверки, иначе GTK не успевает подключить мышь.
    mouse: Option<Mouse>,
}

impl Wayland {
    pub fn start() -> Self {
        // Путь к сокету должен быть коротким, поэтому не в `target`.
        let folder = std::env::temp_dir().join(format!("animebox-sway-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        fs::set_permissions(&folder, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let config = folder.join("sway.conf");
        let text = format!(
            "output HEADLESS-1 resolution {}x{}\ndefault_border none\nxwayland disable\n",
            SIZE.0, SIZE.1
        );
        fs::write(&config, text).unwrap();
        let server = Command::new("sway")
            .arg("-c")
            .arg(&config)
            .env("XDG_RUNTIME_DIR", &folder)
            .env("WLR_BACKENDS", "headless")
            .env("WLR_LIBINPUT_NO_DEVICES", "1")
            .env("WLR_RENDERER", "pixman")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("нужен sway");
        let mut screen = Self { folder, server, display: String::new(), control: String::new(), mouse: None };
        screen.display = screen.wait_for_socket("wayland-");
        let control = screen.wait_for_socket("sway-ipc");
        screen.control = screen.folder.join(control).to_string_lossy().into_owned();
        screen.mouse = Some(Mouse::connect(&screen.folder.join(&screen.display)));
        screen
    }

    fn wait_for_socket(&self, prefix: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            let names = fs::read_dir(&self.folder).unwrap().flatten();
            let mut names = names.map(|entry| entry.file_name().to_string_lossy().into_owned());
            if let Some(name) = names.find(|name| name.starts_with(prefix) && !name.ends_with(".lock")) {
                return name;
            }
            thread::sleep(Duration::from_millis(100));
        }
        panic!("sway не запустился: нет сокета {prefix}");
    }

    fn tool(&self, name: &str, args: &[&str]) -> Vec<u8> {
        let mut command = Command::new(name);
        self.set_env(&mut command);
        let output = command.args(args).output().unwrap_or_else(|error| panic!("{name}: {error}"));
        assert!(output.status.success(), "{name}: {}", String::from_utf8_lossy(&output.stderr));
        output.stdout
    }
}

impl Screen for Wayland {
    fn set_env(&self, command: &mut Command) {
        command
            .env("XDG_RUNTIME_DIR", &self.folder)
            .env("WAYLAND_DISPLAY", &self.display)
            .env("SWAYSOCK", &self.control)
            .env("GDK_BACKEND", "wayland")
            .env_remove("DISPLAY");
    }

    fn find_window(&mut self) -> bool {
        String::from_utf8_lossy(&self.tool("swaymsg", &["-t", "get_tree"])).contains(TITLE)
    }

    fn screenshot(&mut self) -> Picture {
        parse_ppm(&self.tool("grim", &["-t", "ppm", "-"])).expect("grim прислал не PPM")
    }

    fn click(&mut self, x: usize, y: usize) {
        self.mouse.as_mut().unwrap().click(x as u32, y as u32);
    }

    fn close_window(&mut self) {
        self.tool("swaymsg", &["-q", "kill"]);
    }
}

impl Drop for Wayland {
    fn drop(&mut self) {
        let _ = self.server.kill();
        let _ = self.server.wait();
        let _ = fs::remove_dir_all(&self.folder);
    }
}

/// `P6`, ширина, высота, 255 и сразу точки по три байта.
fn parse_ppm(bytes: &[u8]) -> Option<Picture> {
    let mut rest = bytes;
    let mut word = || {
        let end = rest.iter().position(u8::is_ascii_whitespace)?;
        let word = std::str::from_utf8(&rest[..end]).ok()?;
        rest = &rest[end + 1..];
        Some(word)
    };
    let (kind, width, height, limit) = (word()?, word()?, word()?, word()?);
    let (width, height) = (width.parse().ok()?, height.parse().ok()?);
    (kind == "P6" && limit == "255" && rest.len() == width * height * 3).then(|| Picture {
        width,
        height,
        data: rest.to_vec(),
    })
}

struct Mouse {
    socket: UnixStream,
    started: Instant,
}

impl Mouse {
    const MANAGER: &str = "zwlr_virtual_pointer_manager_v1";
    // Номера объектов назначаем сами; первый — wl_display.
    const DISPLAY: u32 = 1;
    const REGISTRY: u32 = 2;
    const SYNC: u32 = 3;
    const FACTORY: u32 = 4;
    const POINTER: u32 = 5;

    fn connect(path: &Path) -> Self {
        let socket = UnixStream::connect(path).unwrap();
        socket.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        let mut mouse = Self { socket, started: Instant::now() };
        mouse.send(Self::DISPLAY, 1, &[Self::REGISTRY]); // wl_display.get_registry
        mouse.send(Self::DISPLAY, 0, &[Self::SYNC]); // wl_display.sync: ответ придёт после всего списка
        let name = mouse.manager_name();
        // Строка передаётся длиной, байтами с нулём на конце и добивкой до четырёх.
        let mut text = Self::MANAGER.as_bytes().to_vec();
        text.push(0);
        let length = text.len() as u32;
        text.resize(text.len().next_multiple_of(4), 0);
        let mut bind = vec![name, length];
        bind.extend(text.as_chunks().0.iter().map(|word| u32::from_ne_bytes(*word)));
        bind.extend([1, Self::FACTORY]);
        mouse.send(Self::REGISTRY, 0, &bind); // wl_registry.bind
        mouse.send(Self::FACTORY, 0, &[0, Self::POINTER]); // create_virtual_pointer
        mouse
    }

    fn send(&mut self, target: u32, opcode: u32, body: &[u32]) {
        let size = 8 + body.len() as u32 * 4;
        let words = [target, size << 16 | opcode];
        let bytes: Vec<u8> = words.iter().chain(body).flat_map(|word| word.to_ne_bytes()).collect();
        self.socket.write_all(&bytes).unwrap();
    }

    fn word(&mut self) -> u32 {
        let mut bytes = [0; 4];
        self.socket.read_exact(&mut bytes).expect("sway закрыл соединение");
        u32::from_ne_bytes(bytes)
    }

    fn manager_name(&mut self) -> u32 {
        let mut found = None;
        loop {
            let (target, head) = (self.word(), self.word());
            let mut body = vec![0; (head >> 16) as usize - 8];
            self.socket.read_exact(&mut body).unwrap();
            if target == Self::SYNC {
                return found.expect("sway не поддерживает виртуальную мышь");
            }
            // wl_registry.global: номер, длина имени, имя с нулём на конце.
            if target == Self::REGISTRY
                && body
                    .get(8..)
                    .is_some_and(|name| name.starts_with(format!("{}\0", Self::MANAGER).as_bytes()))
            {
                found = Some(u32::from_ne_bytes([body[0], body[1], body[2], body[3]]));
            }
        }
    }

    fn click(&mut self, x: u32, y: u32) {
        const LEFT_BUTTON: u32 = 0x110;
        for step in [4, 0] {
            let now = self.now();
            self.send(Self::POINTER, 1, &[now, x - step, y, SIZE.0, SIZE.1]); // motion_absolute
            self.send(Self::POINTER, 4, &[]); // frame
            thread::sleep(Duration::from_millis(150));
        }
        for pressed in [1, 0] {
            let now = self.now();
            self.send(Self::POINTER, 2, &[now, LEFT_BUTTON, pressed]); // button
            self.send(Self::POINTER, 4, &[]);
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn now(&self) -> u32 {
        self.started.elapsed().as_millis() as u32
    }
}
