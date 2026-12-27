//! Typed commands. Arguments are deserialized into domain types (MediaId,
//! MediaType, …), so malformed input is rejected before it reaches the core.
//! Sources are referred to by id; the frontend never hands a URL to the player.

use crate::Engine;
use nimbus_application::*;
use nimbus_domain::{MediaId, MediaType, PlayableRef};
use nimbus_provider_api::CatalogPage;
use std::sync::Arc;
use tauri::{Manager, State};

type Core<'a> = State<'a, Arc<AppCore>>;
type KioskLock<'a> = State<'a, crate::kiosk::KioskLockState>;
type R<T> = Result<T, AppError>;

/// Run work that can block (a call into libmpv, which waits while mpv is busy opening a slow stream; a Windows display
/// query) on the blocking pool. A command that isn't `async` runs on the main thread, which also runs the window, so
/// blocking work there freezes the whole app until it returns.
async fn off_main_thread<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> R<T> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| AppError::new(ErrorCode::Player, e.to_string()))
}

#[tauri::command]
pub async fn app_status(core: Core<'_>) -> R<AppStatus> {
    core.status().await
}

/// Why Nimbus couldn't start, if it couldn't. The page asks this before anything else: without a core, only the
/// `startup_…` commands work.
#[tauri::command]
pub fn startup_failure(app: tauri::AppHandle) -> Option<StartupFailure> {
    app.try_state::<crate::FailedStart>().map(|f| f.failure.clone())
}

#[tauri::command]
pub async fn startup_open_data_folder(app: tauri::AppHandle) -> R<()> {
    let folder = failed_start(&app)?.data_dir;
    off_main_thread(move || open::that_detached(&folder))
        .await?
        .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't open it: {e}")))
}

/// Move a database that can't be used out of the way, after the user chose to. The next start makes a new one.
#[tauri::command]
pub async fn startup_set_database_aside(app: tauri::AppHandle) -> R<String> {
    let start = failed_start(&app)?;
    if start.failure.problem == StartupProblem::Other {
        return Err(AppError::invalid("The database may be fine. Try starting Nimbus again"));
    }
    let moved = off_main_thread(move || set_database_aside(&start.data_dir)).await??;
    tracing::warn!("the database was set aside as {} at the user's request", moved.display());
    Ok(moved.display().to_string())
}

fn failed_start(app: &tauri::AppHandle) -> R<crate::FailedStart> {
    app.try_state::<crate::FailedStart>().map(|f| f.inner().clone()).ok_or_else(|| AppError::invalid("Nimbus started normally"))
}

/// Drain any `stremio://` deep-link URLs captured during cold start and mark the frontend ready
/// to receive live `nimbus://deep-link` events directly.
#[tauri::command]
pub fn deep_link_take_pending(pending: State<'_, crate::PendingDeepLinks>) -> Vec<String> {
    pending.take_and_mark_ready()
}

/// How this copy of Nimbus was installed, which decides how it can be updated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallInfo {
    /// `installer`, `portable`, `appimage`, `deb`, `rpm`, `flatpak`, `arch`, `package`, `nimbusOs` or `other`.
    kind: &'static str,
    /// The app can download and install a new version itself (the signed updater).
    can_self_update: bool,
}

#[tauri::command]
pub async fn start_cast_discovery(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::casting::CastState>,
) -> Result<(), crate::casting::CastError> {
    crate::casting::commands::start_cast_discovery(app, state).await
}

#[tauri::command]
pub async fn stop_cast_discovery(state: tauri::State<'_, crate::casting::CastState>) -> Result<(), crate::casting::CastError> {
    crate::casting::commands::stop_cast_discovery(state).await
}

#[tauri::command]
pub async fn get_cast_devices(
    state: tauri::State<'_, crate::casting::CastState>,
) -> Result<Vec<crate::casting::CastDevice>, crate::casting::CastError> {
    crate::casting::commands::get_cast_devices(state).await
}

#[tauri::command]
pub async fn cast_load_media(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::casting::CastState>,
    core: Core<'_>,
    device_id: String,
    request: crate::casting::CastMediaRequest,
) -> Result<(), crate::casting::CastError> {
    crate::casting::commands::cast_load_media(app, state, &core, device_id, request).await
}

#[tauri::command]
pub async fn cast_play(state: tauri::State<'_, crate::casting::CastState>) -> Result<(), crate::casting::CastError> {
    crate::casting::commands::cast_play(state).await
}

#[tauri::command]
pub async fn cast_pause(state: tauri::State<'_, crate::casting::CastState>) -> Result<(), crate::casting::CastError> {
    crate::casting::commands::cast_pause(state).await
}

#[tauri::command]
pub async fn cast_seek(
    app: tauri::AppHandle,
    state: tauri::State<'_, crate::casting::CastState>,
    core: Core<'_>,
    position_secs: f64,
) -> Result<(), crate::casting::CastError> {
    crate::casting::commands::cast_seek(app, state, &core, position_secs).await
}

#[tauri::command]
pub async fn cast_set_volume(
    state: tauri::State<'_, crate::casting::CastState>,
    level: f32,
    muted: bool,
) -> Result<(), crate::casting::CastError> {
    crate::casting::commands::cast_set_volume(state, level, muted).await
}

#[tauri::command]
pub async fn cast_stop(state: tauri::State<'_, crate::casting::CastState>) -> Result<(), crate::casting::CastError> {
    crate::casting::commands::cast_stop(state).await
}

