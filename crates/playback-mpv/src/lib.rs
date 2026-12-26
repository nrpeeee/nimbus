//! Desktop playback through libmpv.
//!
//! Each `prepare` creates a fresh mpv instance and each `stop` destroys it, so
//! a session never inherits state from the previous one. mpv draws in its own
//! native window with its on-screen controller; the Nimbus window mirrors the
//! state and drives it through the [`Player`] contract. The app shell can instead
//! have video drawn inside its own window: on Windows through a native child
//! window (`embed_window`), on Linux through the render API into the shell's GL
//! surface (`surface`, see [`render`]).
//!
//! Hardening applied to every instance:
//! * user config, scripts and youtube-dl/yt-dlp hooks are disabled;
//! * FFmpeg may only open network protocols (no `file:`), so a playlist from a
//!   provider can't read local files;
//! * no automatic loading of local subtitle/audio files next to the "file".

pub mod display;
mod embed;
mod events;
mod ffi;
mod options;
pub mod render;
mod tracks;

use ffi::*;
use nimbus_playback::{
    AudioDevice, AudioTuning, Chapter, ChapterKind, EventSink, MediaSource, MpvTarget, PlaybackState, PlaybackStats, Player, PlayerError,
    PlayerEvent, PlayerSnapshot, SubtitleFile, SubtitleStyle, Track, TrackKind, VideoTuning, mpv_options, normalize_chapters,
};
use parking_lot::Mutex;
use std::ffi::{CStr, c_int};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use events::event_loop;
pub use options::{audio_properties, base_options, colorspace_hint, subtitle_style_properties, video_properties};
pub use tracks::{parse_audio_devices, parse_chapters, parse_tracks, prefer_audio_track};

#[derive(Debug, Clone)]
pub struct MpvConfig {
    /// No window and no audio output (tests, CI).
    pub headless: bool,
    pub hardware_decoding: bool,
    /// Native window handle (HWND on Windows) to draw video into, instead of
    /// mpv's own window. The app's UI is layered above it.
    pub embed_window: Option<i64>,
    /// The shell's own GL surface to draw video into with the render API (Linux). Takes precedence over
    /// `embed_window`.
    pub surface: Option<render::SurfaceHandle>,
}

impl Default for MpvConfig {
    fn default() -> Self {
        Self { headless: false, hardware_decoding: true, embed_window: None, surface: None }
    }
}

#[derive(Clone, Copy)]
struct Handle(*mut mpv_handle);
// SAFETY: libmpv's client API is thread-safe for every function Nimbus calls
// from multiple threads; only `mpv_wait_event` is restricted to one thread, and
// only the session's event thread calls it.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

/// What the rest of the player asks of a session's event thread.
#[derive(Default)]
struct Requests {
    stop: AtomicBool,
    /// Subtitles to add once the video is open.
    subtitles: Mutex<Vec<SubtitleFile>>,
    /// Active fullscreen refresh-rate guard (dropped automatically on stop, EOF, exit, or panic).
    refresh_guard: Mutex<Option<display::RefreshRateGuard>>,
    /// Last reported `container-fps` for the active video, used when toggling fullscreen mid-playback.
    content_fps: Mutex<Option<f64>>,
    /// Whether this session's initial `MediaSource::tuning.match_frame_rate` requested refresh-rate matching.
    source_match_frame_rate: AtomicBool,
}

struct Session {
    handle: Handle,
    /// Holds this player's render context until the player is destroyed.
    surface: Option<render::SurfaceHandle>,
    /// Which source it plays (`MediaSource::session`).
    source: u64,
    requests: Arc<Requests>,
    thread: Option<JoinHandle<()>>,
}

