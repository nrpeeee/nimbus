//! Linux: video inside the main window.
//!
//! Tauri's window holds the webview in a GTK box. That webview moves into a `GtkOverlay` above a `GtkGLArea`, and
//! mpv's frames are drawn into the GL area through its render API (`nimbus_playback_mpv::render`). The webview's
//! background is transparent, so video shows wherever the page doesn't paint, just like the Windows shell, and the
//! page keeps all mouse and keyboard input.
//!
//! mpv draws straight into the GL area's framebuffer, in GTK's context, from the area's render handler. Two details
//! matter there: mpv checks `glGetError` after its own calls, so errors already pending are cleared first (otherwise
//! mpv takes them for its own failures and draws nothing); and mpv leaves its own framebuffer bound, so the area's
//! is bound again before anything else draws (otherwise the video's alpha isn't made opaque and the picture comes
//! out dim, speckled or black).
//!
//! Everything GTK and GL happens on the main thread. The player calls [`GlSurface`] from other threads, so it hops
//! over to the main thread and waits there.

use gtk::glib;
use gtk::prelude::*;
use nimbus_playback_mpv::render::{NativeDisplay, RenderContext, RenderTarget, VideoSurface, run_or_call_off};
use std::cell::RefCell;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::OnceLock;
use std::time::Duration;

thread_local! {
    /// The video area (main thread only).
    static AREA: RefCell<Option<gtk::GLArea>> = const { RefCell::new(None) };
    /// The playing player's drawing state (main thread only).
    static VIDEO: RefCell<Option<Video>> = const { RefCell::new(None) };
}

/// Whether there's a GPU this user may draw with. A render node that can't be opened (a VM, WSL, a missing group)
/// means Mesa draws in software.
fn has_usable_gpu() -> bool {
    let Ok(nodes) = std::fs::read_dir("/dev/dri") else { return false };
    nodes
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("renderD"))
        .any(|e| std::fs::OpenOptions::new().read(true).write(true).open(e.path()).is_ok())
}

/// How GTK should combine the page with the video area, as a `GDK_GL` value, or `None` to leave it alone. By default
/// GTK on X11 binds the page's pixmap as a texture, which comes out black with software OpenGL: the whole window
/// stays black. Copying the page instead works everywhere, and only the page is copied, not the video.
pub fn gdk_gl_workaround() -> Option<&'static str> {
    (std::env::var_os("GDK_GL").is_none() && !has_usable_gpu()).then_some("software-draw-surface")
}

/// Put a video area underneath the window's webview. Call on the main thread, with the window's `transparent`
/// setting on (an RGBA visual; without it WebKitGTK paints its transparent background black).
pub fn install(win: &tauri::WebviewWindow) -> Result<(), String> {
    let vbox = win.default_vbox().map_err(|e| format!("no window box: {e}"))?;
    let webview = find_webview(vbox.upcast_ref()).ok_or("the webview isn't where it was expected")?;
    // Usually the window's box itself, but a wrapper around the webview in some Tauri/wry versions.
    let parent = webview.parent().and_then(|p| p.dynamic_cast::<gtk::Container>().ok()).unwrap_or_else(|| vbox.clone().upcast());
    make_transparent(&webview)?;
    let area = gtk::GLArea::new();
    area.set_auto_render(false);
    // Blended as premultiplied color: every pixel is drawn opaque (see `draw`).
    area.set_has_alpha(true);
    area.set_hexpand(true);
    area.set_vexpand(true);
    area.connect_render(|area, _| {
        draw(area);
        glib::Propagation::Stop
    });
    // The player's drawing state goes with the area.
    area.connect_unrealize(|_| teardown());
    let focused = webview.has_focus();
    parent.remove(&webview);
    let overlay = gtk::Overlay::new();
    overlay.add(&area);
    overlay.add_overlay(&webview);
    if let Some(parent_box) = parent.dynamic_cast_ref::<gtk::Box>() {
        parent_box.pack_start(&overlay, true, true, 0);
    } else {
        parent.add(&overlay);
    }
    overlay.show_all();
    if focused {
        webview.grab_focus();
    }
    AREA.with(|a| *a.borrow_mut() = Some(area));
    Ok(())
}