#[tauri::command]
pub fn install_info() -> InstallInfo {
    if crate::kiosk::is_env_enabled() {
        return InstallInfo { kind: "nimbusOs", can_self_update: false };
    }
    detect_install()
}

#[cfg(windows)]
fn detect_install() -> InstallInfo {
    if crate::portable_data_dir().is_some() {
        InstallInfo { kind: "portable", can_self_update: false }
    } else {
        InstallInfo { kind: "installer", can_self_update: true }
    }
}

/// Pure Linux install classifier so Flatpak/AppImage/deb/rpm/Arch rules can be unit-tested on any host.
#[cfg(any(target_os = "linux", test))]
fn classify_linux_install(
    kiosk_env: bool,
    flatpak: bool,
    appimage_env: bool,
    bundle: Option<tauri::utils::config::BundleType>,
    arch_release: bool,
) -> InstallInfo {
    use tauri::utils::config::BundleType;

    if kiosk_env {
        return InstallInfo { kind: "nimbusOs", can_self_update: false };
    }
    // Check Flatpak before `bundle_type()` because Nimbus's Flatpak repackages the `.deb` binary.
    if flatpak {
        return InstallInfo { kind: "flatpak", can_self_update: false };
    }
    if appimage_env {
        return InstallInfo { kind: "appimage", can_self_update: true };
    }
    match bundle {
        Some(BundleType::AppImage) => InstallInfo { kind: "appimage", can_self_update: true },
        Some(BundleType::Deb) => InstallInfo { kind: "deb", can_self_update: true },
        Some(BundleType::Rpm) => InstallInfo { kind: "rpm", can_self_update: true },
        _ if arch_release => InstallInfo { kind: "arch", can_self_update: false },
        _ => InstallInfo { kind: "package", can_self_update: false },
    }
}

/// The AppImage runtime sets `APPIMAGE`; Flatpak sets `FLATPAK_ID` and puts a marker file in the sandbox.
/// Tauri's updater (2.10+) supports self-updates for AppImage, `.deb`, and `.rpm`. Arch (`--no-bundle`)
/// and Flatpak cannot self-update and only show a notice. In Nimbus OS kiosk mode (`NIMBUS_KIOSK=1`),
/// updates come solely from signed RAUC A/B system images, never in-app self-updates.
#[cfg(target_os = "linux")]
fn detect_install() -> InstallInfo {
    classify_linux_install(
        crate::kiosk::is_env_enabled(),
        std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists(),
        std::env::var_os("APPIMAGE").is_some(),
        tauri::utils::platform::bundle_type(),
        std::path::Path::new("/etc/arch-release").exists(),
    )
}

