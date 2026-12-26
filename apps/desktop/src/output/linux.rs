//! Linux: mpv рисует в GtkGLArea, webview лежит над ней в GtkOverlay.
//! Чужих окон нет, поэтому способ одинаков для Wayland и X11.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
    rc::Rc,
    sync::OnceLock,
};

use anyhow::Context;
use gtk::{glib, prelude::*};
use libloading::Library;
use libmpv2::{
    Mpv,
    render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType},
};
use tauri::WebviewWindow;

use crate::player::common_options;

pub fn create(_window: &WebviewWindow) -> anyhow::Result<&'static Mpv> {
    epoxy_library()?;
    // SAFETY: вызывается из setup() в главном потоке, до запуска потоков mpv.
    // GTK включает системную локаль, а mpv требует точку в дробных числах.
    unsafe { libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr()) };

    let mpv = Mpv::with_initializer(|init| {
        common_options(&init)?;
        init.set_option("vo", "libmpv")
    })?;
    // Контекст рендера ссылается на mpv; оба живут до конца процесса.
    Ok(Box::leak(Box::new(mpv)))
}

/// Контекст OpenGL принадлежит GTK и живёт вместе с окном.
pub fn show(_mpv: &Mpv, _visible: bool) -> libmpv2::Result<()> {
    Ok(())
}

/// `on_ready` вызывается, когда mpv получил контекст OpenGL. Файл, открытый раньше,
/// играл бы без картинки: `vo=libmpv` не запускается без контекста.
pub fn attach(
    window: &WebviewWindow,
    mpv: &'static Mpv,
    on_ready: impl FnOnce() + Send + 'static,
) -> anyhow::Result<()> {
    window.with_webview(move |webview| {
        if let Err(error) = place_under(&webview.inner(), mpv, on_ready) {
            tracing::error!("не удалось подключить видео: {error:#}");
        }
    })?;
    Ok(())
}

fn place_under(
    webview: &impl IsA<gtk::Widget>,
    mpv: &'static Mpv,
    on_ready: impl FnOnce() + 'static,
) -> anyhow::Result<()> {
    let parent =
        webview.parent().and_then(|p| p.downcast::<gtk::Box>().ok()).context("webview лежит не в GtkBox")?;

    let area = gtk::GLArea::new();
    area.set_auto_render(false);
    area.set_hexpand(true);
    area.set_vexpand(true);
    connect_mpv(&area, mpv, on_ready);

    let overlay = gtk::Overlay::new();
    parent.remove(webview);
    overlay.add(&area);
    overlay.add_overlay(webview);
    parent.pack_start(&overlay, true, true, 0);
    overlay.show_all();
    Ok(())
}

fn connect_mpv(area: &gtk::GLArea, mpv: &'static Mpv, on_ready: impl FnOnce() + 'static) {
    let on_ready = Cell::new(Some(on_ready));
    let context: Rc<RefCell<Option<RenderContext<'static>>>> = Rc::default();

    area.connect_realize({
        let context = context.clone();
        move |area| {
            area.make_current();
            if let Some(error) = area.error() {
                tracing::error!("нет OpenGL: {error}");
                return;
            }
            if software_opengl()
                && let Err(error) = mpv.command("apply-profile", &["fast"])
            {
                tracing::error!("не удалось упростить вывод: {error}");
            }
            match create_context(area, mpv) {
                Ok(created) => {
                    *context.borrow_mut() = Some(created);
                    if let Some(on_ready) = on_ready.take() {
                        on_ready();
                    }
                }
                Err(error) => tracing::error!("mpv не принял контекст OpenGL: {error}"),
            }
        }
    });

    area.connect_unrealize({
        let context = context.clone();
        move |area| {
            // Освобождать нужно при активном контексте OpenGL.
            area.make_current();
            context.borrow_mut().take();
        }
    });

    area.connect_render(move |area, _| {
        if let Some(context) = context.borrow().as_ref() {
            let scale = area.scale_factor();
            let (width, height) = (area.allocated_width() * scale, area.allocated_height() * scale);
            if let Err(error) = context.render::<()>(current_framebuffer(), width, height, true) {
                tracing::error!("кадр не нарисован: {error}");
            }
        }
        glib::Propagation::Stop
    });
}

