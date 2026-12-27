//! Вывод видео под webview: у каждой платформы свой.

#[cfg(target_os = "linux")]
#[path = "output/linux.rs"]
mod platform;

#[cfg(target_os = "macos")]
#[path = "output/macos.rs"]
mod platform;

#[cfg(windows)]
#[path = "output/windows.rs"]
mod platform;

pub use platform::{attach, create, show};