/// The webview, however deep in the window's widgets it sits.
fn find_webview(root: &gtk::Widget) -> Option<gtk::Widget> {
    if root.type_().name() == "WebKitWebView" {
        return Some(root.clone());
    }
    let container = root.dynamic_cast_ref::<gtk::Container>()?;
    container.children().iter().find_map(find_webview)
}

/// Clear WebKit's own background, so the page's transparent parts show the video area underneath.
fn make_transparent(webview: &gtk::Widget) -> Result<(), String> {
    use glib::translate::ToGlibPtr;
    let f = dlsym(libc::RTLD_DEFAULT, c"webkit_web_view_set_background_color");
    if f.is_null() {
        return Err("WebKitGTK has no webkit_web_view_set_background_color".into());
    }
    let clear = gtk::gdk::ffi::GdkRGBA { red: 0.0, green: 0.0, blue: 0.0, alpha: 0.0 };
    let raw: *mut gtk::ffi::GtkWidget = webview.to_glib_none().0;
    // SAFETY: `webview` is a WebKitWebView (found by type name) and the function takes it and a GdkRGBA.
    unsafe {
        std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *const gtk::gdk::ffi::GdkRGBA)>(f)(raw.cast(), &clear);
    }
    Ok(())
}

/// One player's drawing state.
struct Video {
    mpv: RenderContext,
}

/// The [`VideoSurface`] the player uses.
pub struct GlSurface;

impl VideoSurface for GlSurface {
    fn attach(&self, target: RenderTarget) -> Result<(), String> {
        on_main(move || {
            teardown(); // a previous player that wasn't detached
            let area = AREA.with(|a| a.borrow().clone()).ok_or("no video area")?;
            if !area.is_realized() {
                return Err("the video area isn't on screen".to_owned());
            }
            area.make_current();
            if let Some(e) = area.error() {
                return Err(format!("OpenGL unavailable: {e}"));
            }
            let gl = gl_loader()?;
            // SAFETY: the area's context was just made current on this (the main) thread.
            unsafe { gl.drain_errors() };
            // SAFETY: as above; `get_proc_address` resolves names in that context and is a plain function; the
            // display is the one GTK draws with.
            let mut mpv = unsafe { target.create_gl(get_proc_address, std::ptr::null_mut(), native_display()) }?;
            mpv.set_update_callback(|| {
                // On an mpv thread: just ask GTK to draw again.
                glib::MainContext::default().invoke(|| {
                    AREA.with(|a| {
                        if let Some(a) = &*a.borrow() {
                            a.queue_render();
                        }
                    })
                });
            });
            VIDEO.with(|v| *v.borrow_mut() = Some(Video { mpv }));
            area.queue_render();
            Ok(())
        })
        .unwrap_or_else(|| Err("the window has closed".to_owned()))
    }

    fn detach(&self) -> bool {
        on_main(teardown).is_some()
    }
}

/// Free the player's render context, with the context it was made in current. Main thread.
fn teardown() {
    let Some(v) = VIDEO.with(|v| v.borrow_mut().take()) else { return };
    let area = AREA.with(|a| a.borrow().clone());
    if let Some(a) = area.as_ref().filter(|a| a.is_realized()) {
        a.make_current();
    }
    drop(v); // mpv's render context must go before mpv itself
    if let Some(a) = area {
        a.queue_render(); // back to black
    }
}

/// Run `f` on the main thread and wait for it. `None`: the main thread didn't get to it in time, and now never will.
fn on_main<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let ctx = glib::MainContext::default();
    if ctx.is_owner() {
        return Some(f());
    }
    run_or_call_off(|job| ctx.invoke(job), Duration::from_secs(10), f)
}

