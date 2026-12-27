//! The application facade shared by every client.
//!
//! The desktop shell (and later the Android TV FFI layer) talks only to
//! [`AppCore`]. It owns the provider registry, storage, network policy and the
//! platform player, and exposes use cases with UI-ready return types.

mod addon_backup;
mod artwork;
mod cache;
mod catalog;
mod collections;
pub mod commands;
mod compat;
pub mod connect;
pub mod diagnostics;
#[cfg(feature = "discord")]
pub mod discord;
mod error;
pub mod health;
mod playback;
mod prefetch;
mod presence;
mod profiles;
mod providers;
mod search_dedup;
mod search_history;
mod settings;
mod subtitle_delay;
mod subtitles;
mod sync;
mod torrent;
mod updates;
mod vault;
pub mod video;
pub mod views;
mod vpn_watch;

pub use addon_backup::{BackupEntry, parse as parse_addons_backup};
pub use artwork::Artwork;
pub use collections::{CollectionView, RatingView};
pub use compat::CompatEntry;
pub use connect::{ConnectStatusView, PairedDeviceView, PairingSessionView};
pub use error::{AppError, AppResult, ErrorCode};
pub use nimbus_playback::AudioChainCapabilities;
pub use nimbus_sync_protocol::{ConnectTarget, HandoffRequest, RemoteAction, RemotePlaybackStatus, TrackKindArg};
pub use profiles::{ProfileView, ProfilesView};
pub use settings::{
    NetworkSettings, Settings, TORRENT_BIND_ENV_VAR, Theme, TorrentBindConfig, TorrentBindStatus, TorrentProfile,
    resolve_torrent_bind_device, torrent_bind_env_override,
};
pub use sync::{LoginView, MemorySecrets, SecretStore, SyncPhase, SyncPlatform, SyncStatusView};
pub use torrent::{
    AdapterFingerprint, AdapterHealth, SwarmStats, TorrentBackend, TorrentFactory, TorrentRequest, TorrentStream,
    compare_adapter_fingerprint,
};
pub use updates::{UpdateInfo, is_newer};
pub use vault::VaultStatusView;
pub use video::{Choice, VideoChoices};
pub use views::*;

use nimbus_domain::{MediaDetails, MediaId};
use nimbus_local_store::Store;
use nimbus_playback::{EventSink, Player, PlayerEvent};
use nimbus_provider_api::MediaProvider;
use nimbus_security::{NetworkPolicy, SafeHttpClient, SharedPolicy};
use parking_lot::{Mutex, RwLock};
use playback::{AutoSwitch, NowPlaying, SpeedTracker, StreamCacheEntry, Trouble};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Pushed to the UI (Tauri events / dev-bridge SSE).
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AppEvent {
    Player {
        event: PlayerEvent,
    },
    LibraryChanged,
    /// The position in what is playing was saved; nothing else about the library changed.
    ProgressChanged,
    /// Home's rows have newer (or no longer reachable) content than what was returned.
    HomeChanged,
    ProvidersChanged,
    /// Settings changed from another device (via sync).
    SettingsChanged,
    /// A different profile is now active: everything personal (library, history, settings) has changed.
    ProfileChanged,
    /// Sync status changed: sign-in progress, a cycle started or finished.
    SyncChanged,
    /// Nimbus Connect device list, pairing state, or remote-control target changed.
    ConnectChanged,
    /// Live playback status reported by a remote Nimbus screen being controlled.
    RemoteStatus {
        status: RemotePlaybackStatus,
    },
    /// Companion remote sent a text search query to display on this screen.
    RemoteSearch {
        query: String,
    },
    /// An incoming handoff targeted a PIN-locked profile; UI should prompt for the PIN.
    #[serde(rename_all = "camelCase")]
    ProfileUnlockRequired {
        profile_id: String,
        from_device_name: String,
        request: HandoffRequest,
    },
    /// Something the app did on its own that the user should hear about (a toast).
    Notice {
        message: String,
    },
    /// Nimbus restarted playback on its own (after a VPN reconnect): the UI should show the player again.
    PlaybackResumed,
}

