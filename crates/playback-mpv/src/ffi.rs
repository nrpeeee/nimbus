//! The slice of the libmpv C API Nimbus uses, resolved at runtime.
//!
//! Loading at runtime means the app builds and starts without libmpv; the
//! player reports a clear error instead. API reference:
//! <https://github.com/mpv-player/mpv/blob/master/libmpv/client.h>

#![allow(non_camel_case_types)]

use libloading::Library;
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_ulong, c_void};
use std::path::PathBuf;

pub type mpv_handle = c_void;

pub const MPV_FORMAT_NONE: c_int = 0;
pub const MPV_FORMAT_FLAG: c_int = 3;
pub const MPV_FORMAT_DOUBLE: c_int = 5;

pub const MPV_EVENT_NONE: c_int = 0;
pub const MPV_EVENT_SHUTDOWN: c_int = 1;
pub const MPV_EVENT_START_FILE: c_int = 6;
pub const MPV_EVENT_END_FILE: c_int = 7;
pub const MPV_EVENT_FILE_LOADED: c_int = 8;
pub const MPV_EVENT_VIDEO_RECONFIG: c_int = 17;
pub const MPV_EVENT_SEEK: c_int = 20;
pub const MPV_EVENT_PLAYBACK_RESTART: c_int = 21;
pub const MPV_EVENT_PROPERTY_CHANGE: c_int = 22;

pub const MPV_END_FILE_REASON_EOF: c_int = 0;
pub const MPV_END_FILE_REASON_STOP: c_int = 2;
pub const MPV_END_FILE_REASON_QUIT: c_int = 3;
pub const MPV_END_FILE_REASON_ERROR: c_int = 4;