/// The GL area's render handler: have mpv draw the current frame into the area's framebuffer. Black when nothing
/// plays.
fn draw(area: &gtk::GLArea) {
    let Ok(gl) = gl_loader() else { return };
    let scale = area.scale_factor();
    let (w, h) = (area.allocated_width() * scale, area.allocated_height() * scale);
    let mut target: c_int = 0;
    // SAFETY: GTK made the area's context current for the render signal. The query returns one int; the errors
    // cleared are GTK's, which mpv would otherwise take for its own.
    unsafe {
        (gl.get_integerv)(GL_FRAMEBUFFER_BINDING, &mut target);
        gl.drain_errors();
    }
    let drawn = VIDEO.with(|v| match &*v.borrow() {
        Some(v) if w > 0 && h > 0 => match v.mpv.render(target, w, h, true) {
            Ok(()) => true,
            Err(e) => {
                tracing::debug!("mpv render: {e}");
                false
            }
        },
        _ => false,
    });
    // SAFETY: GTK's context is current.
    unsafe {
        // mpv leaves its own framebuffer bound; what follows (and GTK) must go to the area's.
        (gl.bind_framebuffer)(GL_FRAMEBUFFER, target as u32);
        // mpv may leave errors of its own; GTK checks for errors too.
        gl.drain_errors();
        if drawn {
            // The window has an alpha channel (so the webview can be see-through); the video under it must not be.
            (gl.color_mask)(0, 0, 0, 1);
            (gl.clear_color)(0.0, 0.0, 0.0, 1.0);
            (gl.clear)(GL_COLOR_BUFFER_BIT);
            (gl.color_mask)(1, 1, 1, 1);
        } else {
            // Nothing playing: black, fully opaque, in one pass.
            (gl.clear_color)(0.0, 0.0, 0.0, 1.0);
            (gl.clear)(GL_COLOR_BUFFER_BIT);
        }
    }
}

impl GlLoader {
    /// Clear pending GL errors (at most a few: glGetError returns one per call).
    ///
    /// # Safety
    /// A GL context must be current.
    unsafe fn drain_errors(&self) {
        for _ in 0..16 {
            // SAFETY: as above.
            if unsafe { (self.get_error)() } == 0 {
                break;
            }
        }
    }
}

const GL_FRAMEBUFFER: u32 = 0x8D40;
const GL_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
const GL_COLOR_BUFFER_BIT: u32 = 0x4000;

type GetProc = unsafe extern "C" fn(*const c_char) -> *mut c_void;

macro_rules! gl_functions {
    ($($field:ident: $name:literal => fn($($arg:ty),*) $(-> $ret:ty)?;)*) => {
        /// How to find GL functions in GTK's context, and the few this module calls itself.
        struct GlLoader {
            get_proc: GetProc,
            /// Also searched, for core functions an EGL lookup may not return.
            lib: *mut c_void,
            $($field: unsafe extern "C" fn($($arg),*) $(-> $ret)?,)*
        }

        fn bind_gl(get_proc: GetProc, lib: *mut c_void) -> Result<GlLoader, String> {
            let find = |name: &CStr| {
                // SAFETY: valid name; the result is a GL function pointer or null.
                let p = unsafe { get_proc(name.as_ptr()) };
                if p.is_null() { dlsym(lib, name) } else { p }
            };
            Ok(GlLoader {
                get_proc,
                lib,
                $($field: {
                    let p = find($name);
                    if p.is_null() {
                        return Err(format!("GL function {:?} missing", $name));
                    }
                    // SAFETY: the GL function has this signature.
                    unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn($($arg),*) $(-> $ret)?>(p) }
                },)*
            })
        }
    };
}

gl_functions! {
    get_integerv: c"glGetIntegerv" => fn(u32, *mut c_int);
    get_error: c"glGetError" => fn() -> u32;
    clear_color: c"glClearColor" => fn(f32, f32, f32, f32);
    clear: c"glClear" => fn(u32);
    color_mask: c"glColorMask" => fn(u8, u8, u8, u8);
    bind_framebuffer: c"glBindFramebuffer" => fn(u32, u32);
}

// SAFETY: plain function pointers and a dlopen handle, which may be used from any thread.
unsafe impl Send for GlLoader {}
unsafe impl Sync for GlLoader {}

