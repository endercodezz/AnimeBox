//! macOS: mpv рисует в слой OpenGL, его NSView лежит под прозрачным WKWebView.
//! OpenGL в macOS устарел, но работает, а Metal в render API libmpv нет.
#![allow(deprecated, reason = "весь OpenGL в macOS помечен устаревшим")]

use std::{
    cell::{Cell, RefCell},
    ffi::{CString, c_void},
    ptr::{self, NonNull},
    sync::{
        OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context, ensure};
use dispatch2::{DispatchQueue, MainThreadBound};
use libloading::Library;
use libmpv2::{
    Mpv,
    render::{OpenGLInitParams, RenderContext, RenderParam, RenderParamApiType},
};
use objc2::{
    AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
    runtime::NSObject,
};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSResponder, NSView, NSWindowOrderingMode};
use objc2_core_foundation::CFTimeInterval;
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceSRGB};
use objc2_core_video::CVTimeStamp;
use objc2_foundation::NSRect;
use objc2_open_gl::{
    CGLChoosePixelFormat, CGLContextObj, CGLCreateContext, CGLOpenGLProfile, CGLPixelFormatAttribute,
    CGLPixelFormatObj, CGLRetainContext, CGLRetainPixelFormat, CGLSetCurrentContext,
};
use objc2_quartz_core::{CALayer, CAOpenGLLayer};
use tauri::WebviewWindow;

use crate::player::common_options;

const GL_VIEWPORT: u32 = 0x0BA2;
const GL_DRAW_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
const GL_COLOR_BUFFER_BIT: u32 = 0x4000;

/// Фон интерфейса, `--base` в `frontend/src/style.css`.
const BACKGROUND: [f32; 3] = [0x15 as f32 / 255.0, 0x16 as f32 / 255.0, 0x1A as f32 / 255.0];

/// Открыт ли плеер.
static WATCHING: AtomicBool = AtomicBool::new(false);

pub fn create(_window: &WebviewWindow) -> anyhow::Result<&'static Mpv> {
    let mpv = Mpv::with_initializer(|init| {
        common_options(&init)?;
        init.set_option("vo", "libmpv")
    })?;
    // Контекст рендера ссылается на mpv; оба живут до конца процесса.
    Ok(Box::leak(Box::new(mpv)))
}

/// Слой живёт вместе с окном и виден из-под интерфейса, когда страница пружинит у края или не успевает
/// за размером окна. Поэтому без плеера он закрашен фоном интерфейса, а не чёрным.
pub fn show(_mpv: &Mpv, visible: bool) -> libmpv2::Result<()> {
    WATCHING.store(visible, Ordering::Relaxed);
    redraw();
    Ok(())
}

/// Перерисовку слоя можно просить только в главном потоке.
fn redraw() {
    DispatchQueue::main().exec_async(|| {
        if let (Some(main), Some(layer)) = (MainThreadMarker::new(), LAYER.get()) {
            layer.get(main).setNeedsDisplay();
        }
    });
}

/// `on_ready` вызывается, когда mpv получил контекст OpenGL. Файл, открытый раньше,
/// играл бы без картинки: `vo=libmpv` не запускается без контекста.
pub fn attach(
    window: &WebviewWindow,
    mpv: &'static Mpv,
    on_ready: impl FnOnce() + Send + 'static,
) -> anyhow::Result<()> {
    window.with_webview(move |webview| match place_under(webview.inner(), mpv) {
        Ok(()) => on_ready(),
        Err(error) => tracing::error!("не удалось подключить видео: {error:#}"),
    })?;
    Ok(())
}

fn place_under(webview: *mut c_void, mpv: &'static Mpv) -> anyhow::Result<()> {
    let main = MainThreadMarker::new().context("вывод видео создаётся не в главном потоке")?;
    // SAFETY: Tauri передаёт живой WKWebView, а это наследник NSView. Мы в главном потоке.
    let webview = unsafe { webview.cast::<NSView>().as_ref() }.context("нет webview")?;
    // SAFETY: родитель принадлежит окну и живёт, пока мы с ним работаем.
    let parent = unsafe { webview.superview() }.context("webview ни в чём не лежит")?;

    let gl = OpenGl::new()?;
    if !gl.accelerated
        && let Err(error) = mpv.command("apply-profile", &["fast"])
    {
        tracing::error!("не удалось упростить вывод: {error}");
    }
    let mut context = mpv.create_render_context([
        RenderParam::ApiType(RenderParamApiType::OpenGl),
        RenderParam::InitParams(OpenGLInitParams {
            get_proc_address: |_: &(), name| gl_function(name),
            ctx: (),
        }),
    ])?;
    // Из этого вызова нельзя обращаться к mpv.
    context.set_update_callback(redraw);

    let layer = VideoLayer::new(gl, context);
    let view = VideoView::new(main, parent.bounds());
    view.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable,
    );
    // Слой задаём раньше setWantsLayer: так NSView берёт наш, а не создаёт свой.
    view.setLayer(Some(&layer));
    view.setWantsLayer(true);
    let _ = LAYER.set(MainThreadBound::new(layer, main));
    parent.addSubview_positioned_relativeTo(&view, NSWindowOrderingMode::Below, Some(webview));
    Ok(())
}

