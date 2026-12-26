//! Windows: mpv создаёт дочернее окно внутри нашего, WebView2 лежит над ним.

use libmpv2::Mpv;
use tauri::WebviewWindow;

use crate::player::common_options;

pub fn create(window: &WebviewWindow) -> anyhow::Result<&'static Mpv> {
    let wid = window.hwnd()?.0 as i64;
    let mpv = Mpv::with_initializer(|init| {
        common_options(&init)?;
        init.set_option("wid", wid)?;
        init.set_option("vo", "gpu-next,gpu")?;
        init.set_option("force-window", "yes")
    })?;
    // Плеер живёт столько же, сколько приложение.
    Ok(Box::leak(Box::new(mpv)))
}

/// Окно уже передано mpv при создании, ждать нечего.
pub fn attach(
    _window: &WebviewWindow,
    _mpv: &'static Mpv,
    on_ready: impl FnOnce() + Send + 'static,
) -> anyhow::Result<()> {
    on_ready();
    Ok(())
}