pub(crate) struct Installed {
    pub provider: Arc<dyn MediaProvider>,
    pub manifest_url: String,
    pub enabled: bool,
    /// Why it couldn't be loaded. It stays listed so it can be fixed or removed, but is never asked for anything
    /// (`provider` is then a stand-in that only knows the stored manifest).
    pub problem: Option<AppError>,
}

impl Installed {
    pub fn usable(&self) -> bool {
        self.enabled && self.problem.is_none()
    }
}

/// How long after the start the first cleanup of the metadata cache runs.
const CACHE_CLEANUP_DELAY: Duration = Duration::from_secs(60);
/// How long an expired cache entry is kept, for when its add-on can't be reached.
const CACHE_KEEP_DAYS: i64 = 30;

pub struct AppCore {
    /// The main database: add-ons, network settings, sync, and the default profile's library and settings.
    pub(crate) store: Arc<Mutex<Store>>,
    /// Which profile is in use, and where its library lives (see `profiles`).
    pub(crate) profile: RwLock<profiles::ActiveProfile>,
    /// The settings last read for the active profile. Progress saves happen every few seconds and would otherwise
    /// re-read and re-parse the whole blob each time. Keyed by profile id, so switching profiles reads again.
    pub(crate) settings_cache: RwLock<Option<(String, Settings)>>,
    /// Goes up whenever the cache is dropped, so a read that began before that can't put old settings back.
    pub(crate) settings_version: std::sync::atomic::AtomicU64,
    /// Whether someone has picked a profile since the app started (only matters with more than one).
    pub(crate) profile_chosen: std::sync::atomic::AtomicBool,
    pub(crate) pin_guard: Mutex<profiles::PinGuard>,
    pub(crate) policy: SharedPolicy,
    pub(crate) http: SafeHttpClient,
    pub(crate) artwork: Arc<artwork::ArtworkStore>,
    pub(crate) prefetch: Arc<prefetch::Prefetcher>,
    pub(crate) providers: Arc<RwLock<Vec<Installed>>>,
    /// Extra profiles' databases opened so far, so each is opened (and migrated) once.
    pub(crate) profile_stores: profiles::ProfileStores,
    /// Home catalogs being fetched behind what is on screen.
    pub(crate) home_fetches: Arc<catalog::HomeFetches>,
    pub(crate) player: Arc<dyn Player>,
    pub(crate) events: broadcast::Sender<AppEvent>,
    /// Timings and failures of recent add-on requests.
    pub(crate) requests: Arc<health::RequestLog>,
    pub(crate) streams: Mutex<cache::Lru<String, StreamCacheEntry>>,
    /// The source last recorded as working for a title, so resuming doesn't write the same preference again.
    pub(crate) last_source_note: Mutex<Option<(String, String)>>,
    /// The volume last chosen in the player; the next playback starts there. Kept until the app closes.
    pub(crate) session_volume: Mutex<Option<f64>>,
    /// Recently fetched source lists by target, so asking again within a minute is instant.
    pub(crate) streams_view: Mutex<cache::Lru<String, StreamsView>>,
    /// One lock per target, so identical lookups wait for each other instead of all asking the add-ons at once. An
    /// entry lives only while a lookup for that target is under way.
    pub(crate) streams_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Watches the current playback for trouble that warrants trying another source.
    pub(crate) trouble: Mutex<Trouble>,
    pub(crate) auto_switch: Mutex<AutoSwitch>,
    /// Recent download speed samples, to learn what this connection can sustain.
    pub(crate) speed: Mutex<SpeedTracker>,
    /// The torrent engine, when this build has one.
    pub(crate) torrent: RwLock<Option<Arc<dyn TorrentBackend>>>,
    /// How to start the engine the first time a torrent source is needed (and torrents are turned on).
    pub(crate) torrent_factory: RwLock<Option<TorrentFactory>>,
    pub(crate) torrent_start: tokio::sync::Mutex<()>,
    /// Last startup error from the torrent factory (for example a disconnected VPN adapter), cleared on success or reset.
    pub(crate) torrent_start_error: RwLock<Option<String>>,
    /// The bound-adapter watcher (see `vpn_watch`): its state, what wakes it, and a lock so looks don't overlap.
    pub(crate) vpn: Mutex<vpn_watch::VpnWatch>,
    pub(crate) vpn_wake: Arc<tokio::sync::Notify>,
    pub(crate) vpn_tick_lock: tokio::sync::Mutex<()>,
    /// Device-local torrent adapter binding preference loaded from the main DB (never synced).
    pub(crate) torrent_bind: RwLock<TorrentBindConfig>,
    /// Loopback HTTP/HLS policy proxy for `StreamSource::Url` playback (lazily started on first HTTP play).
    pub(crate) stream_proxy: tokio::sync::Mutex<Option<Arc<nimbus_security::StreamProxy>>>,
    /// Non-blocking handle to the started stream proxy for throughput metering and session revocation.
    pub(crate) stream_proxy_ref: RwLock<Option<Arc<nimbus_security::StreamProxy>>>,
    /// Active stream proxy session id belonging to the currently playing HTTP stream.
    pub(crate) active_proxy_session: Mutex<Option<u64>>,
    /// Active stream proxy session ids belonging to proxied external subtitles (for players like Media3).
    pub(crate) active_subtitle_proxy_sessions: Mutex<Vec<u64>>,
    /// Held while a source starts (see `play_inner`), so two start-ups never overlap.
    pub(crate) play_lock: tokio::sync::Mutex<()>,
    /// Moved on by every `play` and `stop`; a start-up that sees it change gives way to the newer request.
    pub(crate) play_generation: tokio::sync::watch::Sender<u64>,
    /// The `MediaSource::session` last handed to the player; events about any other are out of date.
    pub(crate) player_session: std::sync::atomic::AtomicU64,
    /// Add-on subtitles on their way to what is playing.
    pub(crate) subtitle_load: Mutex<Option<playback::SubtitleLoad>>,
    /// Held while recovering from trouble (a retry, a switch), so two never run at once.
    pub(crate) recovery_lock: tokio::sync::Mutex<()>,
    /// Whether the device has a network connection, as far as the app has said (see `network_changed`).
    pub(crate) online: tokio::sync::watch::Sender<bool>,
    /// Counts the network changes, so watching for the effects of one ends when the next one comes.
    pub(crate) network_changes: std::sync::atomic::AtomicU64,
    pub(crate) details: Arc<Mutex<cache::Lru<MediaId, Arc<MediaDetails>>>>,
    /// Bidirectional cross-ID links learned from search dedup, catalogs, and details (e.g. `imdb:tt... <-> tmdb:... <-> jellyfin:...`).
    pub(crate) alternate_ids: Arc<Mutex<cache::Lru<MediaId, Vec<MediaId>>>>,
    pub(crate) now_playing: Mutex<Option<NowPlaying>>,
    /// Settings → Subtitles → remember the delay per language (mirrors the saved setting).
    pub(crate) remember_sub_delay: std::sync::atomic::AtomicBool,
    /// When the current video started playing, and whether its decoder check has run (see `compat`).
    pub(crate) compat_watch: Mutex<compat::Watch>,
    /// The language whose remembered delay is in effect for the current playback.
    pub(crate) sub_delay_lang: Mutex<Option<String>>,
    pub(crate) data_dir: PathBuf,
    pub(crate) sync: Mutex<sync::SyncRuntime>,
    pub(crate) sync_wake: tokio::sync::Notify,
    /// Whether this device is signed in to sync, for what only runs then (mirrors the saved sign-in).
    pub(crate) sync_signed_in: tokio::sync::watch::Sender<bool>,
    pub(crate) sync_token_lock: tokio::sync::Mutex<()>,
    pub(crate) sync_cycle_lock: tokio::sync::Mutex<()>,
    pub(crate) vault: Mutex<vault::VaultRuntime>,
    pub(crate) connect: Mutex<connect::ConnectRuntime>,
    /// Discord Rich Presence (Settings → General); does nothing until the shell installs a client.
    pub(crate) presence: presence::Presence,
    /// Audio sink capabilities reported by the platform shell (HDMI EDID / AudioManager). Device-local, never synced.
    pub(crate) audio_capabilities: RwLock<Option<AudioChainCapabilities>>,
}

