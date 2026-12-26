//! Настоящий рабочий стол Windows.

use std::{process::Command, ptr::null_mut, thread, time::Duration};

use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, ClientToScreen, CreateCompatibleBitmap,
        CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SRCCOPY,
        SelectObject,
    },
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetThreadDpiAwarenessContext},
        Input::KeyboardAndMouse::{MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, mouse_event},
        WindowsAndMessaging::{
            FindWindowW, GetClientRect, HWND_TOPMOST, PostMessageW, SWP_SHOWWINDOW, SetCursorPos,
            SetWindowPos, WM_CLOSE,
        },
    },
};

use super::{Screen, TITLE};
use crate::picture::Picture;

/// На серверах GitHub экран всего 1024x768.
const SIZE: (f64, f64) = (980.0, 660.0);

pub struct Windows {
    window: HWND,
    scale: f64,
}

impl Default for Windows {
    fn default() -> Self {
        // SAFETY: меняет только режим координат этого потока.
        unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        Self { window: null_mut(), scale: 1.0 }
    }
}

impl Windows {
    /// Содержимое окна на экране: левый верхний угол и размер.
    fn area(&self) -> (POINT, i32, i32) {
        let (mut rect, mut corner) = (RECT::default(), POINT::default());
        // SAFETY: указатели ведут на живые переменные.
        unsafe {
            GetClientRect(self.window, &mut rect);
            ClientToScreen(self.window, &mut corner);
        }
        (corner, rect.right, rect.bottom)
    }
}

impl Screen for Windows {
    fn set_env(&self, _command: &mut Command) {}

    fn find_window(&mut self) -> bool {
        let title: Vec<u16> = TITLE.encode_utf16().chain([0]).collect();
        // SAFETY: строка заканчивается нулём и живёт до конца вызова.
        let window = unsafe { FindWindowW(std::ptr::null(), title.as_ptr()) };
        if window.is_null() {
            return false;
        }
        if self.window != window {
            self.window = window;
            // SAFETY: окно только что найдено; если его уже закрыли, вызовы вернут ошибку.
            unsafe {
                self.scale = f64::from(GetDpiForWindow(window)) / 96.0;
                let side = |side: f64| (side * self.scale).round() as i32;
                SetWindowPos(window, HWND_TOPMOST, 0, 0, side(SIZE.0), side(SIZE.1), SWP_SHOWWINDOW);
            }
        }
        true
    }

    fn screenshot(&mut self) -> Picture {
        let (corner, width, height) = self.area();
        let mut data = vec![0; (width * height * 4) as usize];
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                // Минус — строки сверху вниз.
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: буфер вмещает width × height точек по 4 байта; всё созданное освобождается здесь же.
        unsafe {
            let screen = GetDC(null_mut());
            let memory = CreateCompatibleDC(screen);
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let previous = SelectObject(memory, bitmap);
            BitBlt(memory, 0, 0, width, height, screen, corner.x, corner.y, SRCCOPY | CAPTUREBLT);
            SelectObject(memory, previous);
            GetDIBits(memory, bitmap, 0, height as u32, data.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(null_mut(), screen);
        }
        let full = Picture::from_bgrx(width as usize, height as usize, &data);
        // Дальше координаты не зависят от масштаба экрана.
        let small = |side: i32| (f64::from(side) / self.scale).round() as usize;
        let (small_width, small_height) = (small(width), small(height));
        let source = |at: usize, limit: usize| ((at as f64 * self.scale) as usize).min(limit - 1);
        let data = (0..small_height)
            .flat_map(|y| (0..small_width).map(move |x| (x, y)))
            .flat_map(|(x, y)| full.at(source(x, full.width), source(y, full.height)))
            .collect();
        Picture { width: small_width, height: small_height, data }
    }

    fn click(&mut self, x: usize, y: usize) {
        let (corner, ..) = self.area();
        let at = |side: usize| (side as f64 * self.scale).round() as i32;
        // SAFETY: функции не принимают указателей.
        unsafe {
            SetCursorPos(corner.x + at(x), corner.y + at(y));
            thread::sleep(Duration::from_millis(200));
            for event in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
                mouse_event(event, 0, 0, 0, 0);
            }
        }
    }

    fn close_window(&mut self) {
        // SAFETY: сообщение без указателей.
        unsafe { PostMessageW(self.window, WM_CLOSE, 0, 0) };
    }
}