#[repr(C)]
pub struct mpv_event {
    pub event_id: c_int,
    pub error: c_int,
    pub reply_userdata: u64,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_property {
    pub name: *const c_char,
    pub format: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_event_end_file {
    pub reason: c_int,
    pub error: c_int,
    pub playlist_entry_id: i64,
    pub playlist_insert_id: i64,
    pub playlist_insert_num_entries: c_int,
}

macro_rules! sym {
    ($lib:expr, $name:literal) => {
        // SAFETY: the signature matches libmpv's client.h for this symbol, and the
        // Library outlives the copied function pointer (it is stored in `Mpv`).
        *unsafe { $lib.get(concat!($name, "\0").as_bytes()) }.map_err(|e| format!("{}: {e}", $name))?
    };
}

pub type mpv_render_context = c_void;

pub const MPV_RENDER_PARAM_INVALID: c_int = 0;
pub const MPV_RENDER_PARAM_API_TYPE: c_int = 1;
pub const MPV_RENDER_PARAM_OPENGL_INIT_PARAMS: c_int = 2;
pub const MPV_RENDER_PARAM_OPENGL_FBO: c_int = 3;
pub const MPV_RENDER_PARAM_FLIP_Y: c_int = 4;
pub const MPV_RENDER_PARAM_X11_DISPLAY: c_int = 8;
pub const MPV_RENDER_PARAM_WL_DISPLAY: c_int = 9;

#[repr(C)]
pub struct mpv_render_param {
    pub kind: c_int,
    pub data: *mut c_void,
}

#[repr(C)]
pub struct mpv_opengl_init_params {
    pub get_proc_address: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void>,
    pub get_proc_address_ctx: *mut c_void,
}

#[repr(C)]
pub struct mpv_opengl_fbo {
    pub fbo: c_int,
    pub w: c_int,
    pub h: c_int,
    pub internal_format: c_int,
}

/// libmpv's render API (render.h), for drawing video into the app's own OpenGL surface. Every libmpv 2.x has it;
/// it is still looked up separately so a build without it only loses in-window video.
pub struct RenderApi {
    pub create: unsafe extern "C" fn(*mut *mut mpv_render_context, *mut mpv_handle, *mut mpv_render_param) -> c_int,
    pub set_update_callback: unsafe extern "C" fn(*mut mpv_render_context, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    pub update: unsafe extern "C" fn(*mut mpv_render_context) -> u64,
    pub render: unsafe extern "C" fn(*mut mpv_render_context, *mut mpv_render_param) -> c_int,
    pub report_swap: unsafe extern "C" fn(*mut mpv_render_context),
    pub free: unsafe extern "C" fn(*mut mpv_render_context),
}

impl RenderApi {
    fn bind(lib: &Library) -> Result<Self, String> {
        Ok(Self {
            create: sym!(lib, "mpv_render_context_create"),
            set_update_callback: sym!(lib, "mpv_render_context_set_update_callback"),
            update: sym!(lib, "mpv_render_context_update"),
            render: sym!(lib, "mpv_render_context_render"),
            report_swap: sym!(lib, "mpv_render_context_report_swap"),
            free: sym!(lib, "mpv_render_context_free"),
        })
    }
}

/// Resolved entry points. The `Library` is kept alive alongside them.
pub struct Mpv {
    _lib: Library,
    pub path: String,
    pub client_api_version: unsafe extern "C" fn() -> c_ulong,
    pub create: unsafe extern "C" fn() -> *mut mpv_handle,
    pub initialize: unsafe extern "C" fn(*mut mpv_handle) -> c_int,
    pub terminate_destroy: unsafe extern "C" fn(*mut mpv_handle),
    pub set_option_string: unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int,
    pub command: unsafe extern "C" fn(*mut mpv_handle, *mut *const c_char) -> c_int,
    pub set_property_string: unsafe extern "C" fn(*mut mpv_handle, *const c_char, *const c_char) -> c_int,
    pub get_property_string: unsafe extern "C" fn(*mut mpv_handle, *const c_char) -> *mut c_char,
    pub observe_property: unsafe extern "C" fn(*mut mpv_handle, u64, *const c_char, c_int) -> c_int,
    pub wait_event: unsafe extern "C" fn(*mut mpv_handle, c_double) -> *mut mpv_event,
    pub wakeup: unsafe extern "C" fn(*mut mpv_handle),
    pub free: unsafe extern "C" fn(*mut c_void),
    pub error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    /// `None` if this libmpv lacks the render API.
    pub render: Option<RenderApi>,
}

/// Library names to try, most specific first.
fn candidates() -> Vec<PathBuf> {
    candidates_for(std::env::var("NIMBUS_LIBMPV").ok().as_deref(), std::env::current_exe().ok().as_deref())
}

fn candidates_for(env_override: Option<&str>, current_exe: Option<&std::path::Path>) -> Vec<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["libmpv-2.dll", "mpv-2.dll", "mpv-1.dll"]
    } else if cfg!(target_os = "macos") {
        &["libmpv.2.dylib", "libmpv.dylib"]
    } else {
        &["libmpv.so.2", "libmpv.so.1", "libmpv.so"]
    };
    let mut out = Vec::new();
    if let Some(p) = env_override.map(str::trim).filter(|p| !p.is_empty()) {
        out.push(PathBuf::from(p));
    }
    // Next to the executable (how Windows builds ship it), then inside a macOS .app bundle's
    // `Contents/Frameworks/` directory, then the usual Homebrew prefixes on macOS, then the system search path.
    if let Some(dir) = current_exe.and_then(|e| e.parent()) {
        for n in names {
            out.push(dir.join(n));
        }
        #[cfg(target_os = "macos")]
        if let Some(contents) = dir.parent() {
            let frameworks = contents.join("Frameworks");
            for n in names {
                out.push(frameworks.join(n));
            }
        }
    }
    #[cfg(target_os = "macos")]
    for dir in ["/opt/homebrew/lib", "/usr/local/lib"] {
        for n in names {
            out.push(PathBuf::from(dir).join(n));
        }
    }
    out.extend(names.iter().map(PathBuf::from));
    out
}

impl Mpv {
    pub fn load() -> Result<Self, String> {
        let mut errors = Vec::new();
        for path in candidates() {
            // Only try explicit paths that exist; bare names go to the system loader.
            if path.components().count() > 1 && !path.exists() {
                continue;
            }
            // SAFETY: loading libmpv runs its initializers, which have no
            // preconditions beyond being a genuine libmpv build.
            match unsafe { Library::new(&path) } {
                Ok(lib) => return Self::bind(lib, path.display().to_string()),
                Err(e) => errors.push(format!("{}: {e}", path.display())),
            }
        }
        // Where it looked stays in the log; the message shown in the app carries no file paths.
        tracing::warn!("libmpv not loaded: {}", errors.join("; "));
        Err("libmpv was not found. On Windows put libmpv-2.dll next to the app; on macOS use the standalone .dmg or install mpv via Homebrew (`brew install mpv`); on Linux install it (Debian/Ubuntu: libmpv2, Fedora/openSUSE: mpv-libs, Arch: mpv), or set NIMBUS_LIBMPV to the library path."
            .into())
    }