#[cfg(not(any(windows, target_os = "linux")))]
fn detect_install() -> InstallInfo {
    InstallInfo { kind: "other", can_self_update: false }
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineStatus {
    available: bool,
    detail: String,
    /// Video is drawn inside the app window (the UI overlays it).
    embedded: bool,
}

/// The first call loads libmpv, which takes a moment.
#[tauri::command]
pub async fn player_engine(engine: State<'_, Engine>) -> R<EngineStatus> {
    let player = engine.0.clone();
    off_main_thread(move || {
        let embedded = player.is_embedded();
        match player.probe() {
            Ok(detail) => EngineStatus { available: true, detail, embedded },
            Err(detail) => EngineStatus { available: false, detail, embedded: false },
        }
    })
    .await
}

/// Whether the screen can show HDR and Windows has it switched on, so Settings can warn when "HDR output" would
/// only wash the picture out. `None` when this can't be told (not Windows, or Windows didn't say).
#[tauri::command]
pub async fn display_hdr() -> R<Option<nimbus_playback_mpv::display::DisplayHdr>> {
    off_main_thread(nimbus_playback_mpv::display::display_hdr).await
}

fn resolve_fullscreen_target(kiosk_enabled: bool, requested: Option<bool>, current: bool) -> bool {
    if kiosk_enabled {
        return true;
    }
    requested.unwrap_or(!current)
}

/// Enter or leave fullscreen; returns the new state.
/// When `NIMBUS_KIOSK=1`, un-fullscreen requests are ignored so the appliance stays borderless fullscreen.
#[tauri::command]
pub async fn window_fullscreen(
    window: tauri::WebviewWindow,
    engine: State<'_, Engine>,
    fullscreen: Option<bool>,
) -> Result<bool, AppError> {
    let err = |e: tauri::Error| AppError::new(ErrorCode::Invalid, e.to_string());
    let kiosk = crate::kiosk::is_env_enabled();
    let current = if kiosk { true } else { window.is_fullscreen().map_err(err)? };
    let target = resolve_fullscreen_target(kiosk, fullscreen, current);
    window.set_fullscreen(target).map_err(err)?;
    let player = engine.0.clone();
    // Run refresh-rate reconciliation off the UI / async worker thread.
    tauri::async_runtime::spawn_blocking(move || player.set_fullscreen(target));
    Ok(target)
}

#[tauri::command]
pub async fn settings_get(core: Core<'_>) -> R<Settings> {
    core.settings().await
}

#[tauri::command]
pub async fn settings_set(core: Core<'_>, engine: State<'_, Engine>, settings: Settings) -> R<Settings> {
    let s = core.set_settings(settings).await?;
    engine.0.set_hardware_decoding(s.hardware_decoding);
    let player = engine.0.clone();
    let match_fps = s.match_frame_rate;
    tauri::async_runtime::spawn_blocking(move || player.set_match_frame_rate(match_fps));
    Ok(s)
}

#[tauri::command]
pub async fn network_get(core: Core<'_>) -> R<NetworkSettings> {
    core.network_settings().await
}

#[tauri::command]
pub async fn network_set_hosts(core: Core<'_>, lock: KioskLock<'_>, hosts: Vec<String>) -> R<NetworkSettings> {
    lock.require_unlocked(&core).await?;
    core.set_approved_hosts(hosts).await
}

#[tauri::command]
pub async fn network_approve_host(core: Core<'_>, lock: KioskLock<'_>, host: String) -> R<NetworkSettings> {
    lock.require_unlocked(&core).await?;
    core.approve_host(&host).await
}

/// Active local network adapters on this computer, for Settings → Torrents VPN pinning.
/// Also clears any stale torrent engine whose bound adapter changed or disconnected.
#[tauri::command]
pub async fn network_adapters_list(core: Core<'_>) -> R<Vec<crate::net_adapters::NetworkAdapter>> {
    let adapters = off_main_thread(crate::net_adapters::list_adapters).await?.map_err(|e| AppError::new(ErrorCode::Network, e))?;
    core.reset_torrent_engine_if_stale().await;
    Ok(adapters)
}

/// Current local per-device torrent network adapter binding setting and env-var override status.
#[tauri::command]
pub async fn torrent_bind_get(core: Core<'_>) -> R<TorrentBindStatus> {
    core.torrent_bind_status().await
}

/// Update local per-device torrent adapter binding and cleanly reset any running torrent engine.
#[tauri::command]
pub async fn torrent_bind_set(core: Core<'_>, enabled: bool, adapter: Option<String>) -> R<TorrentBindStatus> {
    core.set_torrent_bind(enabled, adapter).await
}

#[tauri::command]
pub async fn providers_list(core: Core<'_>) -> R<Vec<ProviderInfo>> {
    Ok(core.list_providers())
}

#[tauri::command]
pub async fn provider_preview(core: Core<'_>, url: String) -> R<ProviderPreview> {
    core.preview_provider(&url).await
}

#[tauri::command]
pub async fn provider_install(core: Core<'_>, lock: KioskLock<'_>, url: String) -> R<ProviderInfo> {
    lock.require_unlocked(&core).await?;
    core.install_provider(&url).await
}

#[tauri::command]
pub async fn provider_test_jellyfin(core: Core<'_>, credentials: JellyfinCredentials) -> R<ProviderPreview> {
    core.provider_test_jellyfin(credentials).await
}

#[tauri::command]
pub async fn provider_add_jellyfin(core: Core<'_>, lock: KioskLock<'_>, credentials: JellyfinCredentials) -> R<ProviderInfo> {
    lock.require_unlocked(&core).await?;
    core.provider_add_jellyfin(credentials).await
}

#[tauri::command]
pub async fn provider_remove(core: Core<'_>, lock: KioskLock<'_>, id: String) -> R<()> {
    lock.require_unlocked(&core).await?;
    core.remove_provider(&id).await
}

#[tauri::command]
pub async fn provider_set_enabled(core: Core<'_>, lock: KioskLock<'_>, id: String, enabled: bool) -> R<()> {
    lock.require_unlocked(&core).await?;
    core.set_provider_enabled(&id, enabled).await
}

#[tauri::command]
pub async fn provider_move(core: Core<'_>, lock: KioskLock<'_>, id: String, up: bool) -> R<()> {
    lock.require_unlocked(&core).await?;
    core.move_provider(&id, up).await
}

#[tauri::command]
pub async fn provider_refresh(core: Core<'_>, lock: KioskLock<'_>, id: String) -> R<ProviderInfo> {
    lock.require_unlocked(&core).await?;
    core.refresh_provider(&id).await
}

#[tauri::command]
pub async fn home(core: Core<'_>) -> R<HomeView> {
    core.home().await
}

#[tauri::command]
pub fn discover_catalogs(core: Core<'_>) -> Vec<DiscoverCatalog> {
    core.discover_catalogs()
}

#[tauri::command]
pub async fn catalog_page(core: Core<'_>, query: CatalogQuery) -> R<CatalogPage> {
    core.catalog_page(query).await
}

#[tauri::command]
pub async fn search(core: Core<'_>, query: String) -> R<Vec<SearchGroup>> {
    core.search(&query).await
}

#[tauri::command]
pub async fn details(core: Core<'_>, media_type: MediaType, id: MediaId, provider_hint: Option<String>) -> R<DetailsView> {
    core.details(media_type, &id, provider_hint.as_deref()).await
}

#[tauri::command]
pub async fn streams(core: Core<'_>, target: PlayableRef) -> R<StreamsView> {
    core.streams(target).await
}

#[tauri::command]
pub async fn play(core: Core<'_>, stream_id: String, from_start: bool, start_ms: Option<i64>) -> R<PlayerView> {
    core.play_from(&stream_id, from_start, start_ms).await
}

#[tauri::command]
pub fn player_cast_target(core: Core<'_>) -> R<nimbus_application::CastTarget> {
    core.cast_target()
}

#[tauri::command]
pub fn player_state(core: Core<'_>) -> PlayerView {
    core.player_view()
}

#[tauri::command]
pub async fn player_pause(core: Core<'_>) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.pause()).await?
}

#[tauri::command]
pub async fn player_resume(core: Core<'_>) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.resume_playback()).await?
}

#[tauri::command]
pub async fn player_seek(core: Core<'_>, position_ms: i64) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.seek(position_ms)).await?
}

#[tauri::command]
pub async fn player_seek_by(core: Core<'_>, delta_ms: i64) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.seek_by(delta_ms)).await?
}

#[tauri::command]
pub async fn player_play_episode(core: Core<'_>, video_id: Option<String>) -> R<nimbus_application::views::EpisodeStart> {
    core.play_episode(video_id).await
}

#[tauri::command]
pub async fn player_prefetch_next(core: Core<'_>) -> R<()> {
    core.prefetch_next_episode().await;
    Ok(())
}

#[tauri::command]
pub async fn player_audio(core: Core<'_>, track_id: i64) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.select_audio_track(track_id)).await?
}

#[tauri::command]
pub async fn player_subtitle(core: Core<'_>, track_id: Option<i64>) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.select_subtitle_track(track_id)).await?
}

#[tauri::command]
pub async fn player_sub_delay(core: Core<'_>, delay_ms: i64) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.set_subtitle_delay(delay_ms)).await?
}

#[tauri::command]
pub async fn player_volume(core: Core<'_>, volume: f64) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.set_volume(volume)).await?
}

#[tauri::command]
pub async fn player_mute(core: Core<'_>, muted: bool) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.set_muted(muted)).await?
}

#[tauri::command]
pub async fn player_stop(core: Core<'_>) -> R<()> {
    core.stop().await
}

#[tauri::command]
pub async fn library(core: Core<'_>) -> R<LibraryView> {
    core.library().await
}

#[tauri::command]
pub async fn favorite_set(core: Core<'_>, media_type: MediaType, id: MediaId, favorite: bool) -> R<bool> {
    core.set_favorite(media_type, &id, favorite).await
}

#[tauri::command]
pub async fn continue_hide(core: Core<'_>, id: MediaId) -> R<()> {
    core.hide_from_continue_watching(&id).await
}

#[tauri::command]
pub async fn watched_set(core: Core<'_>, media_type: MediaType, id: MediaId, video_id: Option<String>, watched: bool) -> R<()> {
    core.set_watched(media_type, &id, video_id, watched).await
}

/// Correct where a title (or one episode) was left; the length comes from what is already saved.
#[tauri::command]
pub async fn progress_set_position(
    core: Core<'_>,
    media_type: MediaType,
    id: MediaId,
    video_id: Option<String>,
    position_ms: i64,
) -> R<()> {
    core.set_position(media_type, &id, video_id, position_ms).await
}

#[tauri::command]
pub async fn history_remove(core: Core<'_>, media_type: MediaType, id: MediaId, video_id: Option<String>) -> R<()> {
    core.remove_from_history(media_type, &id, video_id).await
}

// ───────────────────────────── sync ─────────────────────────────

#[tauri::command]
pub async fn sync_status(core: Core<'_>) -> R<SyncStatusView> {
    core.sync_status().await
}

#[tauri::command]
pub async fn sync_set_server(core: Core<'_>, lock: KioskLock<'_>, url: String) -> R<SyncStatusView> {
    lock.require_unlocked(&core).await?;
    core.sync_set_server(&url).await
}

/// `browser` opens the identity provider in the system browser (the app
/// listens on a loopback port for the result); `device` returns a code to
/// approve on another device.
#[tauri::command]
pub async fn sync_sign_in(core: Core<'_>, lock: KioskLock<'_>, method: String) -> R<LoginView> {
    lock.require_unlocked(&core).await?;
    let view = core.inner().sync_sign_in(&method).await?;
    if let LoginView::Browser { url } = &view {
        // The URL comes from the identity provider's validated discovery document.
        // Asking the system to open a page can take a moment on Windows, so it stays off the async worker.
        let url = url.clone();
        match off_main_thread(move || open::that_detached(&url)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => tracing::warn!("couldn't open the browser: {e}"),
            Err(e) => tracing::warn!("couldn't open the browser: {}", e.message),
        }
    }
    Ok(view)
}

#[tauri::command]
pub async fn sync_cancel_sign_in(core: Core<'_>, lock: KioskLock<'_>) -> R<SyncStatusView> {
    lock.require_unlocked(&core).await?;
    core.sync_cancel_sign_in();
    core.sync_status().await
}

/// Open the page the current sign-in is waiting on. It takes no URL: the app opens only what the identity
/// provider's own discovery document gave it, and only while a sign-in is under way.
#[tauri::command]
pub async fn sync_open_login_page(core: Core<'_>) -> R<()> {
    let url = core.sync_login_url().ok_or_else(|| AppError::not_found("No sign-in is under way"))?;
    off_main_thread(move || open::that_detached(&url))
        .await?
        .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't open the browser: {e}")))
}

/// Play a link or magnet pasted into the command palette.
#[tauri::command]
pub async fn play_direct(core: Core<'_>, source: String) -> R<PlayerView> {
    core.play_direct(&source).await
}

/// What this profile searched for lately, newest first.
#[tauri::command]
pub async fn search_history(core: Core<'_>) -> R<Vec<String>> {
    core.search_history().await
}

#[tauri::command]
pub async fn search_history_add(core: Core<'_>, query: String) -> R<Vec<String>> {
    core.search_history_add(&query).await
}

/// Forget one search, or all of them without a `query`.
#[tauri::command]
pub async fn search_history_remove(core: Core<'_>, query: Option<String>) -> R<Vec<String>> {
    core.search_history_remove(query).await
}

/// First-class per-profile collections and star ratings (synced with LWW + tombstones).
#[tauri::command]
pub async fn collections_list(core: Core<'_>) -> R<Vec<CollectionView>> {
    core.collections_list().await
}

#[tauri::command]
pub async fn collection_create(core: Core<'_>, name: String) -> R<CollectionView> {
    core.collection_create(&name).await
}

#[tauri::command]
pub async fn collection_delete(core: Core<'_>, id: String) -> R<bool> {
    core.collection_delete(&id).await
}

#[tauri::command]
pub async fn collection_toggle_item(
    core: Core<'_>,
    collection_id: String,
    media_type: MediaType,
    id: MediaId,
    summary: Option<nimbus_domain::MediaSummary>,
) -> R<bool> {
    core.collection_toggle_item(&collection_id, media_type, &id, summary).await
}

#[tauri::command]
pub async fn ratings_list(core: Core<'_>) -> R<Vec<RatingView>> {
    core.ratings_list().await
}

#[tauri::command]
pub async fn rating_set(
    core: Core<'_>,
    media_type: MediaType,
    id: MediaId,
    stars: Option<u8>,
    summary: Option<nimbus_domain::MediaSummary>,
) -> R<()> {
    core.rating_set(media_type, &id, stars, summary).await
}

/// Zero-knowledge client-encrypted extension vault commands.
#[tauri::command]
pub async fn vault_status(core: Core<'_>) -> R<VaultStatusView> {
    core.vault_status().await
}

#[tauri::command]
pub fn vault_generate_pairing_key(core: Core<'_>) -> R<String> {
    core.vault_generate_pairing_key()
}

#[tauri::command]
pub async fn vault_enable(core: Core<'_>, lock: KioskLock<'_>, passphrase: String) -> R<VaultStatusView> {
    lock.require_unlocked(&core).await?;
    core.vault_enable(&passphrase).await
}

#[tauri::command]
pub async fn vault_unlock(core: Core<'_>, lock: KioskLock<'_>, passphrase: String) -> R<VaultStatusView> {
    lock.require_unlocked(&core).await?;
    core.vault_unlock(&passphrase).await
}

#[tauri::command]
pub async fn vault_disable(core: Core<'_>, lock: KioskLock<'_>) -> R<VaultStatusView> {
    lock.require_unlocked(&core).await?;
    core.vault_disable().await
}

#[tauri::command]
pub async fn vault_sync_now(core: Core<'_>, lock: KioskLock<'_>) -> R<VaultStatusView> {
    lock.require_unlocked(&core).await?;
    core.vault_sync_now().await
}

#[tauri::command]
pub async fn sync_now(core: Core<'_>) -> R<SyncStatusView> {
    core.sync_now().await
}

#[tauri::command]
pub async fn sync_sign_out(core: Core<'_>, lock: KioskLock<'_>) -> R<SyncStatusView> {
    lock.require_unlocked(&core).await?;
    core.sync_sign_out().await
}

#[tauri::command]
pub async fn sync_devices(core: Core<'_>) -> R<Vec<nimbus_sync_protocol::DeviceInfo>> {
    core.sync_devices().await
}

#[tauri::command]
pub async fn sync_revoke_device(core: Core<'_>, lock: KioskLock<'_>, id: String) -> R<()> {
    lock.require_unlocked(&core).await?;
    let id = id.parse().map_err(|_| AppError::invalid("bad device id"))?;
    core.sync_revoke_device(id).await
}

#[tauri::command]
pub async fn sync_delete_cloud_data(core: Core<'_>, lock: KioskLock<'_>) -> R<SyncStatusView> {
    lock.require_unlocked(&core).await?;
    core.sync_delete_cloud_data().await
}

// ───────────────────────────── diagnostics ─────────────────────────────

// ───────────────────────────── profiles ─────────────────────────────

#[tauri::command]
pub async fn profiles_list(core: Core<'_>) -> R<ProfilesView> {
    core.try_profiles_view_async().await
}

/// Switch profile (the PIN, if it has one). Each profile has its own settings, so the player's hardware-decoding
/// choice is re-applied.
#[tauri::command]
pub async fn profile_select(core: Core<'_>, engine: State<'_, Engine>, id: String, pin: Option<String>) -> R<ProfilesView> {
    let view = core.select_profile(&id, pin).await?;
    if let Ok(s) = core.settings().await {
        engine.0.set_hardware_decoding(s.hardware_decoding);
        let player = engine.0.clone();
        let match_fps = s.match_frame_rate;
        tauri::async_runtime::spawn_blocking(move || player.set_match_frame_rate(match_fps));
    }
    Ok(view)
}

#[tauri::command]
pub async fn profile_create(core: Core<'_>, name: String, color: Option<String>, pin: Option<String>) -> R<ProfileView> {
    core.create_profile(&name, color, pin).await
}

#[tauri::command]
pub async fn profile_update(core: Core<'_>, id: String, name: Option<String>, color: Option<String>) -> R<ProfileView> {
    core.update_profile(&id, name, color).await
}

#[tauri::command]
pub async fn profile_set_pin(core: Core<'_>, id: String, new_pin: Option<String>, current_pin: Option<String>) -> R<ProfileView> {
    core.set_profile_pin(&id, new_pin, current_pin).await
}

#[tauri::command]
pub async fn profile_delete(core: Core<'_>, id: String, pin: Option<String>) -> R<ProfilesView> {
    core.delete_profile(&id, pin).await
}

#[tauri::command]
pub async fn profile_ask_at_launch(core: Core<'_>, ask: bool) -> R<ProfilesView> {
    core.set_ask_at_launch(ask).await
}

/// The installed add-ons as backup text.
#[tauri::command]
pub async fn addons_backup(core: Core<'_>, lock: KioskLock<'_>) -> R<String> {
    lock.require_unlocked(&core).await?;
    Ok(core.addons_backup())
}

/// Read backup text back into its add-on links (an error says what is wrong with it).
#[tauri::command]
pub async fn addons_backup_parse(text: String) -> R<Vec<nimbus_application::BackupEntry>> {
    nimbus_application::parse_addons_backup(&text).map_err(AppError::invalid)
}

/// Codecs that have struggled on this device (software decoding, many dropped frames).
#[tauri::command]
pub async fn compat_list(core: Core<'_>) -> R<Vec<nimbus_application::CompatEntry>> {
    let core = core.inner().clone();
    off_main_thread(move || core.compat_entries()).await
}

/// Forget what was learned about a codec; returns what is left.
#[tauri::command]
pub async fn compat_forget(core: Core<'_>, codec: String) -> R<Vec<nimbus_application::CompatEntry>> {
    let core = core.inner().clone();
    off_main_thread(move || {
        core.forget_compat(&codec);
        core.compat_entries()
    })
    .await
}

/// Which expert video choices make sense on this computer (decoder APIs, renderers, graphics APIs).
#[tauri::command]
pub fn video_choices() -> VideoChoices {
    nimbus_application::video::video_choices()
}

/// Decoder, codec, resolution, bitrate and dropped frames, for the stats overlay.
#[tauri::command]
/// Asked for every second while the stats panel is open, and each call reads several properties from mpv.
pub async fn player_stats(core: Core<'_>) -> R<Option<nimbus_playback::PlaybackStats>> {
    let core = core.inner().clone();
    off_main_thread(move || core.playback_stats()).await
}

#[tauri::command]
pub async fn player_audio_delay(core: Core<'_>, delay_ms: i64) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.set_audio_delay(delay_ms)).await?
}

/// The audio outputs this computer offers, for Settings → Audio.
#[tauri::command]
pub async fn audio_devices(core: Core<'_>) -> R<Vec<nimbus_playback::AudioDevice>> {
    Ok(core.audio_devices().await)
}

/// Report the connected audio sink's decoded/bitstream capabilities for sink-aware ranking.
#[tauri::command]
pub fn set_audio_capabilities(core: Core<'_>, capabilities: nimbus_playback::AudioChainCapabilities) -> R<()> {
    core.set_audio_capabilities(capabilities);
    Ok(())
}

/// Load a subtitle file the user picked (its bytes, base64) and select it.
#[tauri::command]
pub async fn player_subtitle_file(core: Core<'_>, file_name: String, data: String) -> R<()> {
    core.add_subtitle_file(&file_name, &data).await
}

/// A VobSub subtitle: the `.idx` index and the `.sub` pictures, sent together as one raw binary body (no base64, no
/// JSON: the pictures can be 32 MB). Layout: four big-endian u32 lengths (idx name, sub name, idx, sub), then those four
/// byte runs in that order.
#[tauri::command]
pub async fn player_subtitle_vobsub(core: Core<'_>, request: tauri::ipc::Request<'_>) -> R<()> {
    let tauri::ipc::InvokeBody::Raw(body) = request.body() else {
        return Err(nimbus_application::AppError::invalid("The subtitle files weren't sent correctly"));
    };
    let (idx_name, sub_name, idx, sub) =
        split_vobsub_body(body).ok_or_else(|| nimbus_application::AppError::invalid("The subtitle files weren't sent correctly"))?;
    core.add_vobsub_bytes(&idx_name, idx.to_vec(), &sub_name, sub.to_vec()).await
}

/// Take the body of [`player_subtitle_vobsub`] apart: `(idx name, sub name, idx bytes, sub bytes)`.
fn split_vobsub_body(body: &[u8]) -> Option<(String, String, &[u8], &[u8])> {
    let len = |i: usize| -> Option<usize> { Some(u32::from_be_bytes(body.get(i * 4..i * 4 + 4)?.try_into().ok()?) as usize) };
    let (a, b, c, d) = (len(0)?, len(1)?, len(2)?, len(3)?);
    let total = 16usize.checked_add(a)?.checked_add(b)?.checked_add(c)?.checked_add(d)?;
    if body.len() != total {
        return None;
    }
    let idx_name = std::str::from_utf8(&body[16..16 + a]).ok()?.to_owned();
    let sub_name = std::str::from_utf8(&body[16 + a..16 + a + b]).ok()?.to_owned();
    let idx = &body[16 + a + b..16 + a + b + c];
    let sub = &body[16 + a + b + c..];
    Some((idx_name, sub_name, idx, sub))
}

/// Build a redacted diagnostic report, save it, and return it.
#[tauri::command]
pub async fn diagnostics_report(core: Core<'_>, description: Option<String>) -> R<nimbus_application::diagnostics::DiagnosticReport> {
    core.export_diagnostic_report(&description.unwrap_or_default()).await
}

/// The report exactly as it would be saved (with the user's description), without saving anything.
#[tauri::command]
pub async fn diagnostics_preview(core: Core<'_>, description: Option<String>) -> R<String> {
    core.preview_diagnostic_report(&description.unwrap_or_default()).await
}

/// Open the newest saved diagnostic report in the default app (or, with `folder`, the folder it is in).
/// The page can't choose what is opened: it is always the newest file in the app's own `diagnostics` folder.
#[tauri::command]
pub async fn diagnostics_open(core: Core<'_>, folder: bool) -> R<()> {
    let file = core.latest_report_path().ok_or_else(|| AppError::not_found("No report has been saved yet"))?;
    let target = if folder { file.parent().map(|p| p.to_path_buf()).unwrap_or(file) } else { file };
    // Asking the system to open something can take a moment on Windows.
    off_main_thread(move || open::that_detached(&target))
        .await?
        .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't open it: {e}")))
}

#[tauri::command]
pub async fn diagnostics_crashes(core: Core<'_>) -> R<Vec<nimbus_application::diagnostics::CrashReport>> {
    let core = core.inner().clone();
    off_main_thread(move || core.crash_reports()).await
}

#[tauri::command]
pub async fn diagnostics_clear(core: Core<'_>) -> R<()> {
    let core = core.inner().clone();
    off_main_thread(move || core.clear_crash_reports()).await
}

// ───────────────────────────── kiosk / appliance mode ─────────────────────────────

#[tauri::command]
pub fn kiosk_config() -> crate::kiosk::KioskConfig {
    crate::kiosk::kiosk_config()
}

#[tauri::command]
pub async fn kiosk_system_status() -> R<crate::kiosk::KioskSystemStatus> {
    Ok(crate::kiosk::system_status().await)
}

#[tauri::command]
pub async fn kiosk_wifi_scan() -> R<Vec<crate::kiosk::WifiNetwork>> {
    crate::kiosk::wifi_scan().await
}

#[tauri::command]
pub async fn kiosk_wifi_connect(core: Core<'_>, lock: KioskLock<'_>, ssid: String, password: Option<String>) -> R<()> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::wifi_connect(&ssid, password.as_deref()).await
}

