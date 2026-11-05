//! Desktop playback through libmpv.
//!
//! Each `prepare` creates a fresh mpv instance and each `stop` destroys it, so
//! a session never inherits state from the previous one. mpv draws in its own
//! native window with its on-screen controller; the Nimbus window mirrors the
//! state and drives it through the [`Player`] contract. (Embedding the video
//! surface inside the Tauri window is the next step; see docs/PLAYBACK.md.)
//!
//! Hardening applied to every instance:
//! * user config, scripts and youtube-dl/yt-dlp hooks are disabled;
//! * FFmpeg may only open network protocols (no `file:`), so a playlist from a
//!   provider can't read local files;
//! * no automatic loading of local subtitle/audio files next to the "file".

pub mod display;
mod embed;
mod ffi;

use ffi::*;
use nimbus_playback::{
    AudioDevice, AudioProcessing, AudioTuning, EventSink, MediaSource, PlaybackState, PlaybackStats, Player, PlayerError, PlayerEvent,
    PlayerSnapshot, SubtitleStyle, Track, TrackKind, VideoTuning,
};
use std::ffi::{CStr, c_int};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const NETWORK_PROTOCOLS: &str = "protocol_whitelist=[http,https,tcp,tls,crypto,hls,data,httpproxy]";

#[derive(Debug, Clone)]
pub struct MpvConfig {
    /// No window and no audio output (tests, CI).
    pub headless: bool,
    pub hardware_decoding: bool,
    /// Native window handle (HWND on Windows) to draw video into, instead of
    /// mpv's own window. The app's UI is layered above it.
    pub embed_window: Option<i64>,
}

impl Default for MpvConfig {
    fn default() -> Self {
        Self { headless: false, hardware_decoding: true, embed_window: None }
    }
}

#[derive(Clone, Copy)]
struct Handle(*mut mpv_handle);
// SAFETY: libmpv's client API is thread-safe for every function Nimbus calls
// from multiple threads; only `mpv_wait_event` is restricted to one thread, and
// only the session's event thread calls it.
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

struct Session {
    handle: Handle,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

pub struct MpvPlayer {
    config: Mutex<MpvConfig>,
    lib: OnceLock<Result<Arc<Mpv>, String>>,
    sink: EventSink,
    snap: Arc<Mutex<PlayerSnapshot>>,
    session: Mutex<Option<Session>>,
}

impl MpvPlayer {
    pub fn new(config: MpvConfig, sink: EventSink) -> Self {
        Self {
            config: Mutex::new(config),
            lib: OnceLock::new(),
            sink,
            snap: Arc::new(Mutex::new(PlayerSnapshot::default())),
            session: Mutex::new(None),
        }
    }

    pub fn set_hardware_decoding(&self, on: bool) {
        if let Ok(mut c) = self.config.lock() {
            c.hardware_decoding = on;
        }
    }

    /// Draw video inside this native window from the next `prepare` on.
    pub fn set_embed_window(&self, handle: Option<i64>) {
        if let Ok(mut c) = self.config.lock() {
            c.embed_window = handle;
        }
    }

    /// Whether video is drawn inside the app window rather than a separate one.
    pub fn is_embedded(&self) -> bool {
        self.config.lock().map(|c| c.embed_window.is_some() && !c.headless).unwrap_or(false)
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
        let guard = self.session.lock().map_err(|_| PlayerError::Command("player lock poisoned".into()))?;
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
        let session = self.session.lock().ok().and_then(|mut s| s.take());
        if let Some(mut s) = session {
            s.stop.store(true, Ordering::SeqCst);
            if let Ok(lib) = self.lib() {
                // SAFETY: handle is still alive; wakeup is thread-safe.
                unsafe { (lib.wakeup)(s.handle.0) };
                if let Some(t) = s.thread.take() {
                    let _ = t.join();
                }
                // SAFETY: the event thread has exited, nothing else uses the handle.
                unsafe { (lib.terminate_destroy)(s.handle.0) };
            }
        }
    }

