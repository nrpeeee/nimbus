//! Drawing video into the app's own OpenGL surface with libmpv's render API.
//!
//! This is how the Linux shell shows video inside the app window: mpv runs with `vo=libmpv`, and the shell owns a GL
//! surface (a GTK GL area underneath the webview) that asks mpv to draw each frame into it. The shell implements
//! [`VideoSurface`]; the player calls it when a player starts and stops, and the shell creates and drops the
//! [`RenderContext`] on its own UI thread, where its GL context is current.
//!
//! Order matters and is kept here: the render context exists before the file loads (otherwise mpv's video output finds
//! no context and gives up on video), and it is freed before the player is destroyed.

use crate::Handle;
use crate::ffi::{
    MPV_RENDER_PARAM_API_TYPE, MPV_RENDER_PARAM_FLIP_Y, MPV_RENDER_PARAM_INVALID, MPV_RENDER_PARAM_OPENGL_FBO,
    MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, MPV_RENDER_PARAM_WL_DISPLAY, MPV_RENDER_PARAM_X11_DISPLAY, Mpv, mpv_opengl_fbo,
    mpv_opengl_init_params, mpv_render_context, mpv_render_param,
};
use std::ffi::{c_char, c_int, c_void};
use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

/// Looks up an OpenGL function by name in the surface's current context (`glXGetProcAddressARB`, `eglGetProcAddress`).
pub type GetProcAddress = unsafe extern "C" fn(ctx: *mut c_void, name: *const c_char) -> *mut c_void;

/// The windowing system behind the GL surface, passed to mpv so hardware decoding can hand frames straight to the GPU
/// (VA-API through EGL/GLX). `None`: mpv copies decoded frames back instead.
#[derive(Debug, Clone, Copy, Default)]
pub enum NativeDisplay {
    #[default]
    None,
    /// An X11 `Display*`.
    X11(*mut c_void),
    /// A Wayland `wl_display*`.
    Wayland(*mut c_void),
}

/// Where the app shell draws video. Implemented by the shell (Linux: a GTK GL area under the webview).
pub trait VideoSurface: Send + Sync {
    /// A player has started and wants a render context. Called on the thread that starts playback, before the file
    /// loads; create the context (with [`RenderTarget::create_gl`], on the thread that owns the GL context) and return
    /// once it exists. An error makes the player fall back to its own window.
    fn attach(&self, target: RenderTarget) -> Result<(), String>;
    /// The player is about to be destroyed: drop its [`RenderContext`] before returning. `false`: it couldn't, so
    /// the player must be left alive (the context still points into it).
    fn detach(&self) -> bool;
}

type Job = Box<dyn FnOnce() + Send>;

/// Run `f` through `post` (which queues it on another thread) and wait for the result. If that thread doesn't get to
/// it within `patience`, `f` is called off: `None` means it has not run and never will, so whatever it would have
/// used may be freed. Once it has started, it is waited for however long it takes.
pub fn run_or_call_off<T: Send + 'static>(post: impl FnOnce(Job), patience: Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let taken = Arc::new(AtomicBool::new(false));
    let theirs = taken.clone();
    let (tx, rx) = std::sync::mpsc::sync_channel(1);
    post(Box::new(move || {
        if !theirs.swap(true, Ordering::SeqCst) {
            let _ = tx.send(f());
        }
    }));
    match rx.recv_timeout(patience) {
        Ok(v) => Some(v),
        Err(_) if !taken.swap(true, Ordering::SeqCst) => None,
        Err(_) => rx.recv().ok(),
    }
}

/// A shared [`VideoSurface`], kept in the player's configuration.
#[derive(Clone)]
pub struct SurfaceHandle(pub Arc<dyn VideoSurface>);

impl fmt::Debug for SurfaceHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VideoSurface")
    }
}

/// A started player that can be given a render context. Can be sent to the UI thread.
pub struct RenderTarget {
    lib: Arc<Mpv>,
    handle: Handle,
}

impl RenderTarget {
    pub(crate) fn new(lib: Arc<Mpv>, handle: Handle) -> Self {
        Self { lib, handle }
    }