#[tauri::command]
pub async fn kiosk_wifi_forget(core: Core<'_>, lock: KioskLock<'_>, ssid: String) -> R<()> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::wifi_forget(&ssid).await
}

#[tauri::command]
pub async fn kiosk_bluetooth_list(scan: bool) -> R<Vec<crate::kiosk::BluetoothDevice>> {
    crate::kiosk::bluetooth_list(scan).await
}

#[tauri::command]
pub async fn kiosk_bluetooth_connect(core: Core<'_>, lock: KioskLock<'_>, address: String) -> R<()> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::bluetooth_connect(&address).await
}

#[tauri::command]
pub async fn kiosk_bluetooth_disconnect(core: Core<'_>, lock: KioskLock<'_>, address: String) -> R<()> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::bluetooth_disconnect(&address).await
}

#[tauri::command]
pub async fn kiosk_bluetooth_remove(core: Core<'_>, lock: KioskLock<'_>, address: String) -> R<()> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::bluetooth_remove(&address).await
}

#[tauri::command]
pub async fn kiosk_brightness_get() -> R<crate::kiosk::BrightnessInfo> {
    Ok(crate::kiosk::brightness_get().await)
}

#[tauri::command]
pub async fn kiosk_brightness_set(core: Core<'_>, lock: KioskLock<'_>, percent: u8) -> R<crate::kiosk::BrightnessInfo> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::brightness_set(percent).await
}