static LOADER: OnceLock<Result<GlLoader, String>> = OnceLock::new();

/// Decided the first time it's needed, with GTK's context current: EGL if GTK uses it (Wayland; X11 with EGL),
/// otherwise GLX.
fn gl_loader() -> Result<&'static GlLoader, String> {
    LOADER.get_or_init(load_gl).as_ref().map_err(Clone::clone)
}

fn dlopen(name: &CStr, flags: c_int) -> *mut c_void {
    // SAFETY: valid NUL-terminated name; loading a system GL library runs no user code.
    unsafe { libc::dlopen(name.as_ptr(), flags) }
}

fn dlsym(lib: *mut c_void, name: &CStr) -> *mut c_void {
    // SAFETY: `lib` is a handle from dlopen (or RTLD_DEFAULT); valid name.
    unsafe { libc::dlsym(lib, name.as_ptr()) }
}

fn load_gl() -> Result<GlLoader, String> {
    // Only look at EGL if it's already loaded: then GTK may be drawing with it.
    let egl = dlopen(c"libEGL.so.1", libc::RTLD_LAZY | libc::RTLD_NOLOAD);
    let egl_current = if egl.is_null() { std::ptr::null_mut() } else { dlsym(egl, c"eglGetCurrentContext") };
    // SAFETY: eglGetCurrentContext takes no arguments and returns a handle (null: no current EGL context).
    let uses_egl = !egl_current.is_null()
        && !unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn() -> *mut c_void>(egl_current)() }.is_null();
    let (lib, get_proc) = if uses_egl {
        (egl, dlsym(egl, c"eglGetProcAddress"))
    } else {
        let gl = dlopen(c"libGL.so.1", libc::RTLD_LAZY);
        if gl.is_null() {
            return Err("libGL.so.1 not found".into());
        }
        (gl, dlsym(gl, c"glXGetProcAddressARB"))
    };
    if get_proc.is_null() {
        return Err("no GL function loader".into());
    }
    // SAFETY: both lookups have this signature.
    let get_proc: GetProc = unsafe { std::mem::transmute::<*mut c_void, GetProc>(get_proc) };
    let loader = bind_gl(get_proc, lib)?;
    tracing::info!(egl = uses_egl, "in-window video: OpenGL ready");
    Ok(loader)
}

/// mpv's lookup callback.
unsafe extern "C" fn get_proc_address(_ctx: *mut c_void, name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return std::ptr::null_mut();
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let Ok(l) = gl_loader() else { return std::ptr::null_mut() };
        // SAFETY: mpv passes a NUL-terminated name.
        let p = unsafe { (l.get_proc)(name) };
        if p.is_null() {
            // SAFETY: as above.
            unsafe { libc::dlsym(l.lib, name) }
        } else {
            p
        }
    }))
    .unwrap_or(std::ptr::null_mut())
}

/// GTK's display connection, so mpv can hand hardware-decoded frames to the GPU without copying. Only offered when
/// the machine has a GPU render node: mpv sets up VA-API with it straight away, and libva can crash doing that
/// without one (seen with a software-only Wayland session).
fn native_display() -> NativeDisplay {
    use glib::translate::ToGlibPtr;
    if !has_usable_gpu() {
        return NativeDisplay::None;
    }
    let Some(display) = gtk::gdk::Display::default() else { return NativeDisplay::None };
    let raw: *mut gtk::gdk::ffi::GdkDisplay = display.to_glib_none().0;
    let getter = |name: &CStr| {
        let f = dlsym(libc::RTLD_DEFAULT, name);
        if f.is_null() {
            return std::ptr::null_mut();
        }
        // SAFETY: both GDK getters take the display and return the native handle.
        unsafe { std::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void) -> *mut c_void>(f)(raw.cast()) }
    };
    match display.type_().name() {
        "GdkX11Display" => NativeDisplay::X11(getter(c"gdk_x11_display_get_xdisplay")),
        "GdkWaylandDisplay" => NativeDisplay::Wayland(getter(c"gdk_wayland_display_get_wl_display")),
        _ => NativeDisplay::None,
    }
}