/// Окно одно, поэтому и слой один.
static LAYER: OnceLock<MainThreadBound<Retained<VideoLayer>>> = OnceLock::new();

struct OpenGl {
    context: CGLContextObj,
    format: CGLPixelFormatObj,
    accelerated: bool,
}

impl OpenGl {
    /// Контекст остаётся текущим: он нужен mpv при создании вывода, иначе не будет VideoToolbox.
    fn new() -> anyhow::Result<Self> {
        let (format, accelerated) = [true, false]
            .into_iter()
            .find_map(|accelerated| Some((Self::format(accelerated)?, accelerated)))
            .context("нет OpenGL 3.2")?;
        let mut context: CGLContextObj = ptr::null_mut();
        // SAFETY: формат создан выше, указатель на результат живёт всё время вызова.
        unsafe {
            CGLCreateContext(format, ptr::null_mut(), NonNull::from(&mut context));
            ensure!(!context.is_null(), "контекст OpenGL не создан");
            CGLSetCurrentContext(context);
        }
        Ok(Self { context, format, accelerated })
    }

    /// Без видеокарты, например в виртуальной машине, остаётся программный OpenGL.
    fn format(accelerated: bool) -> Option<CGLPixelFormatObj> {
        let mut attributes = vec![
            CGLPixelFormatAttribute::CGLPFAOpenGLProfile,
            CGLPixelFormatAttribute(CGLOpenGLProfile::CGLOGLPVersion_3_2_Core.0),
            CGLPixelFormatAttribute::CGLPFADoubleBuffer,
        ];
        if accelerated {
            attributes.extend([
                CGLPixelFormatAttribute::CGLPFAAccelerated,
                CGLPixelFormatAttribute::CGLPFASupportsAutomaticGraphicsSwitching,
            ]);
        }
        attributes.push(CGLPixelFormatAttribute(0));
        let (mut format, mut count): (CGLPixelFormatObj, _) = (ptr::null_mut(), 0);
        // SAFETY: список заканчивается нулём, указатели на результаты живут всё время вызова.
        unsafe {
            CGLChoosePixelFormat(
                NonNull::from(&mut attributes[0]),
                NonNull::from(&mut format),
                NonNull::from(&mut count),
            );
        }
        (!format.is_null()).then_some(format)
    }
}

struct Video {
    gl: OpenGl,
    context: RefCell<RenderContext<'static>>,
    /// Иногда система сообщает номер 0, хотя рисовать нужно в прежний буфер.
    framebuffer: Cell<i32>,
}

define_class!(
    // SAFETY: CAOpenGLLayer не требует от наследников ничего особого, Drop мы не добавляем.
    #[unsafe(super(CAOpenGLLayer, CALayer, NSObject))]
    #[name = "AnimeBoxVideoLayer"]
    #[ivars = Video]
    struct VideoLayer;

    impl VideoLayer {
        #[unsafe(method(copyCGLPixelFormatForDisplayMask:))]
        fn copy_format(&self, _displays: u32) -> CGLPixelFormatObj {
            // SAFETY: формат живёт вместе со слоем; система освободит только свою ссылку.
            unsafe { CGLRetainPixelFormat(self.ivars().gl.format) }
        }

        /// Слой рисует в том же контексте, с которым создан вывод mpv.
        #[unsafe(method(copyCGLContextForPixelFormat:))]
        fn copy_context(&self, _format: CGLPixelFormatObj) -> CGLContextObj {
            // SAFETY: контекст живёт вместе со слоем; система освободит только свою ссылку.
            unsafe { CGLRetainContext(self.ivars().gl.context) }
        }

        #[unsafe(method(drawInCGLContext:pixelFormat:forLayerTime:displayTime:))]
        fn draw(
            &self,
            context: CGLContextObj,
            _format: CGLPixelFormatObj,
            _layer_time: CFTimeInterval,
            _display_time: *const CVTimeStamp,
        ) {
            // SAFETY: контекст передала система, он живёт всё время вызова.
            unsafe { CGLSetCurrentContext(context) };
            self.ivars().draw();
        }
    }
);