    /// Create an OpenGL render context for this player.
    ///
    /// # Safety
    /// Call with the surface's GL context current on this thread. `get_proc_address` must look functions up in that
    /// context and stay valid (with `ctx`) for as long as the returned context lives; a [`NativeDisplay`] pointer must
    /// be the display that context belongs to.
    pub unsafe fn create_gl(
        self,
        get_proc_address: GetProcAddress,
        ctx: *mut c_void,
        display: NativeDisplay,
    ) -> Result<RenderContext, String> {
        let api = self.lib.render.as_ref().ok_or("this libmpv has no render API")?;
        let mut init = mpv_opengl_init_params { get_proc_address: Some(get_proc_address), get_proc_address_ctx: ctx };
        let mut params = vec![
            mpv_render_param { kind: MPV_RENDER_PARAM_API_TYPE, data: c"opengl".as_ptr().cast_mut().cast() },
            mpv_render_param { kind: MPV_RENDER_PARAM_OPENGL_INIT_PARAMS, data: (&raw mut init).cast() },
        ];
        match display {
            NativeDisplay::X11(d) if !d.is_null() => params.push(mpv_render_param { kind: MPV_RENDER_PARAM_X11_DISPLAY, data: d }),
            NativeDisplay::Wayland(d) if !d.is_null() => params.push(mpv_render_param { kind: MPV_RENDER_PARAM_WL_DISPLAY, data: d }),
            _ => {}
        }
        params.push(mpv_render_param { kind: MPV_RENDER_PARAM_INVALID, data: std::ptr::null_mut() });
        let mut raw: *mut mpv_render_context = std::ptr::null_mut();
        // SAFETY: valid, initialized player; the parameter list ends with INVALID and everything it points to outlives
        // this call (mpv copies what it keeps). The caller guarantees the GL context is current.
        let rc = unsafe { (api.create)(&mut raw, self.handle.0, params.as_mut_ptr()) };
        if rc < 0 || raw.is_null() {
            return Err(format!("mpv_render_context_create: {}", self.lib.error(rc)));
        }
        Ok(RenderContext { lib: self.lib, raw, callback: None })
    }
}

type Callback = Box<dyn Fn() + Send + Sync>;

/// A player's render context. Lives on the UI thread (it isn't `Send`) and must be dropped with the GL context current.
pub struct RenderContext {
    lib: Arc<Mpv>,
    raw: *mut mpv_render_context,
    /// Heap-allocated callback owned via `Box::into_raw` at a fixed address so moving `RenderContext`
    /// never aliases/retags a live `Box`; unregistered and reclaimed in `Drop` or on replacement.
    callback: Option<*mut Callback>,
}

unsafe extern "C" fn on_update(data: *mut c_void) {
    if data.is_null() {
        return;
    }
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        // SAFETY: `data` is the raw `Callback` allocation owned by `RenderContext`, which unregisters it before freeing it.
        let cb = unsafe { &*(data as *const Callback) };
        cb();
    }));
}

impl RenderContext {
    /// libmpv's render API. A context is only created when the library has one, so `None` can't happen in practice;
    /// the callers below do nothing (or report an error) rather than panic if it ever did.
    fn api(&self) -> Option<&crate::ffi::RenderApi> {
        self.lib.render.as_ref()
    }

    /// Call `f` whenever mpv has a new frame (or anything else) to draw. It runs on one of mpv's threads and must not
    /// call into mpv: schedule a redraw on the UI thread instead.
    pub fn set_update_callback(&mut self, f: impl Fn() + Send + Sync + 'static) {
        let Some(set_cb) = self.lib.render.as_ref().map(|a| a.set_update_callback) else { return };
        if let Some(prev) = self.callback.take() {
            // Unregister any previous callback before freeing it so mpv cannot invoke freed memory.
            // SAFETY: valid context; unregistering synchronizes with mpv's callback invocation before returning.
            unsafe {
                set_cb(self.raw, None, std::ptr::null_mut());
                drop(Box::from_raw(prev));
            }
        }
        // Store the raw callback pointer in `self.callback` before registering it with mpv so the
        // `Box` is never moved after handing out its address.
        let ptr: *mut Callback = Box::into_raw(Box::new(Box::new(f) as Callback));
        self.callback = Some(ptr);
        // SAFETY: valid context; `ptr` stays valid at a fixed address until replaced or the context is freed (see Drop).
        unsafe { set_cb(self.raw, Some(on_update), ptr.cast()) };
    }