#[tauri::command]
pub async fn kiosk_audio_get() -> R<crate::kiosk::AudioSystemStatus> {
    Ok(crate::kiosk::audio_get().await)
}

#[tauri::command]
pub async fn kiosk_audio_set_volume(core: Core<'_>, lock: KioskLock<'_>, percent: u8) -> R<crate::kiosk::AudioSystemStatus> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::audio_set_volume(percent).await
}

#[tauri::command]
pub async fn kiosk_audio_set_mute(core: Core<'_>, lock: KioskLock<'_>, muted: bool) -> R<crate::kiosk::AudioSystemStatus> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::audio_set_mute(muted).await
}

#[tauri::command]
pub async fn kiosk_audio_set_sink(core: Core<'_>, lock: KioskLock<'_>, sink_id: String) -> R<crate::kiosk::AudioSystemStatus> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::audio_set_sink(&sink_id).await
}

#[tauri::command]
pub async fn kiosk_power_action(core: Core<'_>, lock: KioskLock<'_>, action: crate::kiosk::PowerAction) -> R<()> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::power_action(&core, action).await
}

#[tauri::command]
pub async fn kiosk_os_update_status() -> R<crate::kiosk::OsUpdateStatus> {
    Ok(crate::kiosk::os_update_status().await)
}