impl VideoLayer {
    fn new(gl: OpenGl, context: RenderContext<'static>) -> Retained<Self> {
        let video = Video { gl, context: RefCell::new(context), framebuffer: Cell::new(0) };
        let layer = Self::alloc().set_ivars(video);
        // SAFETY: `init` есть у каждого CALayer.
        let layer: Retained<Self> = unsafe { msg_send![super(layer), init] };
        layer.setNeedsDisplayOnBoundsChange(true);
        layer.setOpaque(true);
        // Иначе на экранах с широким охватом цвета фон и видео ярче, чем нужно.
        // SAFETY: системная константа, она есть всегда.
        layer.setColorspace(CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB })).as_deref());
        layer
    }
}

impl Video {
    fn draw(&self) {
        let mut viewport = [0; 4];
        let mut framebuffer = [0];
        gl_integers(GL_VIEWPORT, &mut viewport);
        gl_integers(GL_DRAW_FRAMEBUFFER_BINDING, &mut framebuffer);
        if framebuffer[0] != 0 {
            self.framebuffer.set(framebuffer[0]);
        }
        let [_, _, width, height] = viewport;
        if !WATCHING.load(Ordering::Relaxed) {
            fill_background();
        } else if let Err(error) =
            self.context.borrow().render::<()>(self.framebuffer.get(), width, height, true)
        {
            tracing::error!("кадр не нарисован: {error}");
        }
        if let Some(flush) = NonNull::new(gl_function("glFlush")) {
            // SAFETY: `void glFlush(void)` из системного OpenGL, контекст текущий.
            unsafe { std::mem::transmute::<NonNull<c_void>, unsafe extern "C" fn()>(flush)() };
        }
    }
}

define_class!(
    // SAFETY: NSView не требует от наследников ничего особого, Drop мы не добавляем.
    #[unsafe(super(NSView, NSResponder, NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "AnimeBoxVideoView"]
    struct VideoView;

    impl VideoView {
        /// Окно появилось или переехало на экран с другой плотностью точек.
        #[unsafe(method(viewDidChangeBackingProperties))]
        fn density_changed(&self) {
            // SAFETY: родительский метод с той же подписью.
            unsafe { msg_send![super(self), viewDidChangeBackingProperties] }
            if let (Some(window), Some(layer)) = (self.window(), self.layer()) {
                layer.setContentsScale(window.backingScaleFactor());
                layer.setNeedsDisplay();
            }
        }
    }
);

impl VideoView {
    fn new(main: MainThreadMarker, frame: NSRect) -> Retained<Self> {
        // SAFETY: `initWithFrame:` — основной конструктор NSView.
        unsafe { msg_send![super(Self::alloc(main).set_ivars(())), initWithFrame: frame] }
    }
}

fn gl_integers(name: u32, values: &mut [i32]) {
    if let Some(get) = NonNull::new(gl_function("glGetIntegerv")) {
        // SAFETY: подпись из заголовков OpenGL. Места хватает: рамка — четыре числа, номер буфера — одно.
        unsafe {
            let get: unsafe extern "C" fn(u32, *mut i32) = std::mem::transmute(get);
            get(name, values.as_mut_ptr());
        }
    }
}

fn fill_background() {
    let (Some(color), Some(clear)) =
        (NonNull::new(gl_function("glClearColor")), NonNull::new(gl_function("glClear")))
    else {
        return;
    };
    let [red, green, blue] = BACKGROUND;
    // SAFETY: подписи из заголовков OpenGL, контекст и буфер выбрала система.
    unsafe {
        let color: unsafe extern "C" fn(f32, f32, f32, f32) = std::mem::transmute(color);
        let clear: unsafe extern "C" fn(u32) = std::mem::transmute(clear);
        color(red, green, blue, 1.0);
        clear(GL_COLOR_BUFFER_BIT);
    }
}

fn gl_function(name: &str) -> *mut c_void {
    static OPENGL: OnceLock<Option<Library>> = OnceLock::new();
    // SAFETY: системная библиотека без побочных эффектов при загрузке.
    let library = OPENGL.get_or_init(|| unsafe {
        Library::new("/System/Library/Frameworks/OpenGL.framework/OpenGL")
            .inspect_err(|error| tracing::error!("нет OpenGL: {error}"))
            .ok()
    });
    let (Some(library), Ok(name)) = (library, CString::new(name)) else { return ptr::null_mut() };
    // SAFETY: берём только адрес, подпись функции знает вызывающий.
    unsafe { library.get::<*mut c_void>(name.as_bytes_with_nul()) }.map_or(ptr::null_mut(), |found| *found)
}