    fn set_state(&self, state: PlaybackState) {
        if let Ok(mut s) = self.snap.lock() {
            s.state = state;
        }
        (self.sink)(PlayerEvent::StateChanged { state });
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

/// Options applied before `mpv_initialize`.
pub fn base_options(config: &MpvConfig, source: &MediaSource) -> Vec<(String, String)> {
    let mut o: Vec<(String, String)> = vec![
        ("config", "no"),
        ("load-scripts", "no"),
        ("ytdl", "no"),
        ("terminal", "no"),
        ("input-ipc-server", ""),
        ("sub-auto", "no"),
        ("audio-file-auto", "no"),
        ("cover-art-auto", "no"),
        ("load-unsafe-playlists", "no"),
        ("stream-lavf-o", NETWORK_PROTOCOLS),
        ("demuxer-lavf-o", NETWORK_PROTOCOLS),
        ("idle", "yes"),
        ("keep-open", "no"),
        ("cache", "yes"),
        ("sid", "no"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    // After running dry, wait for a few seconds of video before resuming, so a slow server
    // gives one longer pause instead of a stutter every few seconds. All three are user
    // settings (Settings → Playback → Advanced); the values are forced into safe ranges here.
    let buffer = source.tuning.buffer.clamped();
    o.push(("cache-pause-wait".into(), buffer.resume_after_secs.to_string()));
    o.push(("demuxer-max-bytes".into(), format!("{}MiB", buffer.cache_mib)));
    o.push(("network-timeout".into(), buffer.network_timeout_secs.to_string()));
    if config.headless {
        o.push(("vo".into(), "null".into()));
        o.push(("ao".into(), "null".into()));
        o.push(("force-window".into(), "no".into()));
    } else if let Some(wid) = config.embed_window {
        // Embedded: the app draws every control, so mpv shows only video and
        // takes no input (the webview above it receives mouse and keyboard).
        o.push(("wid".into(), wid.to_string()));
        o.push(("force-window".into(), "yes".into()));
        o.push(("osc".into(), "no".into()));
        o.push(("osd-level".into(), "0".into()));
        o.push(("input-default-bindings".into(), "no".into()));
        o.push(("input-vo-keyboard".into(), "no".into()));
        o.push(("input-cursor".into(), "no".into()));
        o.push(("cursor-autohide".into(), "no".into()));
        o.push(("background-color".into(), "#000000".into()));
    } else {
        o.push(("force-window".into(), "yes".into()));
        o.push(("osc".into(), "yes".into()));
        o.push(("input-default-bindings".into(), "yes".into()));
        o.push(("input-vo-keyboard".into(), "yes".into()));
        o.push(("autofit-larger".into(), "80%x80%".into()));
        o.push(("title".into(), format!("{} — Nimbus", source.title.replace('$', ""))));
    }
    // Expert video choices. They come from fixed lists (see `VideoTuning::clamped`), and are only sent when changed
    // from the defaults, so a normal install behaves exactly as before they existed.
    let video = source.tuning.video.clamped();
    o.push(("hwdec".into(), if config.hardware_decoding { video.decoder.clone() } else { "no".to_owned() }));
    if !config.headless {
        // HDR output and Dolby Vision both need the newer renderer; an explicit choice in Settings still wins.
        let renderer =
            if (video.hdr_output || source.dolby_vision) && video.renderer == "auto" { "gpu-next" } else { video.renderer.as_str() };
        match renderer {
            "gpu-next" => o.push(("vo".into(), "gpu-next,gpu".into())), // falls back to gpu on a libmpv without gpu-next
            "gpu" => o.push(("vo".into(), "gpu".into())),
            _ => {}
        }
        if video.graphics_api != "auto" {
            o.push(("gpu-api".into(), video.graphics_api.clone()));
        }
    }
    if !source.audio_languages.is_empty() {
        o.push(("alang".into(), source.audio_languages.join(",")));
    }
    if !source.subtitle_languages.is_empty() {
        o.push(("slang".into(), source.subtitle_languages.join(",")));
        o.push(("sid".into(), "auto".into()));
    }
    if let Some(ms) = source.start_ms.filter(|ms| *ms > 0) {
        o.push(("start".into(), format!("{:.3}", ms as f64 / 1000.0)));
        // Jumping to the resume point lands on the keyframe just before it, not on the exact frame:
        // an exact jump has to download and decode everything in between, which is seconds on a
        // slow link. (Resume already rewinds 5 s.) Put back to normal once playback has started.
        o.push(("hr-seek".into(), "no".into()));
    }
    let mut extra_headers: Vec<String> = Vec::new();
    for h in &source.headers {
        // A header value must stay on one line.
        let value = h.value.replace(['\r', '\n'], " ");
        match h.name.as_str() {
            "user-agent" => o.push(("user-agent".into(), value)),
            "referer" => o.push(("referrer".into(), value)),
            _ => extra_headers.push(format!("{}: {value}", canonical_header(&h.name))),
        }
    }
    if !extra_headers.is_empty() {
        // One list option, each entry prefixed with its length (`%len%`) so commas inside a value stay
        // literal. (The `-append` form isn't accepted when options are set through the client API.)
        o.push(("http-header-fields".into(), extra_headers.iter().map(|h| format!("%{}%{h}", h.len())).collect::<Vec<_>>().join(",")));
    }
    o
}

/// The mpv properties that make up a subtitle style. Applied one by one and never fatal: an
/// older libmpv without one of them just keeps its default for that.
pub fn subtitle_style_properties(style: SubtitleStyle) -> Vec<(&'static str, String)> {
    let s = style.clamped();
    vec![
        ("sub-scale", format!("{:.2}", f64::from(s.size_percent) / 100.0)),
        ("sub-pos", s.position.to_string()),
        ("sub-outline-size", s.outline.to_string()),
        ("sub-shadow-offset", s.shadow.to_string()),
        ("sub-border-style", if s.background { "background-box" } else { "outline-and-shadow" }.into()),
        ("sub-back-color", if s.background { "#A0000000" } else { "#00000000" }.into()),
        ("sub-font", if s.font.is_empty() { "sans-serif".to_owned() } else { s.font.clone() }),
        ("sub-color", s.color.clone()),
    ]
}

/// The mpv properties for the audio choices. Filter chains use FFmpeg's documented option names; they are set
/// one at a time and never fatally, so a filter this libmpv lacks leaves sound unprocessed rather than breaking playback.
pub fn audio_properties(audio: &AudioTuning) -> Vec<(&'static str, String)> {
    let a = audio.clamped();
    let af = match a.processing {
        AudioProcessing::Off => String::new(),
        AudioProcessing::Normalize => "lavfi=[dynaudnorm=f=250:g=15:m=8]".to_owned(),
        AudioProcessing::Night => {
            "lavfi=[acompressor=threshold=0.05:ratio=6:attack=20:release=300:makeup=2,alimiter=limit=0.95]".to_owned()
        }
    };
    vec![
        ("audio-channels", if a.downmix { "stereo" } else { "auto-safe" }.to_owned()),
        ("af", af),
        ("audio-device", if a.device.is_empty() { "auto".to_owned() } else { a.device }),
    ]
}

/// `target-colorspace-hint`: tell the display about the video's colour space (HDR passthrough) only when asked.
pub fn colorspace_hint(video: &VideoTuning) -> &'static str {
    if video.clamped().hdr_output { "yes" } else { "no" }
}

/// Runtime-changeable video choices. Set one at a time and never fatally, like the subtitle and audio ones.
pub fn video_properties(video: &VideoTuning) -> Vec<(&'static str, String)> {
    let v = video.clamped();
    let mut p = vec![("tone-mapping", v.tone_mapping.clone()), ("deinterlace", if v.deinterlace { "yes" } else { "no" }.to_owned())];
    // "balanced" is mpv's own default and sets nothing, so it can also be chosen to undo the others.
    let scalers: &[(&'static str, &str)] = match v.quality.as_str() {
        "fast" => &[("scale", "bilinear"), ("cscale", "bilinear"), ("dscale", "bilinear"), ("deband", "no")],
        "high" => &[("scale", "ewa_lanczossharp"), ("cscale", "ewa_lanczossharp"), ("dscale", "mitchell"), ("deband", "yes")],
        _ => &[("scale", "bilinear"), ("cscale", "bilinear"), ("dscale", "bilinear"), ("deband", "no")],
    };
    p.extend(scalers.iter().map(|(k, val)| (*k, (*val).to_owned())));
    p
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

fn canonical_header(lower: &str) -> String {
    lower
        .split('-')
        .map(|p| {
            let mut c = p.chars();
            c.next().map(|f| f.to_ascii_uppercase().to_string() + c.as_str()).unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join("-")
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

/// libmpv refuses to create a player (it returns null) unless `LC_NUMERIC` is "C". GTK, which the Linux
/// shell runs on, sets the process locale from the environment at startup, so put it back before each
/// player is created. Windows has no such requirement.
fn force_c_numeric_locale() {
    #[cfg(unix)]
    // SAFETY: setlocale is called with a valid category and a NUL-terminated string; it only changes
    // number formatting for C library calls, which this program does not rely on.
    unsafe {
        libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
    }
}

impl Player for MpvPlayer {
    fn prepare(&self, source: MediaSource) -> Result<(), PlayerError> {
        self.stop_session();
        let lib = self.lib()?;
        let config = self.config.lock().map(|c| c.clone()).unwrap_or_default();

        force_c_numeric_locale();
        // SAFETY: no preconditions.
        let raw = unsafe { (lib.create)() };
        if raw.is_null() {
            return Err(PlayerError::Unavailable(
                "mpv_create failed (libmpv needs the numeric locale to be \"C\"; see the log for mpv's own message)".into(),
            ));
        }
        let h = Handle(raw);
        let fail = |msg: String| {
            // SAFETY: handle created above and not shared yet.
            unsafe { (lib.terminate_destroy)(h.0) };
            PlayerError::Command(msg)
        };
        for (k, v) in base_options(&config, &source) {
            let (kc, vc) = (cstr(&k), cstr(&v));
            // SAFETY: valid handle, NUL-terminated strings.
            let rc = unsafe { (lib.set_option_string)(h.0, kc.as_ptr(), vc.as_ptr()) };
            if rc < 0 {
                return Err(fail(format!("option {k}: {}", lib.error(rc))));
            }
        }
        // SAFETY: valid, not yet initialised handle.
        let rc = unsafe { (lib.initialize)(h.0) };
        if rc < 0 {
            return Err(fail(format!("mpv_initialize: {}", lib.error(rc))));
        }
        apply_subtitle_style(&lib, h, source.tuning.subtitles.clone());
        apply_audio_tuning(&lib, h, &source.tuning.audio);
        apply_video_tuning(&lib, h, &source.tuning.video);
        // By default Nimbus tone-maps HDR to SDR. Newer libmpv builds can otherwise ask Windows to switch the
        // display into HDR on their own, which some TVs answer by entering a Dolby Vision mode and showing a green
        // picture, so the hint stays off unless "HDR output" was turned on in Settings. Not fatal: an older libmpv
        // without the option just ignores it.
        set_string(&lib, h, "target-colorspace-hint", colorspace_hint(&source.tuning.video));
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
        ] {
            let n = cstr(name);
            // SAFETY: valid handle and property name.
            unsafe { (lib.observe_property)(h.0, id, n.as_ptr(), fmt) };
        }

        {
            let mut s = self.snap.lock().map_err(|_| PlayerError::Command("lock".into()))?;
            *s = PlayerSnapshot { state: PlaybackState::Buffering, volume: 100.0, title: Some(source.title.clone()), ..Default::default() };
        }
        (self.sink)(PlayerEvent::StateChanged { state: PlaybackState::Buffering });

        if let Err(e) = run_command(&lib, h, &["loadfile", &source.url, "replace"]) {
            return Err(fail(e.to_string()));
        }

        let stop = Arc::new(AtomicBool::new(false));
        let embed = if config.headless { None } else { config.embed_window };
        let thread = {
            let (lib, snap, sink, stop) = (lib.clone(), self.snap.clone(), self.sink.clone(), stop.clone());
            std::thread::Builder::new()
                .name("mpv-events".into())
                .spawn(move || event_loop(lib, h, snap, sink, stop, source, embed))
                .map_err(|e| fail(e.to_string()))?
        };
        *self.session.lock().map_err(|_| PlayerError::Command("lock".into()))? = Some(Session { handle: h, stop, thread: Some(thread) });
        Ok(())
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
        for (k, v) in [
            ("config", "no"),
            ("load-scripts", "no"),
            ("ytdl", "no"),
            ("terminal", "no"),
            ("idle", "yes"),
            ("vo", "null"),
            ("force-window", "no"),
        ] {
            let (kc, vc) = (cstr(k), cstr(v));
            // SAFETY: valid handle, NUL-terminated strings.
            unsafe { (lib.set_option_string)(h.0, kc.as_ptr(), vc.as_ptr()) };
        }
        // SAFETY: valid, not yet initialised handle.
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
        self.set_prop("volume", &format!("{:.0}", volume.clamp(0.0, 130.0)))
    }
    fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.set_prop("mute", if muted { "yes" } else { "no" })
    }
    fn stop(&self) -> Result<(), PlayerError> {
        self.stop_session();
        if let Ok(mut s) = self.snap.lock() {
            *s = PlayerSnapshot::default();
        }
        self.set_state(PlaybackState::Idle);
        Ok(())
    }
    fn snapshot(&self) -> PlayerSnapshot {
        self.snap.lock().map(|s| s.clone()).unwrap_or_default()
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

/// Download speed (bytes/s) and buffered media (ms) from mpv's demuxer cache.
/// Both read as 0 when mpv doesn't report them (for example for a local file).
fn read_net_stats(lib: &Mpv, h: Handle) -> (i64, i64) {
    let rate = get_string(lib, h, "demuxer-cache-state")
        .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
        .and_then(|v| v.get("raw-input-rate").and_then(|r| r.as_f64()))
        .or_else(|| get_string(lib, h, "cache-speed").and_then(|s| s.trim().parse::<f64>().ok()))
        .unwrap_or(0.0);
    let secs = get_string(lib, h, "demuxer-cache-duration").and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0);
    (rate.max(0.0).round() as i64, (secs.max(0.0) * 1000.0).round() as i64)
}

fn language_word(code: &str) -> Option<&'static str> {
    Some(match code {
        "en" => "english",
        "es" => "spanish",
        "fr" => "french",
        "de" => "german",
        "it" => "italian",
        "pt" => "portuguese",
        "ja" => "japanese",
        "ko" => "korean",
        "zh" => "chinese",
        "ru" => "russian",
        "hi" => "hindi",
        "ar" => "arabic",
        "nl" => "dutch",
        "pl" => "polish",
        "tr" => "turkish",
        "sv" => "swedish",
        _ => return None,
    })
}

/// A track is in a preferred language by its language tag, or, when the tag is missing or odd, by its title ("English 5.1").
fn track_in_languages(t: &Track, prefs: &[String]) -> bool {
    let lang = t.lang.as_deref().unwrap_or("").to_ascii_lowercase();
    if !lang.is_empty() && prefs.iter().any(|p| lang == *p || lang.starts_with(&format!("{p}-"))) {
        return true;
    }
    let title = t.title.as_deref().unwrap_or("").to_ascii_lowercase();
    prefs.iter().filter(|p| p.len() == 2).filter_map(|p| language_word(p)).any(|w| title.contains(w))
}

/// The audio track to switch to, if mpv's choice isn't in a preferred language but another track is.
pub fn prefer_audio_track(tracks: &[Track], prefs: &[String]) -> Option<i64> {
    let audio: Vec<&Track> = tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
    tracing::info!(
        tracks = ?audio.iter().map(|t| format!("#{} {} {:?}{}", t.id, t.lang.as_deref().unwrap_or("?"), t.title.as_deref().unwrap_or(""), if t.selected { " (playing)" } else { "" })).collect::<Vec<_>>(),
        "audio tracks"
    );
    if audio.len() < 2 || prefs.is_empty() || audio.iter().any(|t| t.selected && track_in_languages(t, prefs)) {
        return None;
    }
    let better = audio.iter().find(|t| track_in_languages(t, prefs))?;
    tracing::info!(track = better.id, "switching audio to a preferred language");
    Some(better.id)
}

/// Parse mpv's `audio-device-list` (a JSON array of `{name, description}`).
pub fn parse_audio_devices(json: &str) -> Vec<AudioDevice> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    items
        .iter()
        .filter_map(|d| {
            let name = d.get("name")?.as_str()?.to_owned();
            let description = d.get("description").and_then(|v| v.as_str()).unwrap_or(&name).to_owned();
            // `auto` is the "system default" entry the settings screen already offers.
            (name != "auto" && !name.is_empty()).then_some(AudioDevice { name, description })
        })
        .collect()
}

/// Parse mpv's `track-list` (returned as JSON when read as a string).
pub fn parse_tracks(json: &str) -> Vec<Track> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str::<serde_json::Value>(json) else { return vec![] };
    items
        .iter()
        .filter_map(|t| {
            let kind = match t.get("type")?.as_str()? {
                "video" => TrackKind::Video,
                "audio" => TrackKind::Audio,
                "sub" => TrackKind::Subtitle,
                _ => return None,
            };
            Some(Track {
                id: t.get("id")?.as_i64()?,
                kind,
                title: t.get("title").and_then(|v| v.as_str()).map(str::to_owned),
                lang: t.get("lang").and_then(|v| v.as_str()).map(str::to_owned),
                codec: t.get("codec").and_then(|v| v.as_str()).map(str::to_owned),
                selected: t.get("selected").and_then(|v| v.as_bool()).unwrap_or(false),
                external: t.get("external").and_then(|v| v.as_bool()).unwrap_or(false),
            })
        })
        .collect()
}

fn event_loop(
    lib: Arc<Mpv>,
    h: Handle,
    snap: Arc<Mutex<PlayerSnapshot>>,
    sink: EventSink,
    stop: Arc<AtomicBool>,
    source: MediaSource,
    embed: Option<i64>,
) {
    let started = Instant::now();
    // mpv creates its child window on top of the webview; keep pushing it
    // underneath while it's being created, then whenever video reconfigures.
    let keep_below = || {
        if let Some(parent) = embed {
            embed::keep_video_below(parent);
        }
    };
    let mut loaded = false;
    let mut paused = false;
    let mut buffering = false;
    let mut last_pos_emit = Instant::now() - Duration::from_secs(10);
    // A throttled-away position must still be delivered eventually, otherwise
    // a seek while paused (one update, then silence) would never reach the UI.
    let mut pending_pos: Option<i64> = None;
    // Download speed and read-ahead are polled about once a second while a file is loaded.
    let mut last_net = Instant::now() - Duration::from_secs(10);
    // The resume jump is imprecise (see `base_options`); normal seeking comes back after it.
    let mut resume_jump_pending = source.start_ms.is_some_and(|ms| ms > 0);
    let mut seek_began: Option<Instant> = None;
    let mut stall_began: Option<Instant> = None;
    let mut audio_checked = false;
    let update = |f: &mut dyn FnMut(&mut PlayerSnapshot)| {
        if let Ok(mut s) = snap.lock() {
            f(&mut s);
        }
    };
    let set_state = |st: PlaybackState| {
        let changed = snap.lock().map(|mut s| std::mem::replace(&mut s.state, st) != st).unwrap_or(false);
        if changed {
            sink(PlayerEvent::StateChanged { state: st });
        }
    };

    while !stop.load(Ordering::SeqCst) {
        if let Some(pos) = pending_pos
            && last_pos_emit.elapsed() >= Duration::from_millis(400)
        {
            pending_pos = None;
            last_pos_emit = Instant::now();
            let dur = snap.lock().map(|s| s.duration_ms).unwrap_or(0);
            sink(PlayerEvent::Position { position_ms: pos, duration_ms: dur });
        }
        if started.elapsed() < Duration::from_secs(8) {
            keep_below();
        }
        if loaded && last_net.elapsed() >= Duration::from_secs(1) {
            last_net = Instant::now();
            let (bytes_per_sec, buffered_ms) = read_net_stats(&lib, h);
            update(&mut |s| {
                s.net_bytes_per_sec = bytes_per_sec;
                s.buffered_ms = buffered_ms;
            });
            sink(PlayerEvent::NetStats { bytes_per_sec, buffered_ms });
        }
        // SAFETY: only this thread waits on the handle, which outlives the loop.
        let ev = unsafe { &*(lib.wait_event)(h.0, 0.1) };
        match ev.event_id {
            MPV_EVENT_NONE => {}
            MPV_EVENT_SHUTDOWN => {
                set_state(PlaybackState::Idle);
                sink(PlayerEvent::Closed);
                break;
            }
            MPV_EVENT_START_FILE => {
                keep_below();
                set_state(PlaybackState::Buffering)
            }
            MPV_EVENT_VIDEO_RECONFIG => keep_below(),
            MPV_EVENT_FILE_LOADED => {
                tracing::info!(ms = started.elapsed().as_millis() as u64, "mpv opened the stream");
                keep_below();
                loaded = true;
                // Adding a track doesn't re-run mpv's slang selection, so pick the
                // preferred external subtitle ourselves, unless an embedded track
                // in a preferred language is already showing.
                let nothing_selected = get_string(&lib, h, "sid").is_none_or(|s| s == "no" || s == "auto");
                let preferred = nothing_selected
                    .then(|| {
                        source.subtitle_languages.iter().find_map(|p| source.subtitles.iter().position(|s| s.lang.eq_ignore_ascii_case(p)))
                    })
                    .flatten();
                for (i, s) in source.subtitles.iter().enumerate() {
                    let title = s.title.clone().unwrap_or_else(|| s.lang.clone());
                    let flag = if Some(i) == preferred { "select" } else { "auto" };
                    if let Err(e) = run_command(&lib, h, &["sub-add", &s.url, flag, &title, &s.lang]) {
                        tracing::warn!("subtitle not added: {e}");
                    }
                }
                set_state(if paused { PlaybackState::Paused } else { PlaybackState::Playing });
            }
            MPV_EVENT_SEEK => seek_began = Some(Instant::now()),
            MPV_EVENT_PLAYBACK_RESTART => {
                if loaded {
                    tracing::info!(
                        since_start_ms = started.elapsed().as_millis() as u64,
                        seek_took_ms = seek_began.take().map(|t| t.elapsed().as_millis() as u64),
                        "mpv (re)started playback"
                    );
                    if resume_jump_pending {
                        resume_jump_pending = false;
                        set_string(&lib, h, "hr-seek", "absolute");
                    }
                }
                if loaded && !buffering {
                    set_state(if paused { PlaybackState::Paused } else { PlaybackState::Playing });
                }
            }
            MPV_EVENT_END_FILE => {
                // SAFETY: END_FILE events carry an mpv_event_end_file.
                let data = unsafe { &*(ev.data as *const mpv_event_end_file) };
                match data.reason {
                    MPV_END_FILE_REASON_EOF => set_state(PlaybackState::Ended),
                    MPV_END_FILE_REASON_ERROR => {
                        let message = format!("Playback failed: {}", lib.error(data.error));
                        update(&mut |s| s.error = Some(message.clone()));
                        sink(PlayerEvent::Error { message });
                        set_state(PlaybackState::Failed);
                    }
                    _ => {}
                }
                loaded = false;
            }
            MPV_EVENT_PROPERTY_CHANGE => {
                // SAFETY: PROPERTY_CHANGE events carry an mpv_event_property.
                let p = unsafe { &*(ev.data as *const mpv_event_property) };
                let double = || (p.format == MPV_FORMAT_DOUBLE && !p.data.is_null()).then(|| unsafe { *(p.data as *const f64) });
                let flag = || (p.format == MPV_FORMAT_FLAG && !p.data.is_null()).then(|| unsafe { *(p.data as *const c_int) } != 0);
                match ev.reply_userdata {
                    OBS_TIME => {
                        if let Some(t) = double() {
                            let pos = (t * 1000.0) as i64;
                            let mut dur = 0;
                            update(&mut |s| {
                                s.position_ms = pos;
                                dur = s.duration_ms;
                            });
                            if last_pos_emit.elapsed() >= Duration::from_millis(400) {
                                last_pos_emit = Instant::now();
                                pending_pos = None;
                                sink(PlayerEvent::Position { position_ms: pos, duration_ms: dur });
                            } else {
                                pending_pos = Some(pos);
                            }
                        }
                    }
                    OBS_DURATION => {
                        if let Some(d) = double() {
                            update(&mut |s| s.duration_ms = (d * 1000.0) as i64);
                        }
                    }
                    OBS_PAUSE => {
                        if let Some(f) = flag() {
                            paused = f;
                            if loaded && !buffering {
                                set_state(if f { PlaybackState::Paused } else { PlaybackState::Playing });
                            }
                        }
                    }
                    OBS_CACHE_PAUSE => {
                        if let Some(f) = flag() {
                            // Log each stall: how fast data was arriving when it ran dry, and how long it lasted.
                            if f && loaded {
                                let (bps, buffered_ms) = read_net_stats(&lib, h);
                                stall_began = Some(Instant::now());
                                tracing::info!(
                                    mbit_per_s = (bps as f64 * 8.0 / 100_000.0).round() / 10.0,
                                    buffered_ms,
                                    "mpv ran out of buffer"
                                );
                            } else if !f && let Some(t) = stall_began.take() {
                                tracing::info!(stalled_ms = t.elapsed().as_millis() as u64, "mpv has enough buffer again");
                            }
                            buffering = f;
                            if loaded {
                                set_state(if f {
                                    PlaybackState::Buffering
                                } else if paused {
                                    PlaybackState::Paused
                                } else {
                                    PlaybackState::Playing
                                });
                            }
                        }
                    }
                    OBS_TRACKS => {
                        let tracks = get_string(&lib, h, "track-list").map(|j| parse_tracks(&j)).unwrap_or_default();
                        update(&mut |s| s.tracks = tracks.clone());
                        // Once per file, when its tracks are known: log the audio tracks, and if the one mpv
                        // picked isn't in a preferred language but another is, switch to that one.
                        if loaded && !audio_checked && tracks.iter().any(|t| t.kind == TrackKind::Audio) {
                            audio_checked = true;
                            if let Some(id) = prefer_audio_track(&tracks, &source.audio_languages) {
                                set_string(&lib, h, "aid", &id.to_string());
                            }
                        }
                        sink(PlayerEvent::TracksChanged { tracks });
                    }
                    OBS_VOLUME | OBS_MUTE => {
                        let (mut v, mut m) = (0.0, false);
                        if let Some(d) = double() {
                            update(&mut |s| s.volume = d);
                        }
                        if let Some(f) = flag() {
                            update(&mut |s| s.muted = f);
                        }
                        update(&mut |s| {
                            v = s.volume;
                            m = s.muted;
                        });
                        sink(PlayerEvent::VolumeChanged { volume: v, muted: m });
                    }
                    OBS_SUB_DELAY => {
                        if let Some(d) = double() {
                            let ms = (d * 1000.0).round() as i64;
                            update(&mut |s| s.subtitle_delay_ms = ms);
                            sink(PlayerEvent::SubtitleDelayChanged { delay_ms: ms });
                        }
                    }
                    OBS_AUDIO_DELAY => {
                        if let Some(d) = double() {
                            let ms = (d * 1000.0).round() as i64;
                            update(&mut |s| s.audio_delay_ms = ms);
                            sink(PlayerEvent::AudioDelayChanged { delay_ms: ms });
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::HttpHeader;

    #[test]
    fn picks_a_preferred_language_when_mpv_did_not() {
        let track = |id: i64, lang: Option<&str>, title: Option<&str>, selected: bool| Track {
            id,
            kind: TrackKind::Audio,
            title: title.map(str::to_owned),
            lang: lang.map(str::to_owned),
            codec: None,
            selected,
            external: false,
        };
        let prefs: Vec<String> = vec!["en".into(), "eng".into()];
        // Japanese is playing and English is tagged: switch to English.
        let t = vec![track(1, Some("jpn"), None, true), track(2, Some("eng"), None, false)];
        assert_eq!(prefer_audio_track(&t, &prefs), Some(2));
        // English is untagged but named in the title.
        let t = vec![track(1, Some("jpn"), None, true), track(2, None, Some("English 5.1"), false)];
        assert_eq!(prefer_audio_track(&t, &prefs), Some(2));
        // Already English: leave it alone. No English at all: leave it alone.
        let t = vec![track(1, Some("eng"), None, true), track(2, Some("jpn"), None, false)];
        assert_eq!(prefer_audio_track(&t, &prefs), None);
        let t = vec![track(1, Some("jpn"), None, true), track(2, Some("zho"), None, false)];
        assert_eq!(prefer_audio_track(&t, &prefs), None);
    }

    fn source() -> MediaSource {
        MediaSource {
            url: "https://cdn/v.mp4".into(),
            headers: vec![
                HttpHeader { name: "user-agent".into(), value: "UA".into() },
                HttpHeader { name: "cookie".into(), value: "a=1, b=2".into() },
            ],
            title: "Film $(rm -rf)".into(),
            start_ms: Some(65_500),
            subtitles: vec![],
            audio_languages: vec!["en".into(), "eng".into()],
            subtitle_languages: vec![],
            tuning: Default::default(),
            dolby_vision: false,
        }
    }

    #[test]
    fn options_are_hardened() {
        let o = base_options(&MpvConfig::default(), &source());
        let get = |k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.as_str()).collect::<Vec<_>>();
        assert_eq!(get("ytdl"), vec!["no"]);
        assert_eq!(get("config"), vec!["no"]);
        assert_eq!(get("load-scripts"), vec!["no"]);
        assert!(get("demuxer-lavf-o")[0].contains("protocol_whitelist") && !get("demuxer-lavf-o")[0].contains("file"));
        assert_eq!(get("start"), vec!["65.500"]);
        assert_eq!(get("user-agent"), vec!["UA"]);
        assert_eq!(get("http-header-fields"), vec!["%16%Cookie: a=1, b=2"]);
        assert_eq!(get("title"), vec!["Film (rm -rf) — Nimbus"], "property expansion stripped");
        assert_eq!(get("alang"), vec!["en,eng"]);
    }

    #[test]
    fn buffer_settings_reach_mpv_and_are_kept_in_range() {
        let get = |o: &[(String, String)], k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.clone()).collect::<Vec<_>>();
        // Untouched settings behave exactly as before they were settings.
        let o = base_options(&MpvConfig::default(), &source());
        assert_eq!(get(&o, "demuxer-max-bytes"), vec!["150MiB"]);
        assert_eq!(get(&o, "cache-pause-wait"), vec!["4"]);
        assert_eq!(get(&o, "network-timeout"), vec!["30"]);
        // Chosen values go through, and nonsense is clamped rather than handed to mpv.
        let mut src = source();
        src.tuning.buffer = nimbus_playback::BufferTuning { cache_mib: 512, resume_after_secs: 10, network_timeout_secs: 60 };
        let o = base_options(&MpvConfig::default(), &src);
        assert_eq!(
            (get(&o, "demuxer-max-bytes"), get(&o, "cache-pause-wait"), get(&o, "network-timeout")),
            (vec!["512MiB".to_owned()], vec!["10".to_owned()], vec!["60".to_owned()])
        );
        src.tuning.buffer = nimbus_playback::BufferTuning { cache_mib: u32::MAX, resume_after_secs: u32::MAX, network_timeout_secs: 0 };
        let o = base_options(&MpvConfig::default(), &src);
        assert_eq!((get(&o, "demuxer-max-bytes"), get(&o, "network-timeout")), (vec!["2048MiB".to_owned()], vec!["5".to_owned()]));
    }

    #[test]
    fn subtitle_style_maps_to_mpv_properties() {
        let get =
            |style: &SubtitleStyle, k: &str| subtitle_style_properties(style.clone()).into_iter().find(|(n, _)| *n == k).map(|(_, v)| v);
        let d = SubtitleStyle::default();
        assert_eq!(get(&d, "sub-scale").as_deref(), Some("1.00"));
        assert_eq!(get(&d, "sub-pos").as_deref(), Some("100"));
        assert_eq!(get(&d, "sub-border-style").as_deref(), Some("outline-and-shadow"));
        assert_eq!(get(&d, "sub-font").as_deref(), Some("sans-serif"));
        assert_eq!(get(&d, "sub-color").as_deref(), Some("#FFFFFF"));
        let big = SubtitleStyle {
            size_percent: 150,
            position: 90,
            outline: 5,
            shadow: 2,
            background: true,
            font: "Georgia".into(),
            color: "#ffd400".into(),
        };
        assert_eq!(get(&big, "sub-scale").as_deref(), Some("1.50"));
        assert_eq!(get(&big, "sub-pos").as_deref(), Some("90"));
        assert_eq!(get(&big, "sub-border-style").as_deref(), Some("background-box"));
        assert_eq!(get(&big, "sub-font").as_deref(), Some("Georgia"));
        assert_eq!(get(&big, "sub-color").as_deref(), Some("#FFD400"));
        assert_eq!(get(&SubtitleStyle { size_percent: 9999, ..d.clone() }, "sub-scale").as_deref(), Some("2.00"), "clamped");
    }

    #[test]
    fn video_choices_reach_mpv_only_when_changed_and_only_from_the_lists() {
        let get = |o: &[(String, String)], k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.clone()).collect::<Vec<_>>();
        // Defaults: exactly what it did before.
        let o = base_options(&MpvConfig::default(), &source());
        assert_eq!(get(&o, "hwdec"), vec!["auto-safe"]);
        assert!(get(&o, "vo").is_empty() && get(&o, "gpu-api").is_empty());
        // A chosen decoder, renderer and API are used; switching hardware decoding off still wins.
        let mut src = source();
        src.tuning.video = VideoTuning {
            decoder: "d3d11va-copy".into(),
            renderer: "gpu-next".into(),
            graphics_api: "vulkan".into(),
            ..Default::default()
        };
        let o = base_options(&MpvConfig::default(), &src);
        assert_eq!(
            (get(&o, "hwdec"), get(&o, "vo"), get(&o, "gpu-api")),
            (vec!["d3d11va-copy".to_owned()], vec!["gpu-next,gpu".to_owned()], vec!["vulkan".to_owned()])
        );
        let off = MpvConfig { hardware_decoding: false, ..Default::default() };
        assert_eq!(get(&base_options(&off, &src), "hwdec"), vec!["no"]);
        // Anything not on the lists is dropped to the default, never passed on.
        src.tuning.video = VideoTuning {
            decoder: "auto-safe,vo=null".into(),
            renderer: "gpu --script=x".into(),
            graphics_api: "x".into(),
            ..Default::default()
        };
        let o = base_options(&MpvConfig::default(), &src);
        assert_eq!(get(&o, "hwdec"), vec!["auto-safe"]);
        assert!(get(&o, "vo").is_empty() && get(&o, "gpu-api").is_empty());
        // Runtime choices.
        let p = |v: &VideoTuning, k: &str| video_properties(v).into_iter().find(|(n, _)| *n == k).map(|(_, x)| x).unwrap();
        let high = VideoTuning { quality: "high".into(), deinterlace: true, tone_mapping: "hable".into(), ..Default::default() };
        assert_eq!(
            (p(&high, "scale").as_str(), p(&high, "deband").as_str(), p(&high, "deinterlace").as_str(), p(&high, "tone-mapping").as_str()),
            ("ewa_lanczossharp", "yes", "yes", "hable")
        );
        assert_eq!(p(&VideoTuning::default(), "scale"), "bilinear");
        // HDR output is off unless chosen, and choosing it asks for the newer renderer.
        assert_eq!(colorspace_hint(&VideoTuning::default()), "no");
        let hdr = VideoTuning { hdr_output: true, ..Default::default() };
        assert_eq!(colorspace_hint(&hdr), "yes");
        src.tuning.video = hdr;
        assert_eq!(get(&base_options(&MpvConfig::default(), &src), "vo"), vec!["gpu-next,gpu"]);
        // A Dolby Vision source asks for it too, unless the classic renderer was chosen on purpose.
        let mut dv = source();
        dv.dolby_vision = true;
        assert_eq!(get(&base_options(&MpvConfig::default(), &dv), "vo"), vec!["gpu-next,gpu"]);
        dv.tuning.video = VideoTuning { renderer: "gpu".into(), ..Default::default() };
        assert_eq!(get(&base_options(&MpvConfig::default(), &dv), "vo"), vec!["gpu"]);
        assert!(get(&base_options(&MpvConfig::default(), &source()), "vo").is_empty());
    }

    #[test]
    fn audio_choices_map_to_mpv_properties() {
        let get = |a: &AudioTuning, k: &str| audio_properties(a).into_iter().find(|(n, _)| *n == k).map(|(_, v)| v).unwrap();
        let d = AudioTuning::default();
        assert_eq!(
            (get(&d, "audio-channels").as_str(), get(&d, "af").as_str(), get(&d, "audio-device").as_str()),
            ("auto-safe", "", "auto")
        );
        let night = AudioTuning { downmix: true, processing: AudioProcessing::Night, device: "wasapi/{x}".into() };
        assert_eq!(get(&night, "audio-channels"), "stereo");
        assert!(get(&night, "af").starts_with("lavfi=[acompressor=") && get(&night, "af").contains("alimiter"));
        assert_eq!(get(&night, "audio-device"), "wasapi/{x}");
        assert!(get(&AudioTuning { processing: AudioProcessing::Normalize, ..Default::default() }, "af").contains("dynaudnorm"));
        // A device name with a line break never reaches mpv.
        assert_eq!(get(&AudioTuning { device: "a\nb".into(), ..Default::default() }, "audio-device"), "auto");
    }

    #[test]
    fn audio_device_list_parsing() {
        let d = parse_audio_devices(
            r#"[{"name":"auto","description":"Autoselect device"},{"name":"wasapi/{1}","description":"Speakers (Realtek)"},{"name":"wasapi/{2}"},{"description":"no name"}]"#,
        );
        assert_eq!(d.len(), 2);
        assert_eq!((d[0].name.as_str(), d[0].description.as_str()), ("wasapi/{1}", "Speakers (Realtek)"));
        assert_eq!(d[1].description, "wasapi/{2}", "falls back to the name");
        assert!(parse_audio_devices("nope").is_empty());
    }

    #[test]
    fn embedded_mode_draws_video_only() {
        let cfg = MpvConfig { embed_window: Some(0x1234), ..Default::default() };
        let o = base_options(&cfg, &source());
        let get = |k: &str| o.iter().filter(|(a, _)| a == k).map(|(_, b)| b.as_str()).collect::<Vec<_>>();
        assert_eq!(get("wid"), vec!["4660"]);
        assert_eq!(get("osc"), vec!["no"]);
        assert_eq!(get("input-default-bindings"), vec!["no"]);
        assert!(get("title").is_empty(), "no separate window to title");
        // Hardening is unchanged in embedded mode.
        assert_eq!(get("ytdl"), vec!["no"]);
        // Headless wins over embedding (tests, CI).
        let headless = MpvConfig { headless: true, embed_window: Some(1), ..Default::default() };
        assert!(base_options(&headless, &source()).iter().all(|(k, _)| k != "wid"));
    }

    #[test]
    fn track_parsing() {
        let t = parse_tracks(
            r#"[{"id":1,"type":"video","codec":"h264","selected":true},{"id":2,"type":"audio","lang":"spa","title":"Español"},{"id":1,"type":"sub","external":true,"lang":"eng"},{"type":"audio"}]"#,
        );
        assert_eq!(t.len(), 3);
        assert_eq!(t[1].kind, TrackKind::Audio);
        assert_eq!(t[1].lang.as_deref(), Some("spa"));
        assert!(t[2].external);
        assert!(parse_tracks("not json").is_empty());
    }
}