#[tauri::command]
pub async fn kiosk_os_update_trigger(core: Core<'_>, lock: KioskLock<'_>) -> R<crate::kiosk::OsUpdateStatus> {
    lock.require_unlocked(&core).await?;
    crate::kiosk::os_update_trigger().await
}

#[tauri::command]
pub async fn kiosk_lock_status(core: Core<'_>, lock: State<'_, crate::kiosk::KioskLockState>) -> R<crate::kiosk::KioskLockView> {
    Ok(lock.view(&core).await)
}

#[tauri::command]
pub async fn kiosk_lock_verify(
    core: Core<'_>,
    lock: State<'_, crate::kiosk::KioskLockState>,
    pin: String,
) -> R<crate::kiosk::KioskLockView> {
    lock.verify_and_unlock(&core, &pin).await
}

#[tauri::command]
pub async fn kiosk_lock_relock(core: Core<'_>, lock: State<'_, crate::kiosk::KioskLockState>) -> R<crate::kiosk::KioskLockView> {
    Ok(lock.relock(&core).await)
}

#[tauri::command]
pub async fn kiosk_lock_configure(
    core: Core<'_>,
    lock: State<'_, crate::kiosk::KioskLockState>,
    mode: String,
    profile_id: Option<String>,
    new_pin: Option<String>,
    current_pin: Option<String>,
) -> R<crate::kiosk::KioskLockView> {
    lock.configure(&core, &mode, profile_id, new_pin, current_pin).await
}

