//! Kotlin-facing API for the Android TV client.
//!
//! Deliberately small: the app talks to the core with the same JSON commands
//! the desktop dev bridge uses (`call("home", "{}")`), so the protocol is
//! defined once in `nimbus_application::commands`. Kotlin implements
//! [`NativePlayer`] with Media3 ExoPlayer and reports player events back
//! through [`NimbusCore::player_event`]; core events arrive on
//! [`EventListener::on_event`].
//!
//! Threading: `call` blocks on the core's own Tokio runtime, so Kotlin must
//! invoke it off the main thread (Dispatchers.IO). [`NativePlayer`] methods are
//! called from Rust worker threads and must hand work to the main looper
//! without blocking. What the core wants to know about the player in return (decoder, codec, dropped frames, the
//! engine in use) is not asked for over the bridge: Kotlin pushes a stats snapshot about once a second
//! ([`NimbusCore::player_stats`]) and the core reads the last one, so no Rust worker ever waits on Android's main looper.

use nimbus_application::{AppCore, AppError};
use nimbus_playback::{
    EventSink, MediaSource, MpvTarget, PlaybackState, PlaybackStats, Player, PlayerError, PlayerEvent, PlayerSnapshot, mpv_options,
};
use parking_lot::Mutex;
use serde_json::{Value, json};
use std::sync::{Arc, OnceLock};

uniffi::setup_scaffolding!();

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    /// `json` is a serialized `AppError`: `{"code": "...", "message": "...", "host": ...}`.
    #[error("{json}")]
    App { json: String },
}

impl From<AppError> for FfiError {
    fn from(e: AppError) -> Self {
        FfiError::App {
            json: serde_json::to_string(&e).unwrap_or_else(|_| format!("{{\"code\":\"invalid\",\"message\":{:?}}}", e.message)),
        }
    }
}

/// Implemented in Kotlin with Media3. Every method must return quickly.
#[uniffi::export(with_foreign)]
pub trait NativePlayer: Send + Sync {
    /// `source_json` is a serialized `MediaSource` (url, headers, title,
    /// startMs, subtitles, audioLanguages, subtitleLanguages).
    fn prepare(&self, source_json: String);
    fn play(&self);
    fn pause(&self);
    fn seek(&self, position_ms: i64);
    fn select_audio_track(&self, track_id: i64);
    fn select_subtitle_track(&self, track_id: Option<i64>);
    fn set_subtitle_delay(&self, delay_ms: i64);
    fn set_volume(&self, volume: f64);
    fn set_muted(&self, muted: bool);
    /// Audio/video sync offset. Players without the control ignore it.
    fn set_audio_delay(&self, delay_ms: i64);
    /// Runtime-changeable player properties (subtitle style, audio and video tuning), as the same
    /// name/value pairs the desktop player sets on libmpv. A player applies the ones it understands and
    /// ignores the rest; one failing never affects another.
    fn set_properties(&self, properties: Vec<PlayerProperty>);
    /// A subtitle file already on disk (an app-private path); the player loads and selects it.
    fn add_subtitle_file(&self, path: String);
    /// Whether `add_subtitle` works. If not, subtitles come with the source instead.
    fn adds_subtitles_while_playing(&self) -> bool;
    /// Add a subtitle to the playback in progress, or once it has opened.
    fn add_subtitle(&self, subtitle: AddonSubtitleFile);
    fn stop(&self);
}

/// One player property to change while playing.
#[derive(uniffi::Record)]
pub struct PlayerProperty {
    pub name: String,
    pub value: String,
}

/// An add-on's subtitle, saved to an app-private path.
#[derive(uniffi::Record)]
pub struct AddonSubtitleFile {
    pub path: String,
    pub lang: String,
    pub title: String,
    /// Show it, unless a subtitle is showing already.
    pub select: bool,
    /// The `session` of the source it is for; ignore it when playing another.
    pub session: i64,
}

fn properties(list: Vec<(&'static str, String)>) -> Vec<PlayerProperty> {
    list.into_iter().map(|(name, value)| PlayerProperty { name: name.to_owned(), value }).collect()
}

/// Receives serialized `AppEvent`s (`{"kind": "player", "event": {...}}`, …).
#[uniffi::export(with_foreign)]
pub trait EventListener: Send + Sync {
    fn on_event(&self, json: String);
}

/// The platform's secret storage (Android Keystore-backed on the TV), used
/// for the sync refresh token. Must be safe to call from any thread.
#[uniffi::export(with_foreign)]
pub trait NativeSecrets: Send + Sync {
    /// Null if there is no such secret; throws if the store can't be read just now, so the sign-in is kept.
    fn get(&self, key: String) -> Result<Option<String>, SecretsError>;
    /// Returns false if the secret couldn't be stored.
    fn set(&self, key: String, value: String) -> bool;
    fn delete(&self, key: String);
}

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum SecretsError {
    #[error("{reason}")]
    Unavailable { reason: String },
}

/// An exception the Kotlin side didn't declare counts as "can't read it just now" too.
impl From<uniffi::UnexpectedUniFFICallbackError> for SecretsError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        Self::Unavailable { reason: e.reason }
    }
}