impl AppCore {
    /// Open (or create) the database in `data_dir`, load installed providers
    /// and start the player-event pump. `make_player` receives the sink the
    /// platform player must report events to.
    pub async fn start(data_dir: &Path, make_player: impl FnOnce(EventSink) -> Arc<dyn Player>) -> AppResult<Arc<Self>> {
        std::fs::create_dir_all(data_dir)
            .map_err(|e| AppError::new(ErrorCode::Storage, format!("can't create {}: {e}", data_dir.display())))?;
        let store = Store::open(&data_dir.join("nimbus.db"))?;
        Self::with_store(store, data_dir.to_path_buf(), make_player).await
    }

    /// In-memory database, for tests. Each gets a data folder of its own (created when first used), so that two
    /// "devices" don't share files.
    pub async fn start_in_memory(make_player: impl FnOnce(EventSink) -> Arc<dyn Player>) -> AppResult<Arc<Self>> {
        let data_dir = std::env::temp_dir().join(format!("nimbus-test-{}", uuid::Uuid::new_v4()));
        Self::with_store(Store::open_in_memory()?, data_dir, make_player).await
    }

    async fn with_store(store: Store, data_dir: PathBuf, make_player: impl FnOnce(EventSink) -> Arc<dyn Player>) -> AppResult<Arc<Self>> {
        let network: NetworkSettings = store.get_pref(settings::NETWORK_KEY)?.unwrap_or_default();
        let torrent_bind: TorrentBindConfig = store.get_pref(settings::TORRENT_BIND_KEY)?.unwrap_or_default();
        let remember_delay = Settings::load(&store)?.is_some_and(|s| s.remember_subtitle_delay);
        let policy = NetworkPolicy::from_strings(&network.approved_hosts).0.shared();
        let http = SafeHttpClient::new(policy.clone());

        let (tx, rx) = mpsc::unbounded_channel::<(u64, PlayerEvent)>();
        let sink: EventSink = Arc::new(move |session, e| {
            let _ = tx.send((session, e));
        });
        let player = make_player(sink);
        let (events, _) = broadcast::channel(256);

        let core = Arc::new(Self {
            store: Arc::new(Mutex::new(store)),
            profile: RwLock::new(profiles::ActiveProfile::default()),
            settings_cache: RwLock::new(None),
            settings_version: Default::default(),
            profile_chosen: std::sync::atomic::AtomicBool::new(false),
            pin_guard: Mutex::new(profiles::PinGuard::default()),
            policy,
            http,
            artwork: Arc::new(artwork::ArtworkStore::default()),
            prefetch: Arc::new(prefetch::Prefetcher::default()),
            providers: Arc::new(RwLock::new(Vec::new())),
            profile_stores: Default::default(),
            home_fetches: Default::default(),
            player,
            events,
            requests: Arc::new(health::RequestLog::default()),
            streams: Mutex::new(cache::Lru::new(playback::REMEMBERED_SOURCES)),
            last_source_note: Mutex::new(None),
            session_volume: Mutex::new(None),
            streams_view: Mutex::new(cache::Lru::new(playback::REMEMBERED_SOURCE_LISTS)),
            streams_locks: Mutex::new(HashMap::new()),
            torrent: RwLock::new(None),
            torrent_factory: RwLock::new(None),
            torrent_start: tokio::sync::Mutex::new(()),
            torrent_start_error: RwLock::new(None),
            vpn: Default::default(),
            vpn_wake: Default::default(),
            vpn_tick_lock: Default::default(),
            torrent_bind: RwLock::new(torrent_bind),
            stream_proxy: tokio::sync::Mutex::new(None),
            stream_proxy_ref: RwLock::new(None),
            active_proxy_session: Mutex::new(None),
            active_subtitle_proxy_sessions: Mutex::new(Vec::new()),
            play_lock: tokio::sync::Mutex::new(()),
            play_generation: tokio::sync::watch::Sender::new(0),
            player_session: std::sync::atomic::AtomicU64::new(0),
            subtitle_load: Mutex::new(None),
            recovery_lock: tokio::sync::Mutex::new(()),
            online: tokio::sync::watch::Sender::new(true),
            network_changes: std::sync::atomic::AtomicU64::new(0),
            trouble: Mutex::new(Trouble::idle()),
            auto_switch: Mutex::new(AutoSwitch::default()),
            speed: Mutex::new(SpeedTracker::default()),
            details: Arc::new(Mutex::new(cache::Lru::new(catalog::REMEMBERED_DETAILS))),
            alternate_ids: Arc::new(Mutex::new(cache::Lru::new(2048))),
            now_playing: Mutex::new(None),
            remember_sub_delay: std::sync::atomic::AtomicBool::new(remember_delay),
            sub_delay_lang: Mutex::new(None),
            compat_watch: Mutex::new(compat::Watch::default()),
            data_dir,
            sync: Mutex::new(Default::default()),
            sync_wake: tokio::sync::Notify::new(),
            sync_signed_in: tokio::sync::watch::Sender::new(false),
            sync_token_lock: tokio::sync::Mutex::new(()),
            sync_cycle_lock: tokio::sync::Mutex::new(()),
            vault: Mutex::new(Default::default()),
            connect: Mutex::new(Default::default()),
            presence: presence::Presence::default(),
            audio_capabilities: RwLock::new(None),
        });
        core.reload_providers()?;
        core.init_profiles();
        core.clear_subtitle_imports();
        core.clear_addon_subtitles();
        playback::spawn_event_pump(core.clone(), rx);
        core.spawn_vpn_watch();
        core.spawn_cache_cleanup(CACHE_CLEANUP_DELAY);
        Ok(core)
    }