// ───────────────────── Nimbus Connect ─────────────────────

#[tauri::command]
pub async fn connect_status(core: Core<'_>) -> R<ConnectStatusView> {
    core.connect_status().await
}

#[tauri::command]
pub async fn connect_set_enabled(core: Core<'_>, lock: KioskLock<'_>, enabled: bool) -> R<ConnectStatusView> {
    lock.require_unlocked(&core).await?;
    core.inner().connect_set_enabled(enabled).await
}

#[tauri::command]
pub async fn connect_devices(core: Core<'_>) -> R<Vec<ConnectTarget>> {
    core.connect_devices().await
}

#[tauri::command]
pub async fn connect_pair_start(core: Core<'_>, lock: KioskLock<'_>) -> R<PairingSessionView> {
    lock.require_unlocked(&core).await?;
    core.connect_pair_start().await
}

#[tauri::command]
pub async fn connect_pair_confirm(core: Core<'_>, lock: KioskLock<'_>, device_id: uuid::Uuid, code: String) -> R<PairedDeviceView> {
    lock.require_unlocked(&core).await?;
    core.inner().connect_pair_confirm(device_id, code).await
}

#[tauri::command]
pub async fn connect_unpair(core: Core<'_>, lock: KioskLock<'_>, device_id: uuid::Uuid) -> R<()> {
    lock.require_unlocked(&core).await?;
    core.connect_unpair(device_id).await
}