    /// Draw the current frame into framebuffer `fbo` (0: the default one) of `width`×`height` pixels. `flip_y` for
    /// framebuffers whose origin is the bottom left (the default framebuffer, and GTK's GL area).
    pub fn render(&self, fbo: i32, width: i32, height: i32, flip_y: bool) -> Result<(), String> {
        let api = self.api().ok_or("this libmpv has no render API")?;
        // Acknowledge the update; mpv expects this before rendering.
        // SAFETY: valid context, called on the thread with the GL context current.
        unsafe { (api.update)(self.raw) };
        // A minimized or not yet sized widget has nothing to draw into.
        if width <= 0 || height <= 0 {
            return Ok(());
        }
        let mut target = mpv_opengl_fbo { fbo, w: width, h: height, internal_format: 0 };
        let mut flip: c_int = flip_y.into();
        let mut params = [
            mpv_render_param { kind: MPV_RENDER_PARAM_OPENGL_FBO, data: (&raw mut target).cast() },
            mpv_render_param { kind: MPV_RENDER_PARAM_FLIP_Y, data: (&raw mut flip).cast() },
            mpv_render_param { kind: MPV_RENDER_PARAM_INVALID, data: std::ptr::null_mut() },
        ];
        // SAFETY: as above; the parameters outlive the call.
        let rc = unsafe { (api.render)(self.raw, params.as_mut_ptr()) };
        if rc < 0 { Err(self.lib.error(rc)) } else { Ok(()) }
    }

    /// Tell mpv the frame was shown (after the surface's buffer swap), which helps its frame timing.
    pub fn report_swap(&self) {
        if let Some(api) = self.api() {
            // SAFETY: valid context.
            unsafe { (api.report_swap)(self.raw) };
        }
    }
}

impl Drop for RenderContext {
    fn drop(&mut self) {
        if let Some(api) = self.api() {
            // SAFETY: valid context; after unregistering, mpv no longer calls the callback, so it can be freed below.
            unsafe {
                (api.set_update_callback)(self.raw, None, std::ptr::null_mut());
                (api.free)(self.raw);
            }
        }
        if let Some(ptr) = self.callback.take() {
            // SAFETY: allocated with `Box::into_raw` in `set_update_callback` and unregistered above.
            unsafe { drop(Box::from_raw(ptr)) };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_update_catches_panics_and_ignores_null() {
        // SAFETY: null pointer is checked explicitly.
        unsafe { on_update(std::ptr::null_mut()) };

        let cb: Callback = Box::new(|| {
            panic!("callback panic");
        });
        let ptr: *mut Callback = Box::into_raw(Box::new(cb));
        // SAFETY: valid `Callback` allocation; panic must be caught before crossing `extern "C"`.
        unsafe {
            on_update(ptr.cast());
            drop(Box::from_raw(ptr));
        }
    }

    #[test]
    fn work_the_other_thread_never_started_is_called_off_for_good() {
        let mut queued = None;
        let ran = Arc::new(AtomicBool::new(false));
        let r = ran.clone();
        assert_eq!(run_or_call_off(|job| queued = Some(job), Duration::from_millis(20), move || r.store(true, Ordering::SeqCst)), None);
        // The stalled thread catches up later.
        queued.expect("queued")();
        assert!(!ran.load(Ordering::SeqCst));
    }

    #[test]
    fn work_already_started_is_waited_for() {
        let slow = |job: Job| {
            std::thread::spawn(job);
        };
        let v = run_or_call_off(slow, Duration::from_millis(100), || {
            std::thread::sleep(Duration::from_millis(300));
            7
        });
        assert_eq!(v, Some(7));
    }
}