struct SecretsBridge(Arc<dyn NativeSecrets>);

impl nimbus_application::SecretStore for SecretsBridge {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        self.0.get(key.to_owned()).map_err(|e| e.to_string())
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        if self.0.set(key.to_owned(), value.to_owned()) { Ok(()) } else { Err("the keystore refused to store it".into()) }
    }
    fn delete(&self, key: &str) {
        self.0.delete(key.to_owned())
    }
}

/// Adapts the Kotlin player to the core's `Player` contract and keeps the
/// snapshot the core reads (position, tracks, state) up to date from the
/// events Kotlin reports.
struct BridgePlayer {
    native: Arc<dyn NativePlayer>,
    snap: Mutex<PlayerSnapshot>,
    /// Held while an event is applied and sent on, so two threads reporting at once can't deliver them out of order
    /// relative to the snapshot. Holds the session last prepared.
    event_lock: Mutex<u64>,
    sink: EventSink,
    /// The newest stats Kotlin pushed for the source being played; read by the core without calling into Kotlin.
    stats: Mutex<Option<PlaybackStats>>,
    /// The engine Kotlin plays with, e.g. "libmpv" or "Media3 ExoPlayer".
    engine: Mutex<String>,
}

/// What the engine is called until Kotlin says otherwise: the Media3 player is the one every device can run.
const DEFAULT_ENGINE: &str = "Media3 ExoPlayer";

impl BridgePlayer {
    fn new(native: Arc<dyn NativePlayer>, snapshot: PlayerSnapshot, sink: EventSink) -> Self {
        Self {
            native,
            snap: Mutex::new(snapshot),
            event_lock: Mutex::new(0),
            sink,
            stats: Mutex::new(None),
            engine: Mutex::new(DEFAULT_ENGINE.to_owned()),
        }
    }

    /// Stats pushed by Kotlin, kept for `Player::stats`. Like events, they carry the `session` of the source they are
    /// about, so the last numbers of the previous title are not taken for the next one's.
    fn record_stats(&self, session: Option<u64>, stats: PlaybackStats) {
        let current = self.event_lock.lock();
        if session.is_some_and(|s| s != *current) {
            return;
        }
        *self.stats.lock() = Some(stats);
    }

    fn set_engine(&self, engine: String) {
        let engine = engine.trim();
        if !engine.is_empty() {
            *self.engine.lock() = engine.to_owned();
        }
    }

    /// An event reported by Kotlin: apply it to the snapshot and pass it on, in one step. Kotlin works on its main
    /// thread, so it can still be reporting on the previous source after `prepare`; `session` tells those apart.
    fn record(&self, session: Option<u64>, e: PlayerEvent) {
        let current = self.event_lock.lock();
        if session.is_some_and(|s| s != *current) {
            return;
        }
        let e = match e {
            PlayerEvent::ChaptersChanged { chapters } => {
                let dur = self.snap.lock().duration_ms;
                PlayerEvent::ChaptersChanged { chapters: nimbus_playback::normalize_chapters(chapters, dur) }
            }
            other => other,
        };
        let extra = self.apply(&e);
        (self.sink)(*current, e);
        if let Some(ev) = extra {
            (self.sink)(*current, ev);
        }
    }

    /// A fresh snapshot in `state` that keeps the user's volume and mute, which belong to the player, not the title.
    fn reset_snapshot(s: &PlayerSnapshot, state: PlaybackState) -> PlayerSnapshot {
        PlayerSnapshot { state, volume: s.volume, muted: s.muted, ..Default::default() }
    }

    fn apply(&self, e: &PlayerEvent) -> Option<PlayerEvent> {
        let mut s = self.snap.lock();
        match e {
            PlayerEvent::StateChanged { state } => s.state = *state,
            PlayerEvent::Position { position_ms, duration_ms } => {
                // Media3 reports an unknown position as a negative number.
                s.position_ms = (*position_ms).max(0);
                if *duration_ms > 0 {
                    let dur_changed = s.duration_ms != *duration_ms;
                    s.duration_ms = *duration_ms;
                    if dur_changed && !s.chapters.is_empty() {
                        let reclassified = nimbus_playback::normalize_chapters(s.chapters.clone(), *duration_ms);
                        if reclassified != s.chapters {
                            s.chapters = reclassified.clone();
                            return Some(PlayerEvent::ChaptersChanged { chapters: reclassified });
                        }
                    }
                }
            }
            PlayerEvent::TracksChanged { tracks } => s.tracks = tracks.clone(),
            PlayerEvent::ChaptersChanged { chapters } => s.chapters = chapters.clone(),
            PlayerEvent::VolumeChanged { volume, muted } => {
                s.volume = *volume;
                s.muted = *muted;
            }
            PlayerEvent::SubtitleDelayChanged { delay_ms } => s.subtitle_delay_ms = *delay_ms,
            PlayerEvent::AudioDelayChanged { delay_ms } => s.audio_delay_ms = *delay_ms,
            PlayerEvent::NetStats { bytes_per_sec, buffered_ms } => {
                s.net_bytes_per_sec = *bytes_per_sec;
                s.buffered_ms = *buffered_ms;
            }
            PlayerEvent::SwarmStats { connected_peers, seen_peers, bytes_per_sec } => {
                s.swarm_peers = Some(*connected_peers);
                s.swarm_seen_peers = Some(*seen_peers);
                s.net_bytes_per_sec = *bytes_per_sec;
            }
            PlayerEvent::Error { message } => {
                s.error = Some(message.clone());
                s.state = PlaybackState::Failed;
            }
            PlayerEvent::Closed => {
                *s = Self::reset_snapshot(&s, PlaybackState::Idle);
                *self.stats.lock() = None;
            }
        }
        None
    }
}