#[tauri::command]
pub async fn connect_handoff(core: Core<'_>, device_id: uuid::Uuid, request: HandoffRequest) -> R<RemotePlaybackStatus> {
    core.connect_handoff(device_id, request).await
}

#[tauri::command]
pub async fn connect_send_action(core: Core<'_>, device_id: uuid::Uuid, action: RemoteAction) -> R<RemotePlaybackStatus> {
    core.connect_send_action(device_id, action).await
}

#[tauri::command]
pub async fn connect_accept_pending_handoff(core: Core<'_>, pin: String) -> R<RemotePlaybackStatus> {
    core.connect_accept_pending_handoff(pin).await
}

#[tauri::command]
pub fn connect_dismiss_pending_handoff(core: Core<'_>) {
    core.connect_dismiss_pending_handoff();
}

#[tauri::command]
pub fn connect_clear_remote(core: Core<'_>) {
    core.connect_clear_remote();
}

#[cfg(test)]
mod tests {
    use super::{InstallInfo, classify_linux_install, resolve_fullscreen_target};
    use tauri::utils::config::BundleType;

    #[test]
    fn kiosk_mode_ignores_unfullscreen_requests() {
        assert!(resolve_fullscreen_target(true, Some(false), true));
        assert!(resolve_fullscreen_target(true, None, true));
        assert!(resolve_fullscreen_target(true, Some(true), false));
        assert!(!resolve_fullscreen_target(false, Some(false), true));
        assert!(!resolve_fullscreen_target(false, None, true));
        assert!(resolve_fullscreen_target(false, None, false));
    }

    #[test]
    fn linux_install_classification_supports_deb_rpm_and_blocks_arch_flatpak() {
        // Nimbus OS kiosk always uses RAUC A/B, never desktop updater.
        assert_eq!(
            classify_linux_install(true, false, false, Some(BundleType::Deb), false),
            InstallInfo { kind: "nimbusOs", can_self_update: false }
        );
        // Flatpak repackages the .deb binary, so Flatpak must win over BundleType::Deb.
        assert_eq!(
            classify_linux_install(false, true, false, Some(BundleType::Deb), false),
            InstallInfo { kind: "flatpak", can_self_update: false }
        );
        // AppImage, deb, and rpm can self-update with tauri-plugin-updater >= 2.10.
        assert_eq!(classify_linux_install(false, false, true, None, false), InstallInfo { kind: "appimage", can_self_update: true });
        assert_eq!(
            classify_linux_install(false, false, false, Some(BundleType::Deb), false),
            InstallInfo { kind: "deb", can_self_update: true }
        );
        assert_eq!(
            classify_linux_install(false, false, false, Some(BundleType::Rpm), false),
            InstallInfo { kind: "rpm", can_self_update: true }
        );
        // Arch (--no-bundle) and generic packages only get a notice.
        assert_eq!(classify_linux_install(false, false, false, None, true), InstallInfo { kind: "arch", can_self_update: false });
        assert_eq!(classify_linux_install(false, false, false, None, false), InstallInfo { kind: "package", can_self_update: false });
    }
}