pub struct MpvPlayer {
    config: Mutex<MpvConfig>,
    lib: OnceLock<Result<Arc<Mpv>, String>>,
    sink: EventSink,
    snap: Arc<Mutex<PlayerSnapshot>>,
    session: Mutex<Option<Session>>,
    /// Serializes OS display refresh-rate switches/restores independently of `session` so
    /// `ChangeDisplaySettingsExW` is never invoked while holding `self.session.lock()`.
    display_lock: Arc<Mutex<()>>,
    /// `MediaSource::session` of the source last prepared.
    source_session: AtomicU64,
    /// Whether the shell window is currently fullscreen (refresh-rate matching only switches in fullscreen).
    fullscreen: Arc<AtomicBool>,
    /// Mirrors `Settings::match_frame_rate` (device-local).
    match_frame_rate: Arc<AtomicBool>,
}

impl MpvPlayer {
    pub fn new(config: MpvConfig, sink: EventSink) -> Self {
        Self {
            config: Mutex::new(config),
            lib: OnceLock::new(),
            sink,
            snap: Arc::new(Mutex::new(PlayerSnapshot::default())),
            session: Mutex::new(None),
            display_lock: Arc::new(Mutex::new(())),
            source_session: AtomicU64::new(0),
            fullscreen: Arc::new(AtomicBool::new(false)),
            match_frame_rate: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn set_hardware_decoding(&self, on: bool) {
        {
            let mut c = self.config.lock();
            c.hardware_decoding = on;
        }
    }

    /// Tell the player whether playback is allowed to switch the display refresh rate in fullscreen.
    /// Offloads any OS display mode change off the caller thread and never holds `self.session.lock()`.
    pub fn set_match_frame_rate(&self, on: bool) {
        let was = self.match_frame_rate.swap(on, Ordering::SeqCst);
        let requests = self.session.lock().as_ref().map(|s| s.requests.clone());
        if let Some(requests) = requests {
            if !on {
                requests.source_match_frame_rate.store(false, Ordering::SeqCst);
            }
            if was != on {
                self.spawn_refresh_reconcile(requests);
            }
        }
    }

    /// Tell the player whether the host window is currently fullscreen.
    /// Offloads any OS display mode change off the caller thread and never holds `self.session.lock()`.
    pub fn set_fullscreen(&self, fullscreen: bool) {
        let was = self.fullscreen.swap(fullscreen, Ordering::SeqCst);
        if was != fullscreen
            && let Some(requests) = self.session.lock().as_ref().map(|s| s.requests.clone())
        {
            self.spawn_refresh_reconcile(requests);
        }
    }

    fn spawn_refresh_reconcile(&self, requests: Arc<Requests>) {
        if !display::refresh_rate_matching_supported() {
            return;
        }
        let embed = self.config.lock().embed_window;
        let display_lock = self.display_lock.clone();
        let fullscreen = self.fullscreen.clone();
        let match_frame_rate = self.match_frame_rate.clone();
        if let Err(e) = std::thread::Builder::new().name("mpv-refresh-rate".into()).spawn(move || {
            reconcile_refresh_rate(&display_lock, &requests, &fullscreen, &match_frame_rate, embed);
        }) {
            tracing::warn!("couldn't spawn refresh-rate reconcile thread: {e}");
        }
    }

    /// Draw video inside this native window from the next `prepare` on.
    pub fn set_embed_window(&self, handle: Option<i64>) {
        {
            let mut c = self.config.lock();
            c.embed_window = handle;
        }
    }

    /// Draw video into the shell's GL surface from the next `prepare` on (`None`: mpv's own window again).
    pub fn set_video_surface(&self, surface: Option<std::sync::Arc<dyn render::VideoSurface>>) {
        self.config.lock().surface = surface.map(render::SurfaceHandle);
    }

    /// Whether video is drawn inside the app window rather than a separate one.
    pub fn is_embedded(&self) -> bool {
        {
            let c = self.config.lock();
            (c.embed_window.is_some() || c.surface.is_some()) && !c.headless
        }
    }

    fn lib(&self) -> Result<Arc<Mpv>, PlayerError> {
        self.lib.get_or_init(|| Mpv::load().map(Arc::new)).clone().map_err(PlayerError::Unavailable)
    }

    /// `Ok(version)` if libmpv can be loaded, for the settings screen.
    pub fn probe(&self) -> Result<String, String> {
        self.lib()
            .map(|m| {
                // The file's location is for the log, not the screen.
                tracing::debug!(path = %m.path, "libmpv in use");
                format!("libmpv client API {}", m.version())
            })
            .map_err(|e| e.to_string())
    }

    fn with_handle<T>(&self, f: impl FnOnce(&Mpv, Handle) -> Result<T, PlayerError>) -> Result<T, PlayerError> {
        let lib = self.lib()?;
        let guard = self.session.lock();
        let s = guard.as_ref().ok_or(PlayerError::NotPlaying)?;
        f(&lib, s.handle)
    }

    fn command(&self, args: &[&str]) -> Result<(), PlayerError> {
        self.with_handle(|m, h| run_command(m, h, args))
    }

    fn set_prop(&self, name: &str, value: &str) -> Result<(), PlayerError> {
        self.with_handle(|m, h| {
            let (n, v) = (cstr(name), cstr(value));
            // SAFETY: valid handle (session alive under the lock) and NUL-terminated strings.
            let rc = unsafe { (m.set_property_string)(h.0, n.as_ptr(), v.as_ptr()) };
            if rc < 0 { Err(PlayerError::Command(format!("{name}: {}", m.error(rc)))) } else { Ok(()) }
        })
    }

    fn stop_session(&self) {
        let session = self.session.lock().take();
        if let Some(s) = session {
            self.end_session(s);
        }
    }

    /// Stop a session's event thread and destroy its player.
    fn end_session(&self, mut s: Session) {
        s.requests.stop.store(true, Ordering::SeqCst);
        if let Ok(lib) = self.lib() {
            // First, so that whatever mpv is busy with on the event thread's behalf (or opening) is broken off.
            let _ = run_command(&lib, s.handle, &["stop"]);
            // SAFETY: handle is still alive; wakeup is thread-safe.
            unsafe { (lib.wakeup)(s.handle.0) };
            if let Some(t) = s.thread.take() {
                let _ = t.join();
            }
            restore_refresh_guard(&self.display_lock, &s.requests);
            // The render context goes first: mpv can't be destroyed while one is attached.
            let surface = s.surface.take();
            destroy_after_detach(surface.as_ref(), || {
                // SAFETY: the event thread has exited, nothing else uses the handle.
                unsafe { (lib.terminate_destroy)(s.handle.0) };
            });
        }
    }

    fn set_state(&self, state: PlaybackState) {
        {
            let mut s = self.snap.lock();
            s.state = state;
        }
        (self.sink)(self.source_session.load(Ordering::SeqCst), PlayerEvent::StateChanged { state });
    }
}

fn run_command(m: &Mpv, h: Handle, args: &[&str]) -> Result<(), PlayerError> {
    let owned: Vec<_> = args.iter().map(|a| cstr(a)).collect();
    let mut ptrs: Vec<*const std::ffi::c_char> = owned.iter().map(|c| c.as_ptr()).collect();
    ptrs.push(std::ptr::null());
    // SAFETY: NULL-terminated array of valid C strings that outlive the call.
    let rc = unsafe { (m.command)(h.0, ptrs.as_mut_ptr()) };
    if rc < 0 { Err(PlayerError::Command(format!("{}: {}", args.first().unwrap_or(&""), m.error(rc)))) } else { Ok(()) }
}

fn apply_video_tuning(lib: &Mpv, h: Handle, video: &VideoTuning) {
    // Leave the player's own choices alone unless something was changed.
    if *video == VideoTuning::default() {
        return;
    }
    for (name, value) in video_properties(video) {
        set_string(lib, h, name, &value);
    }
}

fn apply_audio_tuning(lib: &Mpv, h: Handle, audio: &AudioTuning) {
    for (name, value) in audio_properties(audio) {
        set_string(lib, h, name, &value);
    }
}

fn apply_subtitle_style(lib: &Mpv, h: Handle, style: SubtitleStyle) {
    for (name, value) in subtitle_style_properties(style) {
        set_string(lib, h, name, &value);
    }
}

fn positive(v: Option<String>) -> Option<f64> {
    v.and_then(|s| s.trim().parse::<f64>().ok()).filter(|n| n.is_finite() && *n > 0.0)
}

fn count(v: Option<String>) -> Option<u64> {
    v.and_then(|s| s.trim().parse::<u64>().ok())
}

fn nonempty(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

fn read_stats(lib: &Mpv, h: Handle) -> PlaybackStats {
    let get = |n: &str| get_string(lib, h, n);
    let hwdec = nonempty(get("hwdec-current"));
    PlaybackStats {
        engine: None,
        video_output: nonempty(get("current-vo")),
        hwdec,
        video_codec: nonempty(get("video-format")),
        width: positive(get("video-params/w")).map(|n| n as u32),
        height: positive(get("video-params/h")).map(|n| n as u32),
        fps: positive(get("container-fps")),
        display_fps: positive(get("estimated-vf-fps")),
        video_bitrate: positive(get("video-bitrate")).map(|n| n as u64),
        audio_codec: nonempty(get("audio-codec-name")),
        audio_bitrate: positive(get("audio-bitrate")).map(|n| n as u64),
        audio_channels: nonempty(get("audio-params/hr-channels")),
        audio_out_channels: nonempty(get("audio-out-params/hr-channels")),
        gamma: nonempty(get("video-params/gamma")),
        container: nonempty(get("file-format")),
        dropped_frames: count(get("frame-drop-count")),
        decoder_dropped_frames: count(get("decoder-frame-drop-count")),
    }
}

const OBS_TIME: u64 = 1;
const OBS_DURATION: u64 = 2;
const OBS_PAUSE: u64 = 3;
const OBS_CACHE_PAUSE: u64 = 4;
const OBS_TRACKS: u64 = 5;
const OBS_VOLUME: u64 = 6;
const OBS_MUTE: u64 = 7;
const OBS_SUB_DELAY: u64 = 8;
const OBS_AUDIO_DELAY: u64 = 9;
const OBS_CHAPTERS: u64 = 10;

/// Detach any attached GL video surface before destroying the underlying `mpv_handle`.
/// If detaching fails (the UI/GL thread still holds an active `mpv_render_context`), `destroy` is
/// skipped to prevent a use-after-free when the GL thread renders or tears down.
fn destroy_after_detach(surface: Option<&render::SurfaceHandle>, destroy: impl FnOnce()) {
    if let Some(sf) = surface
        && !sf.0.detach()
    {
        tracing::warn!("the video surface couldn't be released; leaving the stopped player in memory");
        return;
    }
    destroy();
}

/// Reconcile the OS display refresh rate with the latest desired state without holding `MpvPlayer::session`.
/// Serialized by `display_lock` so rapid fullscreen toggles, EOF, or `stop()` cannot apply out of order.
pub(crate) fn reconcile_refresh_rate(
    display_lock: &Mutex<()>,
    requests: &Requests,
    fullscreen: &AtomicBool,
    match_frame_rate: &AtomicBool,
    embed: Option<i64>,
) {
    let _op = display_lock.lock();
    let fps = *requests.content_fps.lock();
    let want_match = !requests.stop.load(Ordering::SeqCst)
        && fullscreen.load(Ordering::SeqCst)
        && (match_frame_rate.load(Ordering::SeqCst) || requests.source_match_frame_rate.load(Ordering::SeqCst));
    if let (true, Some(fps)) = (want_match, fps) {
        let already_active = requests.refresh_guard.lock().is_some();
        if !already_active {
            let guard = display::RefreshRateGuard::enter(embed, fps);
            let still_want = !requests.stop.load(Ordering::SeqCst)
                && fullscreen.load(Ordering::SeqCst)
                && (match_frame_rate.load(Ordering::SeqCst) || requests.source_match_frame_rate.load(Ordering::SeqCst))
                && requests.content_fps.lock().is_some();
            if still_want {
                *requests.refresh_guard.lock() = guard;
            } else if let Some(mut g) = guard {
                g.restore();
            }
        }
    } else {
        let guard = requests.refresh_guard.lock().take();
        if let Some(mut g) = guard {
            g.restore();
        }
    }
}

/// Restore any active refresh-rate guard under `display_lock`, never holding `refresh_guard.lock()`
/// across OS display mode calls.
pub(crate) fn restore_refresh_guard(display_lock: &Mutex<()>, requests: &Requests) {
    let _op = display_lock.lock();
    let guard = requests.refresh_guard.lock().take();
    if let Some(mut g) = guard {
        g.restore();
    }
}

/// Set the process's `LC_NUMERIC` locale to `"C"` as required by `libmpv` (`mpv_create` returns null
/// otherwise on Unix).
///
/// Must be called once on the main thread during startup before spawning worker threads (on Linux,
/// call alongside `gtk::disable_setlocale()` before GTK initializes). Calling `setlocale` from worker
/// threads while GTK/WebKitGTK/mpv threads run is POSIX UB. Windows has no such requirement.
pub fn init_c_numeric_locale() {
    #[cfg(unix)]
    // SAFETY: called once on the main thread during process startup before spawning worker threads;
    // valid locale category and NUL-terminated `"C"` string.
    unsafe {
        libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
    }
}

impl MpvPlayer {
    /// Create and start a player for `source` with `config`.
    fn start(&self, source: MediaSource, config: MpvConfig) -> Result<(), StartError> {
        let lib = self.lib().map_err(StartError::Player)?;
        // The volume and mute the user had: a new player starts at mpv's own 100, so they are put back below.
        let (keep_volume, keep_muted) = {
            let s = self.snap.lock();
            (s.volume, s.muted)
        };
        // SAFETY: no preconditions.
        let raw = unsafe { (lib.create)() };
        if raw.is_null() {
            return Err(StartError::Player(PlayerError::Unavailable(
                "mpv_create failed (libmpv needs the numeric locale to be \"C\"; see the log for mpv's own message)".into(),
            )));
        }
        let h = Handle(raw);
        let fail = |msg: String| {
            // SAFETY: handle created above and not shared yet.
            unsafe { (lib.terminate_destroy)(h.0) };
            StartError::Player(PlayerError::Command(msg))
        };
        for (k, v) in base_options(&config, &source) {
            let (kc, vc) = (cstr(&k), cstr(&v));
            // SAFETY: valid handle, NUL-terminated strings.
            let rc = unsafe { (lib.set_option_string)(h.0, kc.as_ptr(), vc.as_ptr()) };
            if rc < 0 && !options::may_be_missing(&k, rc) {
                return Err(fail(format!("option {k}: {}", lib.error(rc))));
            }
        }
        // SAFETY: valid, not yet initialized handle.
        let rc = unsafe { (lib.initialize)(h.0) };
        if rc < 0 {
            return Err(fail(format!("mpv_initialize: {}", lib.error(rc))));
        }
        set_string(&lib, h, "volume", &format!("{:.0}", keep_volume.clamp(0.0, 130.0)));
        set_string(&lib, h, "mute", if keep_muted { "yes" } else { "no" });
        apply_subtitle_style(&lib, h, source.tuning.subtitles.clone());
        apply_audio_tuning(&lib, h, &source.tuning.audio);
        apply_video_tuning(&lib, h, &source.tuning.video);
        // By default Nimbus tone-maps HDR to SDR. Newer libmpv builds can otherwise ask Windows to switch the
        // display into HDR on their own, which some TVs answer by entering a Dolby Vision mode and showing a green
        // picture, so the hint stays off unless "HDR output" was turned on in Settings. Not fatal: an older libmpv
        // without the option just ignores it.
        set_string(&lib, h, "target-colorspace-hint", colorspace_hint(&source.tuning.video));
        if config.embed_window.is_some() || config.surface.is_some() {
            // Black around the picture under the app's controls. Named `background` before mpv 0.38; neither is fatal.
            set_string(&lib, h, "background-color", "#000000");
        }
        for (id, name, fmt) in [
            (OBS_TIME, "time-pos", MPV_FORMAT_DOUBLE),
            (OBS_DURATION, "duration", MPV_FORMAT_DOUBLE),
            (OBS_PAUSE, "pause", MPV_FORMAT_FLAG),
            (OBS_CACHE_PAUSE, "paused-for-cache", MPV_FORMAT_FLAG),
            (OBS_TRACKS, "track-list", MPV_FORMAT_NONE),
            (OBS_VOLUME, "volume", MPV_FORMAT_DOUBLE),
            (OBS_MUTE, "mute", MPV_FORMAT_FLAG),
            (OBS_SUB_DELAY, "sub-delay", MPV_FORMAT_DOUBLE),
            (OBS_AUDIO_DELAY, "audio-delay", MPV_FORMAT_DOUBLE),
            (OBS_CHAPTERS, "chapter-list", MPV_FORMAT_NONE),
        ] {
            let n = cstr(name);
            // SAFETY: valid handle and property name.
            unsafe { (lib.observe_property)(h.0, id, n.as_ptr(), fmt) };
        }

        {
            let mut s = self.snap.lock();
            *s = PlayerSnapshot {
                state: PlaybackState::Buffering,
                volume: keep_volume,
                muted: keep_muted,
                title: Some(source.title.clone()),
                ..Default::default()
            };
        }
        // In-window video (Linux): the render context must exist before the file loads.
        let surface = if config.headless { None } else { config.surface.clone() };
        if let Some(sf) = &surface
            && let Err(e) = sf.0.attach(render::RenderTarget::new(lib.clone(), h))
        {
            // SAFETY: nothing else uses the handle yet (the surface didn't keep a context).
            unsafe { (lib.terminate_destroy)(h.0) };
            return Err(StartError::Surface(e));
        }
        let fail_attached = |msg: String| {
            destroy_after_detach(surface.as_ref(), || {
                // SAFETY: handle created above and either had no surface or detached cleanly.
                unsafe { (lib.terminate_destroy)(h.0) };
            });
            StartError::Player(PlayerError::Command(msg))
        };

        (self.sink)(source.session, PlayerEvent::StateChanged { state: PlaybackState::Buffering });

        if let Err(e) = run_command(&lib, h, &["loadfile", &source.url, "replace"]) {
            return Err(fail_attached(e.to_string()));
        }

        let requests =
            Arc::new(Requests { source_match_frame_rate: AtomicBool::new(source.tuning.match_frame_rate), ..Default::default() });
        let source_session = source.session;
        let embed = if config.headless || surface.is_some() { None } else { config.embed_window };
        let thread = {
            let (lib, snap, sink, requests) = (lib.clone(), self.snap.clone(), self.sink.clone(), requests.clone());
            let display_ctx = events::DisplayContext {
                embed,
                fullscreen: self.fullscreen.clone(),
                match_frame_rate: self.match_frame_rate.clone(),
                display_lock: self.display_lock.clone(),
            };
            std::thread::Builder::new()
                .name("mpv-events".into())
                .spawn(move || event_loop(lib, h, snap, sink, requests, source, display_ctx))
                .map_err(|e| fail_attached(e.to_string()))?
        };
        let session = Session { handle: h, surface, source: source_session, requests, thread: Some(thread) };
        let replaced = self.session.lock().replace(session);
        // Another `prepare` finished while this one ran (the app core runs one at a time, so this shouldn't happen):
        // shut that player down rather than leave it playing with nothing that can stop it.
        if let Some(old) = replaced {
            tracing::warn!("a second player started while one was starting; stopping the older one");
            self.end_session(old);
        }
        Ok(())
    }
}

enum StartError {
    Player(PlayerError),
    /// The shell's video surface refused the player; worth retrying without it.
    Surface(String),
}

impl StartError {
    fn into_player(self) -> PlayerError {
        match self {
            Self::Player(e) => e,
            Self::Surface(e) => PlayerError::Unavailable(e),
        }
    }
}

impl Player for MpvPlayer {
    fn prepare(&self, source: MediaSource) -> Result<(), PlayerError> {
        self.stop_session();
        self.source_session.store(source.session, Ordering::SeqCst);
        let config = self.config.lock().clone();
        match self.start(source.clone(), config.clone()) {
            Err(StartError::Surface(e)) => {
                // The shell's surface couldn't take the video (no OpenGL, say): show it in mpv's own window instead,
                // now and from now on, so the app stops expecting video under its controls.
                tracing::warn!("in-window video unavailable, using a separate player window: {e}");
                self.config.lock().surface = None;
                self.start(source, MpvConfig { surface: None, ..config }).map_err(StartError::into_player)
            }
            other => other.map_err(StartError::into_player),
        }
    }

    fn play(&self) -> Result<(), PlayerError> {
        self.set_prop("pause", "no")
    }
    fn pause(&self) -> Result<(), PlayerError> {
        self.set_prop("pause", "yes")
    }
    fn seek(&self, position_ms: i64) -> Result<(), PlayerError> {
        self.command(&["seek", &format!("{:.3}", position_ms.max(0) as f64 / 1000.0), "absolute"])
    }
    fn select_audio_track(&self, id: i64) -> Result<(), PlayerError> {
        self.set_prop("aid", &id.to_string())
    }
    fn select_subtitle_track(&self, id: Option<i64>) -> Result<(), PlayerError> {
        self.set_prop("sid", &id.map(|i| i.to_string()).unwrap_or_else(|| "no".into()))
    }
    fn set_subtitle_delay(&self, delay_ms: i64) -> Result<(), PlayerError> {
        self.set_prop("sub-delay", &format!("{:.3}", delay_ms as f64 / 1000.0))
    }
    fn set_audio_delay(&self, delay_ms: i64) -> Result<(), PlayerError> {
        self.set_prop("audio-delay", &format!("{:.3}", delay_ms as f64 / 1000.0))
    }
    fn set_video_tuning(&self, video: VideoTuning) -> Result<(), PlayerError> {
        self.with_handle(|m, h| {
            // Going back to the defaults must undo what was set, not just stop setting it.
            for (name, value) in video_properties(&video) {
                set_string(m, h, name, &value);
            }
            Ok(())
        })
    }
    fn set_audio_tuning(&self, audio: AudioTuning) -> Result<(), PlayerError> {
        self.with_handle(|m, h| {
            apply_audio_tuning(m, h, &audio);
            Ok(())
        })
    }
    fn audio_devices(&self) -> Vec<AudioDevice> {
        let Ok(lib) = self.lib() else { return Vec::new() };
        // A throwaway player with nothing loaded: just enough to ask the audio system what is plugged in.
        // SAFETY: no preconditions.
        let raw = unsafe { (lib.create)() };
        if raw.is_null() {
            return Vec::new();
        }
        let h = Handle(raw);
        for &(k, v) in options::HARDENED.iter().chain(&[("idle", "yes"), ("vo", "null"), ("force-window", "no")]) {
            let (kc, vc) = (cstr(k), cstr(v));
            // SAFETY: valid handle, NUL-terminated strings.
            unsafe { (lib.set_option_string)(h.0, kc.as_ptr(), vc.as_ptr()) };
        }
        // SAFETY: valid, not yet initialized handle.
        let devices = if unsafe { (lib.initialize)(h.0) } >= 0 {
            get_string(&lib, h, "audio-device-list").map(|j| parse_audio_devices(&j)).unwrap_or_default()
        } else {
            Vec::new()
        };
        // SAFETY: nothing else uses this handle.
        unsafe { (lib.terminate_destroy)(h.0) };
        devices
    }
    fn add_subtitle_file(&self, path: &std::path::Path) -> Result<(), PlayerError> {
        let title = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Subtitles".into());
        let path = path.to_string_lossy().into_owned();
        self.command(&["sub-add", &path, "select", &title])
    }
    fn adds_subtitles_while_playing(&self) -> bool {
        true
    }
    fn add_subtitle(&self, subtitle: SubtitleFile) -> Result<(), PlayerError> {
        if let Some(s) = self.session.lock().as_ref().filter(|s| s.source == subtitle.session) {
            s.requests.subtitles.lock().push(subtitle);
            if let Ok(lib) = self.lib() {
                // SAFETY: the session, and so its handle, is alive under the lock; wakeup is thread-safe.
                unsafe { (lib.wakeup)(s.handle.0) };
            }
        }
        Ok(())
    }
    fn set_subtitle_style(&self, style: SubtitleStyle) -> Result<(), PlayerError> {
        self.with_handle(|m, h| {
            apply_subtitle_style(m, h, style);
            Ok(())
        })
    }
    fn stats(&self) -> Option<PlaybackStats> {
        let mut st = self.with_handle(|m, h| Ok(read_stats(m, h))).ok()?;
        st.engine = self.probe().ok();
        Some(st)
    }
    fn engine_info(&self) -> String {
        match self.probe() {
            Ok(v) => v,
            Err(e) => format!("unavailable: {e}"),
        }
    }
    fn set_volume(&self, volume: f64) -> Result<(), PlayerError> {
        if !volume.is_finite() {
            return Err(PlayerError::Command("volume must be a finite number".into()));
        }
        self.set_prop("volume", &format!("{:.0}", volume.clamp(0.0, 130.0)))
    }
    fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.set_prop("mute", if muted { "yes" } else { "no" })
    }
    fn stop(&self) -> Result<(), PlayerError> {
        self.stop_session();
        {
            // Volume and mute belong to the player, not the title that just ended.
            let mut s = self.snap.lock();
            *s = PlayerSnapshot { volume: s.volume, muted: s.muted, ..Default::default() };
        }
        self.set_state(PlaybackState::Idle);
        Ok(())
    }
    fn snapshot(&self) -> PlayerSnapshot {
        self.snap.lock().clone()
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.stop_session();
    }
}

fn get_string(lib: &Mpv, h: Handle, name: &str) -> Option<String> {
    let n = cstr(name);
    // SAFETY: valid handle; result is owned by us and released with mpv_free.
    let p = unsafe { (lib.get_property_string)(h.0, n.as_ptr()) };
    if p.is_null() {
        return None;
    }
    // SAFETY: mpv returns a NUL-terminated UTF-8 string.
    let s = unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned();
    // SAFETY: allocated by mpv.
    unsafe { (lib.free)(p.cast()) };
    Some(s)
}

fn set_string(lib: &Mpv, h: Handle, name: &str, value: &str) {
    let (n, v) = (cstr(name), cstr(value));
    // SAFETY: valid handle and NUL-terminated strings; mpv copies them.
    let _ = unsafe { (lib.set_property_string)(h.0, n.as_ptr(), v.as_ptr()) };
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StubSurface(bool);

    impl render::VideoSurface for StubSurface {
        fn attach(&self, _target: render::RenderTarget) -> Result<(), String> {
            Ok(())
        }
        fn detach(&self) -> bool {
            self.0
        }
    }

    #[test]
    fn destroy_after_detach_skips_destroy_when_surface_refuses_to_detach() {
        let mut destroyed = false;
        let stuck = render::SurfaceHandle(Arc::new(StubSurface(false)));
        destroy_after_detach(Some(&stuck), || destroyed = true);
        assert!(!destroyed, "mpv_handle must not be destroyed if GL surface failed to detach");

        let released = render::SurfaceHandle(Arc::new(StubSurface(true)));
        destroy_after_detach(Some(&released), || destroyed = true);
        assert!(destroyed, "mpv_handle should be destroyed once GL surface detaches");

        let mut no_surface_destroyed = false;
        destroy_after_detach(None, || no_surface_destroyed = true);
        assert!(no_surface_destroyed);
    }
}