impl Player for BridgePlayer {
    fn prepare(&self, source: MediaSource) -> Result<(), PlayerError> {
        let mut json = serde_json::to_value(&source).map_err(|e| PlayerError::Command(e.to_string()))?;
        // Kotlin's mpv player starts with these; its Media3 player ignores them.
        let options: Vec<_> = mpv_options(&MpvTarget::Android, &source)
            .into_iter()
            .map(|(name, value)| serde_json::json!({ "name": name, "value": value }))
            .collect();
        json["mpvOptions"] = options.into();
        let json = json.to_string();
        let mut current = self.event_lock.lock();
        *current = source.session;
        {
            let mut s = self.snap.lock();
            *s = PlayerSnapshot { title: Some(source.title.clone()), ..Self::reset_snapshot(&s, PlaybackState::Buffering) };
        }
        *self.stats.lock() = None;
        (self.sink)(*current, PlayerEvent::StateChanged { state: PlaybackState::Buffering });
        // Not while holding the lock: Kotlin may report something from inside this call, on this thread.
        drop(current);
        self.native.prepare(json);
        Ok(())
    }
    fn play(&self) -> Result<(), PlayerError> {
        self.native.play();
        Ok(())
    }
    fn pause(&self) -> Result<(), PlayerError> {
        self.native.pause();
        Ok(())
    }
    fn seek(&self, position_ms: i64) -> Result<(), PlayerError> {
        self.native.seek(position_ms.max(0));
        Ok(())
    }
    fn select_audio_track(&self, track_id: i64) -> Result<(), PlayerError> {
        self.native.select_audio_track(track_id);
        Ok(())
    }
    fn select_subtitle_track(&self, track_id: Option<i64>) -> Result<(), PlayerError> {
        self.native.select_subtitle_track(track_id);
        Ok(())
    }
    fn set_subtitle_delay(&self, delay_ms: i64) -> Result<(), PlayerError> {
        // The snapshot follows at once; Kotlin's own report later confirms it.
        self.snap.lock().subtitle_delay_ms = delay_ms;
        self.native.set_subtitle_delay(delay_ms);
        Ok(())
    }
    fn set_volume(&self, volume: f64) -> Result<(), PlayerError> {
        if !volume.is_finite() {
            return Err(PlayerError::Command("volume must be a finite number".into()));
        }
        let clamped = volume.clamp(0.0, 100.0);
        self.snap.lock().volume = clamped;
        self.native.set_volume(clamped);
        Ok(())
    }
    fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.snap.lock().muted = muted;
        self.native.set_muted(muted);
        Ok(())
    }
    fn set_audio_delay(&self, delay_ms: i64) -> Result<(), PlayerError> {
        self.snap.lock().audio_delay_ms = delay_ms;
        self.native.set_audio_delay(delay_ms);
        Ok(())
    }
    fn set_subtitle_style(&self, style: nimbus_playback::SubtitleStyle) -> Result<(), PlayerError> {
        self.native.set_properties(properties(nimbus_playback::subtitle_style_properties(style)));
        Ok(())
    }
    fn set_audio_tuning(&self, audio: nimbus_playback::AudioTuning) -> Result<(), PlayerError> {
        self.native.set_properties(properties(nimbus_playback::audio_properties(&audio)));
        Ok(())
    }
    fn set_video_tuning(&self, video: nimbus_playback::VideoTuning) -> Result<(), PlayerError> {
        self.native.set_properties(properties(nimbus_playback::video_properties(&video)));
        Ok(())
    }
    fn add_subtitle_file(&self, path: &std::path::Path) -> Result<(), PlayerError> {
        self.native.add_subtitle_file(path.to_string_lossy().into_owned());
        Ok(())
    }
    fn adds_subtitles_while_playing(&self) -> bool {
        self.native.adds_subtitles_while_playing()
    }
    fn add_subtitle(&self, s: nimbus_playback::SubtitleFile) -> Result<(), PlayerError> {
        self.native.add_subtitle(AddonSubtitleFile {
            path: s.path.to_string_lossy().into_owned(),
            lang: s.lang,
            title: s.title,
            select: s.select,
            session: s.session as i64,
        });
        Ok(())
    }
    fn stop(&self) -> Result<(), PlayerError> {
        self.native.stop();
        let current = self.event_lock.lock();
        *self.stats.lock() = None;
        let changed = {
            let mut s = self.snap.lock();
            let was = s.state;
            *s = Self::reset_snapshot(&s, PlaybackState::Idle);
            was != PlaybackState::Idle
        };
        if changed {
            (self.sink)(*current, PlayerEvent::StateChanged { state: PlaybackState::Idle });
        }
        Ok(())
    }
    fn snapshot(&self) -> PlayerSnapshot {
        self.snap.lock().clone()
    }
    /// The last stats Kotlin pushed. Never calls into Kotlin, so it can't wait on the main looper.
    fn stats(&self) -> Option<PlaybackStats> {
        let mut stats = self.stats.lock().clone()?;
        if stats.engine.is_none() {
            stats.engine = Some(self.engine.lock().clone());
        }
        Some(stats)
    }
    fn engine_info(&self) -> String {
        self.engine.lock().clone()
    }
}

