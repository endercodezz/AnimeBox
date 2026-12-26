//! Экран и мышь для проверок окна. Координаты считаются от угла окна.

use std::process::Command;

use crate::picture::Picture;

#[cfg(target_os = "linux")]
#[path = "wayland.rs"]
mod wayland_screen;
#[cfg(windows)]
#[path = "windows.rs"]
mod windows_screen;
#[cfg(target_os = "linux")]
#[path = "x11.rs"]
mod x11_screen;

#[cfg(target_os = "linux")]
pub use wayland_screen::Wayland;
#[cfg(windows)]
pub use windows_screen::Windows;
#[cfg(target_os = "linux")]
pub use x11_screen::X11;

const TITLE: &str = "AnimeBox: прототип видео";

pub trait Screen {
    /// Направляет программу на этот экран.
    fn set_env(&self, command: &mut Command);
    /// Окно появилось и готово к проверке.
    fn find_window(&mut self) -> bool;
    fn screenshot(&mut self) -> Picture;
    fn click(&mut self, x: usize, y: usize);
    fn close_window(&mut self);
}

#[cfg(target_os = "linux")]
pub fn x11() -> impl FnOnce() -> X11 {
    X11::start
}

#[cfg(target_os = "linux")]
pub fn wayland() -> impl FnOnce() -> Wayland {
    Wayland::start
}

#[cfg(windows)]
pub fn windows() -> impl FnOnce() -> Windows {
    Windows::default
}