fn create_context(area: &gtk::GLArea, mpv: &'static Mpv) -> libmpv2::Result<RenderContext<'static>> {
    let mut params = vec![
        RenderParam::ApiType(RenderParamApiType::OpenGl),
        RenderParam::InitParams(OpenGLInitParams {
            get_proc_address: |_: &(), name| gl_function(name),
            ctx: (),
        }),
    ];
    params.extend(native_display(&area.display()));

    let mut context = mpv.create_render_context(params)?;
    let area: glib::SendWeakRef<gtk::GLArea> = area.downgrade().into();
    context.set_update_callback(move || {
        let area = area.clone();
        glib::MainContext::default().invoke_with_priority(glib::Priority::DEFAULT, move || {
            if let Some(area) = area.upgrade() {
                area.queue_render();
            }
        });
    });
    Ok(context)
}

/// Соединение с дисплеем: с ним mpv передаёт кадры VA-API в OpenGL без копирования.
/// Без видеокарты не передаём: libva 2.20 в Wayland падает, если в `/dev/dri` нет видеокарты
/// (папка при этом может быть, как на серверах GitHub).
fn native_display(display: &gtk::gdk::Display) -> Option<RenderParam<()>> {
    use gtk::glib::translate::ToGlibPtr;

    if software_opengl() || !has_gpu() {
        return None;
    }

    let raw: *mut gtk::gdk::ffi::GdkDisplay = display.to_glib_none().0;
    // SAFETY: тип дисплея проверен по имени класса; указатель живёт до конца процесса.
    unsafe {
        match display.type_().name() {
            "GdkWaylandDisplay" => Some(RenderParam::WaylandDisplay(
                gdk_wayland_sys::gdk_wayland_display_get_wl_display(raw.cast()) as *const c_void,
            )),
            "GdkX11Display" => Some(RenderParam::X11Display(gdk_x11_sys::gdk_x11_display_get_xdisplay(
                raw.cast(),
            ) as *const c_void)),
            _ => None,
        }
    }
}

fn has_gpu() -> bool {
    std::fs::read_dir("/dev/dri").is_ok_and(|entries| {
        entries.flatten().any(|entry| entry.file_name().to_string_lossy().starts_with("renderD"))
    })
}

/// libepoxy сама выбирает GLX или EGL, поэтому способ поиска функций один на Wayland и X11.
fn epoxy_library() -> anyhow::Result<&'static Library> {
    static LIBRARY: OnceLock<Library> = OnceLock::new();
    if let Some(library) = LIBRARY.get() {
        return Ok(library);
    }
    // SAFETY: обычная библиотека без побочных эффектов, GTK уже её загрузил.
    let library = unsafe { Library::new("libepoxy.so.0") }.context("нет libepoxy")?;
    Ok(LIBRARY.get_or_init(|| library))
}

fn gl_function(name: &str) -> *mut c_void {
    let Ok(library) = epoxy_library() else {
        return std::ptr::null_mut();
    };
    // SAFETY: libepoxy экспортирует `epoxy_<имя>` как переменную с указателем на функцию.
    unsafe { library.get::<*const *mut c_void>(format!("epoxy_{name}").as_bytes()) }
        .map_or(std::ptr::null_mut(), |variable| unsafe { **variable })
}

/// OpenGL без видеокарты. Фильтры масштабирования mpv дают на нём чёрный кадр или неверные цвета
/// (так ведёт себя и обычный mpv), а простой профиль `fast` работает.
fn software_opengl() -> bool {
    const GL_RENDERER: u32 = 0x1F01;
    let function = gl_function("glGetString");
    if function.is_null() {
        return false;
    }
    // SAFETY: сигнатура glGetString из спецификации OpenGL; вызывается при активном контексте,
    // строка принадлежит драйверу и завершается нулём.
    let renderer = unsafe {
        let get_string: unsafe extern "C" fn(u32) -> *const std::ffi::c_char = std::mem::transmute(function);
        let name = get_string(GL_RENDERER);
        if name.is_null() {
            return false;
        }
        std::ffi::CStr::from_ptr(name).to_string_lossy()
    };
    ["llvmpipe", "softpipe", "swrast"].iter().any(|name| renderer.contains(name))
}

fn current_framebuffer() -> i32 {
    const GL_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
    let function = gl_function("glGetIntegerv");
    if function.is_null() {
        return 0;
    }
    let mut framebuffer = 0;
    // SAFETY: сигнатура glGetIntegerv из спецификации OpenGL; вызывается из обработчика render,
    // где GTK уже сделал контекст активным.
    unsafe {
        let get_integer: unsafe extern "C" fn(u32, *mut i32) = std::mem::transmute(function);
        get_integer(GL_FRAMEBUFFER_BINDING, &mut framebuffer);
    }
    framebuffer
}