#[derive(uniffi::Object)]
pub struct NimbusCore {
    rt: tokio::runtime::Runtime,
    core: Arc<AppCore>,
    player: Arc<BridgePlayer>,
}

#[uniffi::export]
impl NimbusCore {
    /// Open (or create) the database in `data_dir` and start the core.
    #[uniffi::constructor]
    pub fn new(
        data_dir: String,
        player: Arc<dyn NativePlayer>,
        listener: Arc<dyn EventListener>,
        secrets: Arc<dyn NativeSecrets>,
        device_name: String,
    ) -> Result<Arc<Self>, FfiError> {
        if data_dir.trim().is_empty() {
            return Err(AppError::invalid("data_dir must not be empty").into());
        }
        nimbus_application::diagnostics::install_panic_hook(std::path::Path::new(&data_dir));
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("nimbus-core")
            .enable_all()
            .build()
            .map_err(|e| AppError::new(nimbus_application::ErrorCode::Storage, e.to_string()))?;
        let slot: Arc<OnceLock<Arc<BridgePlayer>>> = Arc::new(OnceLock::new());
        let slot2 = slot.clone();
        let core = rt.block_on(AppCore::start(std::path::Path::new(&data_dir), move |sink| {
            let p = Arc::new(BridgePlayer::new(player, PlayerSnapshot { volume: 100.0, ..Default::default() }, sink));
            let _ = slot2.set(p.clone());
            p
        }))?;
        let player =
            slot.get().cloned().ok_or_else(|| AppError::new(nimbus_application::ErrorCode::Player, "the player was not created"))?;
        // Torrent streaming uses the same lazy engine as the desktop app. The
        // cache stays in the app's private data directory, and the engine only
        // starts when a torrent source is first listed or played.
        let torrent_cache = std::path::Path::new(&data_dir).join("torrent-cache");
        core.set_torrent_factory(Arc::new(move || {
            let mut config = nimbus_torrent::TorrentConfig::from_env(torrent_cache.clone());
            // Keep DHT peer discovery, but do not persist its state on Android.
            config.dht_persistence = false;
            Box::pin(async move {
                let engine = nimbus_torrent::TorrentEngine::start(config).await.map_err(|e| e.to_string())?;
                Ok(engine as Arc<dyn nimbus_application::TorrentBackend>)
            })
        }));
        rt.block_on(core.configure_sync(nimbus_application::SyncPlatform {
            device_name,
            platform: "android-tv".into(),
            secrets: Arc::new(SecretsBridge(secrets)),
        }))?;
        rt.block_on(core.init_connect());

        // Forward core events to Kotlin from a thread of their own, in order: the callback is foreign code that may
        // take its time, and it must not hold up one of the two async workers.
        let mut rx = core.subscribe();
        let (tx, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        rt.spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => {
                        if let Ok(json) = serde_json::to_string(&ev)
                            && tx.send(json).is_err()
                        {
                            break;
                        }
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
        std::thread::Builder::new()
            .name("nimbus-events".into())
            .spawn(move || {
                while let Some(json) = out_rx.blocking_recv() {
                    listener.on_event(json);
                }
            })
            .map_err(|e| AppError::new(nimbus_application::ErrorCode::Player, format!("couldn't start the event thread: {e}")))?;
        Ok(Arc::new(Self { rt, core, player }))
    }

    /// Run a command (same names and arguments as the desktop app) and return
    /// its JSON result. Blocks: call it off the main thread.
    pub fn call(&self, command: String, args_json: String) -> Result<String, FfiError> {
        let args: Value = if args_json.trim().is_empty() {
            json!({})
        } else {
            serde_json::from_str(&args_json).map_err(|e| AppError::invalid(format!("arguments are not JSON: {e}")))?
        };
        let result = match command.as_str() {
            // The Android player always draws video inside the app; which engine it is, Kotlin says.
            "player_engine" => json!({"available": true, "detail": self.player.engine_info(), "embedded": true}),
            _ => self.rt.block_on(nimbus_application::commands::dispatch(&self.core, &command, &args))?,
        };
        Ok(result.to_string())
    }

    /// Kotlin reports a serialized `PlayerEvent` (`{"type": "position", ...}`).
    // It carries the `session` of the source it is about next to it. (Not a doc comment: those go into the bindings.)
    /// Never blocks on storage: the core persists progress on its own task.
    pub fn player_event(&self, json: String) {
        let parsed = serde_json::from_str::<Value>(&json).and_then(|v| {
            let session = v.get("session").and_then(Value::as_u64);
            Ok((session, serde_json::from_value::<PlayerEvent>(v)?))
        });
        match parsed {
            Ok((session, ev)) => self.player.record(session, ev),
            Err(e) => tracing::warn!("ignoring malformed player event: {e}"),
        }
    }

    /// Kotlin pushes how the video is coping (a serialized `PlaybackStats`, `{"videoCodec": "hevc", "hwdec": "mediacodec",
    /// "droppedFrames": 3, ...}`, with the `session` of the source next to it), about once a second while playing.
    /// The core reads the last one it got. Never blocks.
    pub fn player_stats(&self, json: String) {
        let parsed = serde_json::from_str::<Value>(&json).and_then(|v| {
            let session = v.get("session").and_then(Value::as_u64);
            Ok((session, serde_json::from_value::<PlaybackStats>(v)?))
        });
        match parsed {
            Ok((session, stats)) => self.player.record_stats(session, stats),
            Err(e) => tracing::warn!("ignoring malformed player stats: {e}"),
        }
    }

    /// Kotlin says which engine it plays with ("libmpv" or "Media3 ExoPlayer"), for Settings and diagnostic reports.
    pub fn set_player_engine(&self, engine: String) {
        self.player.set_engine(engine);
    }

    /// Report the connected audio sink's decoded/bitstream capabilities (serialized `AudioChainCapabilities`).
    /// Never synced across devices; clears cached stream rankings when changed.
    pub fn set_audio_capabilities(&self, capabilities_json: String) -> Result<(), FfiError> {
        let caps: nimbus_playback::AudioChainCapabilities =
            serde_json::from_str(&capabilities_json).map_err(|e| AppError::invalid(format!("audio capabilities are not JSON: {e}")))?;
        self.core.set_audio_capabilities(caps);
        Ok(())
    }

    /// Load a VobSub subtitle pair (an `.idx` index and its binary `.sub` pictures, up to 32 MB)
    /// directly as raw bytes and select it. Blocks: call it off the main thread.
    pub fn add_vobsub(&self, idx_name: String, idx: Vec<u8>, sub_name: String, pictures: Vec<u8>) -> Result<(), FfiError> {
        self.rt.block_on(self.core.add_vobsub_bytes(&idx_name, idx, &sub_name, pictures))?;
        Ok(())
    }

    /// Save progress and release the player; call from `onStop`/`onDestroy`.
    pub fn shutdown(&self) {
        self.core.sync_cancel_sign_in();
        self.core.connect_shutdown();
        let _ = self.rt.block_on(self.core.stop());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex as StdMutex;

    #[derive(Default)]
    struct RecordingPlayer {
        calls: StdMutex<Vec<String>>,
    }
    impl NativePlayer for RecordingPlayer {
        fn prepare(&self, source_json: String) {
            self.calls.lock().unwrap().push(format!("prepare {source_json}"));
        }
        fn play(&self) {
            self.calls.lock().unwrap().push("play".into());
        }
        fn pause(&self) {
            self.calls.lock().unwrap().push("pause".into());
        }
        fn seek(&self, p: i64) {
            self.calls.lock().unwrap().push(format!("seek {p}"));
        }
        fn select_audio_track(&self, id: i64) {
            self.calls.lock().unwrap().push(format!("audio {id}"));
        }
        fn select_subtitle_track(&self, id: Option<i64>) {
            self.calls.lock().unwrap().push(format!("sub {id:?}"));
        }
        fn set_subtitle_delay(&self, _: i64) {}
        fn set_volume(&self, _: f64) {}
        fn set_muted(&self, _: bool) {}
        fn set_audio_delay(&self, _: i64) {}
        fn set_properties(&self, _: Vec<PlayerProperty>) {}
        fn add_subtitle_file(&self, path: String) {
            self.calls.lock().unwrap().push(format!("sub_file {path}"));
        }
        fn adds_subtitles_while_playing(&self) -> bool {
            false
        }
        fn add_subtitle(&self, _: AddonSubtitleFile) {}
        fn stop(&self) {
            self.calls.lock().unwrap().push("stop".into());
        }
    }

    #[derive(Default)]
    struct MemSecrets(StdMutex<std::collections::HashMap<String, String>>);
    impl NativeSecrets for MemSecrets {
        fn get(&self, key: String) -> Result<Option<String>, SecretsError> {
            Ok(self.0.lock().unwrap().get(&key).cloned())
        }
        fn set(&self, key: String, value: String) -> bool {
            self.0.lock().unwrap().insert(key, value);
            true
        }
        fn delete(&self, key: String) {
            self.0.lock().unwrap().remove(&key);
        }
    }

    #[derive(Default)]
    struct Events(StdMutex<Vec<String>>);
    impl EventListener for Events {
        fn on_event(&self, json: String) {
            self.0.lock().unwrap().push(json);
        }
    }

    fn wait(f: impl Fn() -> bool) {
        for _ in 0..200 {
            if f() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("timed out");
    }

    /// Reports a failure from inside `prepare`, on the same thread.
    #[derive(Default)]
    struct FailsAtOnce(OnceLock<std::sync::Weak<BridgePlayer>>);
    impl NativePlayer for FailsAtOnce {
        fn prepare(&self, _: String) {
            if let Some(bridge) = self.0.get().and_then(std::sync::Weak::upgrade) {
                bridge.record(None, PlayerEvent::Error { message: "Invalid playback source".into() });
            }
        }
        fn play(&self) {}
        fn pause(&self) {}
        fn seek(&self, _: i64) {}
        fn select_audio_track(&self, _: i64) {}
        fn select_subtitle_track(&self, _: Option<i64>) {}
        fn set_subtitle_delay(&self, _: i64) {}
        fn set_volume(&self, _: f64) {}
        fn set_muted(&self, _: bool) {}
        fn set_audio_delay(&self, _: i64) {}
        fn set_properties(&self, _: Vec<PlayerProperty>) {}
        fn add_subtitle_file(&self, _: String) {}
        fn adds_subtitles_while_playing(&self) -> bool {
            false
        }
        fn add_subtitle(&self, _: AddonSubtitleFile) {}
        fn stop(&self) {}
    }

    #[test]
    fn a_player_that_fails_inside_prepare_does_not_hang_the_app() {
        let native = Arc::new(FailsAtOnce::default());
        let bridge = Arc::new(BridgePlayer::new(native.clone(), PlayerSnapshot::default(), Arc::new(|_, _| {})));
        let _ = native.0.set(Arc::downgrade(&bridge));
        let (tx, rx) = std::sync::mpsc::channel();
        let b = bridge.clone();
        std::thread::spawn(move || {
            let source = json!({"url": "https://cdn.test/a.mp4", "headers": [], "title": "A", "startMs": null, "subtitles": [],
                "audioLanguages": [], "subtitleLanguages": []});
            b.prepare(serde_json::from_value(source).unwrap()).unwrap();
            tx.send(()).unwrap();
        });
        rx.recv_timeout(std::time::Duration::from_secs(5)).expect("prepare returns");
        assert_eq!(bridge.snapshot().state, PlaybackState::Failed);
    }

    #[test]
    fn volume_and_mute_survive_a_new_title_and_a_stop_and_bad_values_are_refused() {
        let sink: EventSink = Arc::new(|_, _| {});
        let bridge = BridgePlayer::new(Arc::new(RecordingPlayer::default()), PlayerSnapshot { volume: 100.0, ..Default::default() }, sink);
        bridge.set_volume(40.0).unwrap();
        bridge.set_muted(true).unwrap();
        assert!(bridge.set_volume(f64::NAN).is_err());
        assert_eq!(bridge.snapshot().volume, 40.0);
        bridge.set_subtitle_delay(1500).unwrap();
        assert_eq!(bridge.snapshot().subtitle_delay_ms, 1500, "the snapshot follows at once");

        bridge.record(None, PlayerEvent::Position { position_ms: -9_223_372_036_854_775_807, duration_ms: 0 });
        assert_eq!(bridge.snapshot().position_ms, 0, "an unknown position is not stored as negative");

        let source: MediaSource = serde_json::from_value(json!({
            "url": "http://x/a.mp4", "title": "A", "headers": [], "startMs": null, "subtitles": [],
            "audioLanguages": [], "subtitleLanguages": []
        }))
        .unwrap();
        bridge.prepare(source).unwrap();
        let s = bridge.snapshot();
        assert_eq!((s.volume, s.muted, s.state), (40.0, true, PlaybackState::Buffering));

        bridge.record(None, PlayerEvent::Error { message: "boom".into() });
        assert_eq!(bridge.snapshot().state, PlaybackState::Failed);
        bridge.stop().unwrap();
        let s = bridge.snapshot();
        assert_eq!((s.volume, s.muted, s.state, s.title), (40.0, true, PlaybackState::Idle, None));
    }

    /// A native player that would hang the caller if it were ever asked anything while stats are read.
    #[test]
    fn pushed_stats_are_cached_per_source_and_never_ask_the_native_player() {
        let bridge = BridgePlayer::new(Arc::new(RecordingPlayer::default()), PlayerSnapshot::default(), Arc::new(|_, _| {}));
        assert_eq!(bridge.stats(), None, "nothing pushed yet");
        assert_eq!(bridge.engine_info(), "Media3 ExoPlayer");
        bridge.set_engine("  libmpv ".into());
        bridge.set_engine("   ".into());
        assert_eq!(bridge.engine_info(), "libmpv", "a blank name changes nothing");

        let source: MediaSource = serde_json::from_value(json!({
            "url": "http://x/a.mp4", "title": "A", "headers": [], "startMs": null, "subtitles": [],
            "audioLanguages": [], "subtitleLanguages": [], "session": 7
        }))
        .unwrap();
        bridge.prepare(source).unwrap();
        let hevc = PlaybackStats {
            video_codec: Some("hevc".into()),
            hwdec: Some("mediacodec".into()),
            dropped_frames: Some(3),
            ..Default::default()
        };
        bridge.record_stats(Some(7), hevc.clone());
        let got = bridge.stats().unwrap();
        assert_eq!((got.video_codec.as_deref(), got.hwdec.as_deref(), got.dropped_frames), (Some("hevc"), Some("mediacodec"), Some(3)));
        assert_eq!(got.engine.as_deref(), Some("libmpv"), "the engine is filled in when Kotlin did not name one");

        // The previous title's last numbers arrive late: ignored.
        bridge.record_stats(Some(6), PlaybackStats { video_codec: Some("av1".into()), ..Default::default() });
        assert_eq!(bridge.stats().unwrap().video_codec.as_deref(), Some("hevc"));
        // A new source starts clean, and so does a stop.
        let next: MediaSource = serde_json::from_value(json!({
            "url": "http://x/b.mp4", "title": "B", "headers": [], "startMs": null, "subtitles": [],
            "audioLanguages": [], "subtitleLanguages": [], "session": 8
        }))
        .unwrap();
        bridge.prepare(next).unwrap();
        assert_eq!(bridge.stats(), None);
        bridge.record_stats(Some(8), PlaybackStats { engine: Some("Media3 ExoPlayer 1.5".into()), ..hevc });
        assert_eq!(bridge.stats().unwrap().engine.as_deref(), Some("Media3 ExoPlayer 1.5"));
        bridge.stop().unwrap();
        assert_eq!(bridge.stats(), None);
    }

    /// The whole Android flow through the FFI surface, with a fake Kotlin player.
    #[test]
    fn json_commands_drive_the_core_and_native_player() {
        let mock_rt = tokio::runtime::Runtime::new().unwrap();
        let addr = mock_rt
            .block_on(nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()))
            .unwrap();
        let dir = std::env::temp_dir().join(format!("nimbus-ffi-{}", std::process::id()));
        let native = Arc::new(RecordingPlayer::default());
        let events = Arc::new(Events::default());
        let core =
            NimbusCore::new(dir.display().to_string(), native.clone(), events.clone(), Arc::new(MemSecrets::default()), "Test TV".into())
                .unwrap();

        // Errors come back as AppError JSON.
        let err =
            core.call("provider_preview".into(), json!({"url": format!("http://{addr}/stremio/manifest.json")}).to_string()).unwrap_err();
        let FfiError::App { json } = err;
        let e: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(e["code"], "localNeedsApproval");

        core.call("network_approve_host".into(), json!({"host": addr.to_string()}).to_string()).unwrap();
        core.call("provider_install".into(), json!({"url": format!("http://{addr}/stremio/manifest.json")}).to_string()).unwrap();
        let home: Value = serde_json::from_str(&core.call("home".into(), "{}".into()).unwrap()).unwrap();
        assert_eq!(home["rows"].as_array().unwrap().len(), 3);
        let engine: Value = serde_json::from_str(&core.call("player_engine".into(), String::new()).unwrap()).unwrap();
        assert_eq!(engine["embedded"], true);
        assert_eq!(engine["detail"], "Media3 ExoPlayer", "until Kotlin names its engine");
        core.set_player_engine("libmpv".into());
        let engine: Value = serde_json::from_str(&core.call("player_engine".into(), String::new()).unwrap()).unwrap();
        assert_eq!(engine["detail"], "libmpv");
        let status: Value = serde_json::from_str(&core.call("app_status".into(), "{}".into()).unwrap()).unwrap();
        assert_eq!(status["torrentAvailable"], true, "the Android core registers a torrent factory");

        core.call("details".into(), json!({"mediaType": "movie", "id": "nmock:1", "providerHint": null}).to_string()).unwrap();
        let streams: Value = serde_json::from_str(
            &core.call("streams".into(), json!({"target": {"mediaType": "movie", "id": "nmock:1"}}).to_string()).unwrap(),
        )
        .unwrap();
        let id = streams["streams"][0]["id"].as_str().unwrap().to_owned();
        core.call("play".into(), json!({"streamId": id, "fromStart": false}).to_string()).unwrap();
        let prepared = native.calls.lock().unwrap().iter().find(|c| c.starts_with("prepare ")).cloned().unwrap();
        let src: Value = serde_json::from_str(prepared.trim_start_matches("prepare ")).unwrap();
        assert!(src["mpvOptions"].as_array().unwrap().iter().any(|o| o["name"] == "demuxer-lavf-o"));
        let url = src["url"].as_str().unwrap();
        assert!(url.starts_with("http://127.0.0.1:") && url.contains("/s/"), "expected loopback policy proxy URL, got {url}");

        // Kotlin reports events; the core sees them and forwards them back out.
        core.player_event(json!({"type": "stateChanged", "state": "playing"}).to_string());
        core.player_stats(
            json!({"videoCodec": "hevc", "hwdec": "mediacodec", "width": 3840, "height": 2160, "droppedFrames": 1}).to_string(),
        );
        core.player_stats("not json".into()); // ignored, no panic
        let stats = core.player.stats().expect("the pushed stats reach the core");
        assert_eq!((stats.video_codec.as_deref(), stats.width, stats.engine.as_deref()), (Some("hevc"), Some(3840), Some("libmpv")));
        core.player_event(json!({"type": "position", "positionMs": 42_000, "durationMs": 90_000}).to_string());
        core.player_event(
            json!({
                "type": "chaptersChanged",
                "chapters": [
                    {"title": "Opening", "startMs": 5_000, "endMs": 65_000, "kind": "normal"},
                    {"title": "End Credits", "startMs": 70_000, "endMs": 0, "kind": "normal"}
                ]
            })
            .to_string(),
        );
        let view: Value = serde_json::from_str(&core.call("player_state".into(), "{}".into()).unwrap()).unwrap();
        assert_eq!(view["snapshot"]["positionMs"], 42_000);
        assert_eq!(view["snapshot"]["state"], "playing");
        assert_eq!(view["chapters"].as_array().unwrap().len(), 2);
        assert_eq!(view["chapters"][0]["kind"], "intro");
        assert_eq!(view["chapters"][1]["kind"], "credits");
        assert_eq!(view["chapters"][1]["endMs"], 90_000);
        wait(|| events.0.lock().unwrap().iter().any(|e| e.contains("\"positionMs\":42000")));
        wait(|| events.0.lock().unwrap().iter().any(|e| e.contains("\"chaptersChanged\"")));

        core.call("player_pause".into(), "{}".into()).unwrap();
        core.call("player_audio".into(), json!({"trackId": 2}).to_string()).unwrap();
        core.player_event(json!({"type": "stateChanged", "state": "paused"}).to_string());

        // VobSub (.idx + .sub) pair goes straight through FFI as raw bytes and saves both files side by side.
        let valid_idx = b"# VobSub index file, v7 (do not modify this line!)\nsize: 720x480\n".to_vec();
        let valid_sub = vec![0x00, 0x00, 0x01, 0xBA, 0x44, 0x00, 0x04, 0x00, 0x04, 0x01];
        core.add_vobsub("Movie (2024).idx".into(), valid_idx.clone(), "Movie (2024).sub".into(), valid_sub.clone()).unwrap();
        let added_idx = native
            .calls
            .lock()
            .unwrap()
            .iter()
            .find_map(|c| c.strip_prefix("sub_file "))
            .expect("native player received the VobSub .idx path")
            .to_owned();
        assert!(added_idx.ends_with(".idx"), "expected .idx path, got {added_idx}");
        let idx_path = std::path::PathBuf::from(&added_idx);
        let sub_path = idx_path.with_extension("sub");
        assert_eq!(std::fs::read(&idx_path).unwrap(), valid_idx);
        assert_eq!(std::fs::read(&sub_path).unwrap(), valid_sub);

        // Invalid VobSub inputs are rejected with structured AppError JSON.
        assert!(core.add_vobsub("bad.idx".into(), b"not an index".to_vec(), "bad.sub".into(), valid_sub.clone()).is_err());
        assert!(core.add_vobsub("text.idx".into(), valid_idx.clone(), "text.sub".into(), b"{1}{2}MicroDVD".to_vec()).is_err());
        assert!(core.add_vobsub("big.idx".into(), valid_idx, "big.sub".into(), vec![0u8; 32 * 1024 * 1024 + 1]).is_err());
        // Pausing saves progress.
        wait(|| {
            let lib: Value = serde_json::from_str(&core.call("library".into(), "{}".into()).unwrap()).unwrap();
            lib["continueWatching"].as_array().is_some_and(|a| a.len() == 1)
        });
        // A report about an earlier source, still on its way when this one started, changes nothing.
        core.player_event(json!({"type": "position", "positionMs": 7_000, "durationMs": 90_000, "session": 0}).to_string());
        assert_eq!(core.player.snapshot().position_ms, 42_000);
        core.player_event("not json".into()); // ignored, no panic
        let sync: Value = serde_json::from_str(&core.call("sync_status".into(), "{}".into()).unwrap()).unwrap();
        assert_eq!(sync["available"], true);
        assert_eq!(sync["deviceName"], "Test TV");
        core.shutdown();
        let calls = native.calls.lock().unwrap().clone();
        assert!(
            calls.contains(&"pause".to_string()) && calls.contains(&"audio 2".to_string()) && calls.contains(&"stop".to_string()),
            "{calls:?}"
        );
        std::fs::remove_dir_all(dir).ok();
    }
}