    fn bind(lib: Library, path: String) -> Result<Self, String> {
        let mpv = Mpv {
            path,
            client_api_version: sym!(lib, "mpv_client_api_version"),
            create: sym!(lib, "mpv_create"),
            initialize: sym!(lib, "mpv_initialize"),
            terminate_destroy: sym!(lib, "mpv_terminate_destroy"),
            set_option_string: sym!(lib, "mpv_set_option_string"),
            command: sym!(lib, "mpv_command"),
            set_property_string: sym!(lib, "mpv_set_property_string"),
            get_property_string: sym!(lib, "mpv_get_property_string"),
            observe_property: sym!(lib, "mpv_observe_property"),
            wait_event: sym!(lib, "mpv_wait_event"),
            wakeup: sym!(lib, "mpv_wakeup"),
            free: sym!(lib, "mpv_free"),
            error_string: sym!(lib, "mpv_error_string"),
            render: RenderApi::bind(&lib).map_err(|e| tracing::warn!("libmpv render API unavailable: {e}")).ok(),
            _lib: lib,
        };
        // SAFETY: no arguments, returns a plain integer.
        let v = unsafe { (mpv.client_api_version)() };
        if (v >> 16) < 2 {
            return Err(format!("libmpv client API {}.{} is too old (need 2.x)", v >> 16, v & 0xffff));
        }
        Ok(mpv)
    }

    pub fn error(&self, code: c_int) -> String {
        // SAFETY: mpv_error_string returns a static string for any code.
        unsafe { CStr::from_ptr((self.error_string)(code)) }.to_string_lossy().into_owned()
    }

    pub fn version(&self) -> String {
        // SAFETY: as above.
        let v = unsafe { (self.client_api_version)() };
        format!("{}.{}", v >> 16, v & 0xffff)
    }
}

/// A C string for passing to libmpv. Interior NULs are stripped rather than
/// failing, since they can only come from malformed input.
pub fn cstr(s: &str) -> CString {
    CString::new(s.replace('\0', "")).expect("NULs removed")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn env_override_takes_precedence() {
        let c = candidates_for(Some("/custom/libmpv.dylib"), Some(Path::new("/Applications/Nimbus.app/Contents/MacOS/Nimbus")));
        assert_eq!(c.first().map(|p| p.as_path()), Some(Path::new("/custom/libmpv.dylib")));
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_prefers_bundled_frameworks_before_homebrew() {
        let exe = Path::new("/Applications/Nimbus.app/Contents/MacOS/Nimbus");
        let c = candidates_for(None, Some(exe));
        let fw = PathBuf::from("/Applications/Nimbus.app/Contents/Frameworks/libmpv.2.dylib");
        let brew = PathBuf::from("/opt/homebrew/lib/libmpv.2.dylib");
        let fw_pos = c.iter().position(|p| p == &fw).expect("Contents/Frameworks candidate missing");
        let brew_pos = c.iter().position(|p| p == &brew).expect("Homebrew candidate missing");
        assert!(fw_pos < brew_pos, "bundled Frameworks dylib must be checked before Homebrew");
    }
}