    /// Drop cached catalogs and details nobody has asked for in a long while (they are kept past their expiry to have
    /// something to show offline). Not right at the start, which is busy enough, then once a day: a TV may never restart.
    fn spawn_cache_cleanup(self: &Arc<Self>, mut wait: Duration) {
        let core = Arc::downgrade(self);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(wait).await;
                let Some(core) = core.upgrade() else { return };
                match core.db(|s| s.cache_prune(chrono::Duration::days(CACHE_KEEP_DAYS))).await {
                    Ok(n) => tracing::debug!("removed {n} old cache entries"),
                    Err(e) => tracing::warn!("couldn't clean up the cache: {e}"),
                }
                wait = Duration::from_secs(24 * 3600);
            }
        });
    }

    pub fn subscribe(&self) -> broadcast::Receiver<AppEvent> {
        self.events.subscribe()
    }

    pub(crate) fn emit(&self, e: AppEvent) {
        // Add-ons, settings or the active profile changed: what was ranked and marked playable may differ now.
        if matches!(e, AppEvent::ProvidersChanged | AppEvent::SettingsChanged | AppEvent::ProfileChanged) {
            self.clear_streams_view();
        }
        let _ = self.events.send(e);
    }

    /// Let torrent sources play through `backend`.
    pub fn set_torrent_backend(&self, backend: Arc<dyn TorrentBackend>) {
        *self.torrent_start_error.write() = None;
        {
            let mut t = self.torrent.write();
            *t = Some(backend);
        }
        self.clear_streams_view(); // torrent sources were ranked as unplayable until now
        self.vpn_wake.notify_one();
    }

    /// Offer a way to start the torrent engine on demand. Nothing starts until a torrent source is listed or played
    /// with torrents turned on; turning them off later does not stop an engine that is already running.
    pub fn set_torrent_factory(&self, factory: TorrentFactory) {
        {
            let mut f = self.torrent_factory.write();
            *f = Some(factory);
        }
        self.clear_streams_view(); // a list made before this may have marked torrent sources unplayable
    }

    async fn probe_backend_adapter(backend: Arc<dyn TorrentBackend>) -> AdapterHealth {
        tokio::task::spawn_blocking(move || backend.check_bound_adapter()).await.unwrap_or(AdapterHealth::Healthy)
    }

    /// Start the engine now if there is a factory and it isn't running yet. If an engine is already running
    /// and its bound network adapter changed (e.g. after a VPN reconnect), cleanly shut down the stale
    /// engine and restart it on the fresh adapter. If the bound adapter is disconnected, shut down the
    /// stale engine and fail closed.
    pub(crate) async fn ensure_torrent(&self) {
        if let Some(backend) = self.torrent_backend()
            && matches!(Self::probe_backend_adapter(backend).await, AdapterHealth::Healthy | AdapterHealth::Unknown)
        {
            return;
        }
        let factory = self.torrent_factory.read().clone();
        let _one_at_a_time = self.torrent_start.lock().await;
        if let Some(current) = self.torrent_backend() {
            match Self::probe_backend_adapter(current.clone()).await {
                AdapterHealth::Healthy | AdapterHealth::Unknown => return,
                AdapterHealth::Disconnected { adapter } => {
                    tracing::warn!(adapter = %adapter, "bound network adapter disconnected; shutting down stale torrent engine");
                    self.lose_engine(current).await;
                    *self.torrent_start_error.write() =
                        Some(format!("Bound network adapter '{adapter}' is disconnected — torrents are blocked until it reconnects"));
                    return;
                }
                AdapterHealth::Changed { adapter } => {
                    tracing::info!(adapter = %adapter, "bound adapter changed after reconnect; restarting torrent engine");
                    self.lose_engine(current).await;
                    *self.torrent_start_error.write() = None;
                }
            }
        }
        let Some(factory) = factory else { return };
        if let Some(reason) = self.torrent_bind_block() {
            tracing::warn!("torrent engine not started: {reason}");
            *self.torrent_start_error.write() = Some(reason);
            return;
        }
        let started = std::time::Instant::now();
        match factory().await {
            Ok(backend) => {
                tracing::info!(ms = started.elapsed().as_millis() as u64, "torrent engine started on first use");
                self.set_torrent_backend(backend);
            }
            Err(e) => {
                tracing::warn!("torrent streaming unavailable: {e}");
                *self.torrent_start_error.write() = Some(e);
            }
        }
    }

    /// Cleanly shut down the running torrent engine (if initialized) and clear any cached startup error so the
    /// next torrent lookup or playback lazily starts a fresh engine with the latest network adapter configuration.
    pub async fn reset_torrent_engine(&self) {
        // Lock order: `play_lock` (taken by `stop`) is always outer to `torrent_start`.
        let playing_torrent = self.now_playing.lock().as_ref().is_some_and(|n| n.cast.torrent);
        if playing_torrent {
            let _ = self.stop().await;
        }
        let _one_at_a_time = self.torrent_start.lock().await;
        *self.torrent_start_error.write() = None;
        self.forget_vpn_loss();
        let old = self.torrent.write().take();
        if let Some(backend) = old {
            tracing::info!("shutting down torrent engine to apply updated network binding");
            backend.shutdown().await;
        }
        self.clear_streams_view();
    }

    /// If the running torrent engine's bound adapter has changed or disconnected (or a prior startup
    /// error is cached), cleanly reset the engine so the next playback starts fresh immediately.
    /// Returns `true` if a reset was performed.
    pub async fn reset_torrent_engine_if_stale(&self) -> bool {
        // Already waiting for the adapter: the watcher brings the engine back, and a reset would forget what to resume.
        if self.vpn_is_lost() {
            self.vpn_wake.notify_one();
            return false;
        }
        let stale = match self.torrent_backend() {
            Some(backend) => match Self::probe_backend_adapter(backend.clone()).await {
                AdapterHealth::Healthy | AdapterHealth::Unknown => false,
                AdapterHealth::Changed { adapter } => {
                    tracing::info!(adapter = %adapter, "bound adapter changed on refresh; resetting stale torrent engine");
                    true
                }
                AdapterHealth::Disconnected { adapter } => {
                    tracing::info!(adapter = %adapter, "bound adapter disconnected on refresh; resetting stale torrent engine");
                    true
                }
            },
            None => self.torrent_start_error().is_some(),
        };
        if stale {
            if let Some(backend) = self.torrent_backend()
                && self.effective_torrent_bind_device().is_some()
            {
                let _starting = self.torrent_start.lock().await;
                self.lose_engine(backend).await;
                return true;
            }
            self.reset_torrent_engine().await;
            return true;
        }
        false
    }

    pub(crate) fn torrent_start_error(&self) -> Option<String> {
        self.torrent_start_error.read().clone()
    }

    pub(crate) fn torrent_backend(&self) -> Option<Arc<dyn TorrentBackend>> {
        self.torrent.read().clone()
    }

    /// Whether torrent streaming is available in this build (either already running or lazily startable via factory).
    pub(crate) fn torrent_active(&self) -> bool {
        self.torrent_backend().is_some() || self.torrent_factory.read().is_some()
    }

    /// Stop streaming and delete the torrent's data (a no-op without an engine).
    pub(crate) async fn close_torrent(&self) {
        if let Some(b) = self.torrent_backend() {
            b.close().await;
        }
    }

    /// Lazily start the loopback HTTP/HLS policy proxy and return a handle to it.
    pub(crate) async fn ensure_stream_proxy(&self) -> AppResult<Arc<nimbus_security::StreamProxy>> {
        if let Some(p) = self.stream_proxy_ref.read().clone() {
            return Ok(p);
        }
        let mut slot = self.stream_proxy.lock().await;
        if let Some(p) = slot.as_ref() {
            return Ok(p.clone());
        }
        let proxy = nimbus_security::StreamProxy::start(self.http.clone())
            .await
            .map_err(|e| AppError::new(ErrorCode::Player, format!("Couldn't start stream proxy: {e}")))?;
        *self.stream_proxy_ref.write() = Some(proxy.clone());
        *slot = Some(proxy.clone());
        Ok(proxy)
    }

    pub(crate) fn stream_proxy(&self) -> Option<Arc<nimbus_security::StreamProxy>> {
        self.stream_proxy_ref.read().clone()
    }

    pub(crate) fn proxy_bytes_per_sec(&self) -> Option<u64> {
        let session_id = (*self.active_proxy_session.lock())?;
        let proxy = self.stream_proxy()?;
        Some(proxy.session_bytes_per_sec(session_id))
    }

    pub(crate) fn revoke_proxy_session(&self, session_id: u64) {
        if let Some(proxy) = self.stream_proxy() {
            proxy.revoke(session_id);
        }
    }

    pub(crate) fn replace_active_proxy_sessions(&self, next: Option<u64>, next_subtitles: Vec<u64>) {
        let prev = {
            let mut slot = self.active_proxy_session.lock();
            std::mem::replace(&mut *slot, next)
        };
        let prev_subs = {
            let mut slot = self.active_subtitle_proxy_sessions.lock();
            std::mem::replace(&mut *slot, next_subtitles)
        };
        if let Some(id) = prev
            && Some(id) != next
        {
            self.revoke_proxy_session(id);
        }
        for id in prev_subs {
            self.revoke_proxy_session(id);
        }
    }

    pub(crate) fn revoke_active_proxy(&self) {
        self.replace_active_proxy_sessions(None, Vec::new());
    }

    pub(crate) fn clear_streams_view(&self) {
        self.streams_view.lock().clear();
    }

    /// Update the connected audio sink's reported capabilities for sink-aware stream ranking.
    /// Clears cached source rankings when the capabilities change.
    pub fn set_audio_capabilities(&self, caps: AudioChainCapabilities) {
        let caps = caps.clamped();
        let changed = {
            let mut slot = self.audio_capabilities.write();
            let prev = *slot;
            *slot = Some(caps);
            prev != Some(caps)
        };
        if changed {
            tracing::debug!(?caps, "updated audio chain capabilities");
            self.clear_streams_view();
        }
    }

    /// Last reported audio sink capabilities from the platform shell, if any.
    pub fn audio_capabilities(&self) -> Option<AudioChainCapabilities> {
        *self.audio_capabilities.read()
    }

    /// Run a closure against the main database on the blocking pool (add-ons, caches, sync, device-wide settings).
    pub(crate) async fn db<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T, nimbus_local_store::StoreError> + Send + 'static,
    ) -> AppResult<T> {
        Self::run_on(self.store.clone(), f).await
    }

    /// Run a closure against the active profile's database: its saved titles, history and settings. For the
    /// default profile that is the main database.
    pub(crate) async fn pdb<T: Send + 'static>(
        &self,
        f: impl FnOnce(&mut Store) -> Result<T, nimbus_local_store::StoreError> + Send + 'static,
    ) -> AppResult<T> {
        Self::run_on(self.profile_store(), f).await
    }

    async fn run_on<T: Send + 'static>(
        store: Arc<Mutex<Store>>,
        f: impl FnOnce(&mut Store) -> Result<T, nimbus_local_store::StoreError> + Send + 'static,
    ) -> AppResult<T> {
        tokio::task::spawn_blocking(move || {
            let mut s = store.lock();
            f(&mut s).map_err(AppError::from)
        })
        .await
        .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
    }

    /// Record cross-ID equivalences bidirectionally so `AppCore::streams` can query every capable provider.
    pub(crate) fn record_alternate_ids(&self, primary: &MediaId, alts: &[MediaId]) {
        if alts.is_empty() {
            return;
        }
        let mut all = Vec::with_capacity(alts.len() + 1);
        all.push(primary.clone());
        for a in alts {
            if !all.contains(a) {
                all.push(a.clone());
            }
        }
        if all.len() < 2 {
            return;
        }
        let mut map = self.alternate_ids.lock();
        for id in &all {
            let mut merged = map.get(id).cloned().unwrap_or_default();
            for other in &all {
                if other != id && !merged.contains(other) && merged.len() < 16 {
                    merged.push(other.clone());
                }
            }
            map.insert(id.clone(), merged);
        }
    }

    /// Return all known alternate IDs for `id` (excluding `id` itself).
    pub(crate) fn known_alternate_ids(&self, id: &MediaId) -> Vec<MediaId> {
        let mut out = self.alternate_ids.lock().get(id).cloned().unwrap_or_default();
        if let Some(d) = self.details.lock().get(id) {
            for a in &d.alternate_ids {
                if a != id && !out.contains(a) {
                    out.push(a.clone());
                }
            }
        }
        out
    }

    pub(crate) fn enabled_providers(&self) -> Vec<Arc<dyn MediaProvider>> {
        self.providers.read().iter().filter(|i| i.usable()).map(|i| i.provider.clone()).collect()
    }

    pub async fn status(&self) -> AppResult<AppStatus> {
        let (device_id, outbox_pending) = self.db(|s| Ok((s.device_id()?, s.outbox_len()?))).await?;
        Ok(AppStatus {
            version: VERSION.into(),
            data_dir: self.data_dir.display().to_string(),
            device_id,
            outbox_pending,
            torrent_available: self.torrent_active(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cache_entries_go_a_month_after_they_expired() {
        let core = profiles::tests::core().await;
        for (key, days) in [("old", -31), ("expired", -1), ("fresh", 1)] {
            core.db(move |s| s.cache_put(key, "{}", chrono::Duration::days(days))).await.unwrap();
        }
        core.spawn_cache_cleanup(Duration::ZERO);
        let has = |key: &'static str| {
            let core = core.clone();
            async move { core.db(move |s| s.cache_get_stale(key)).await.unwrap().is_some() }
        };
        for _ in 0..200 {
            if !has("old").await {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!has("old").await);
        assert!(has("expired").await && has("fresh").await, "still there to show offline");
    }
}
