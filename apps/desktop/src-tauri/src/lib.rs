//! Tauri shell: owns the window, wires the libmpv player into the shared
//! application core, and exposes a narrow set of typed commands.

mod artwork;
pub mod casting;
mod commands;
pub mod kiosk;
#[cfg(target_os = "linux")]
mod linux_video;
#[cfg(windows)]
mod media_keys;
mod net_adapters;
mod private_file;
mod secrets;
mod sleep_inhibit;
#[cfg(windows)]
mod titlebar;

use nimbus_application::AppCore;
use nimbus_playback_mpv::{MpvConfig, MpvPlayer};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tauri::{
    Emitter, Manager,
    menu::{MenuBuilder, MenuItemBuilder},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_deep_link::DeepLinkExt;

pub struct Engine(pub Arc<MpvPlayer>);

/// Managed instead of the core when that couldn't start (see `commands::startup_failure`).
#[derive(Clone)]
pub struct FailedStart {
    pub failure: nimbus_application::StartupFailure,
    pub data_dir: std::path::PathBuf,
}

#[derive(Default)]
struct DeepLinkQueue {
    frontend_ready: bool,
    pending: VecDeque<String>,
    last_delivered: Option<(String, Instant)>,
}

/// Buffers `stremio://` deep-link URLs arriving before the webview mounts and deduplicates
/// back-to-back deliveries from `tauri-plugin-deep-link` and `tauri-plugin-single-instance`.
#[derive(Default)]
pub struct PendingDeepLinks(Mutex<DeepLinkQueue>);

impl PendingDeepLinks {
    /// Record a URL. Returns `true` if the frontend is already ready and should receive an event
    /// immediately; returns `false` if the URL was queued (or deduplicated).
    pub fn record_or_should_emit(&self, url: &str) -> bool {
        let Ok(mut state) = self.0.lock() else { return false };
        let now = Instant::now();
        if let Some((prev, at)) = &state.last_delivered
            && prev == url
            && now.duration_since(*at) < Duration::from_secs(2)
        {
            return false;
        }
        state.last_delivered = Some((url.to_owned(), now));
        if state.frontend_ready {
            true
        } else {
            state.pending.push_back(url.to_owned());
            false
        }
    }

    pub fn take_and_mark_ready(&self) -> Vec<String> {
        let Ok(mut state) = self.0.lock() else { return Vec::new() };
        state.frontend_ready = true;
        state.pending.drain(..).collect()
    }
}

fn is_stremio_deep_link(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.len() > 10 && trimmed.is_char_boundary(10) && trimmed[..10].eq_ignore_ascii_case("stremio://")
}

fn extract_stremio_urls<I, S>(items: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    items.into_iter().map(|s| s.as_ref().trim().to_owned()).filter(|s| is_stremio_deep_link(s)).collect()
}

fn focus_main_window(app: &tauri::AppHandle) {
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.unminimize();
        let _ = win.show();
        let _ = win.set_focus();
    }
}

fn quit_app(app: tauri::AppHandle) {
    if CLOSING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
    if let Some(inhibitor) = app.try_state::<Arc<sleep_inhibit::SleepInhibitor>>() {
        inhibitor.release();
    }
    let Some(core) = app.try_state::<Arc<AppCore>>().map(|c| c.inner().clone()) else {
        app.exit(0);
        return;
    };
    tauri::async_runtime::spawn(async move {
        core.connect_shutdown();
        if tokio::time::timeout(CLOSE_TIMEOUT, core.stop()).await.is_err() {
            tracing::warn!("stopping playback took longer than {CLOSE_TIMEOUT:?}; closing anyway");
        }
        if let Some(inhibitor) = app.try_state::<Arc<sleep_inhibit::SleepInhibitor>>() {
            inhibitor.release();
        }
        if tokio::time::timeout(DISCORD_CLOSE_TIMEOUT, core.shutdown_discord()).await.is_err() {
            tracing::warn!("Discord didn't answer within {DISCORD_CLOSE_TIMEOUT:?}; closing anyway");
        }
        if let Some(cast_state) = app.try_state::<casting::CastState>() {
            // Always shut down the media bridge first so FFmpeg remux child processes are killed
            // even if closing the remote Cast socket times out.
            cast_state.bridge.shutdown().await;
            let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
                let session = cast_state.active_session.lock().await.take();
                if let Some(session) = session {
                    session.close().await;
                }
                if let Some(mut disc) = cast_state.discovery.lock().await.take() {
                    disc.stop();
                }
            })
            .await;
        }
        app.exit(0);
    });
}

const TRAY_ID: &str = "main";

/// Whether something on this desktop shows tray icons. Some Linux desktops don't (GNOME without an extension).
#[cfg(target_os = "linux")]
async fn tray_host_present() -> bool {
    let call = async {
        let conn = zbus::Connection::session().await?;
        let reply = conn
            .call_method(
                Some("org.freedesktop.DBus"),
                "/org/freedesktop/DBus",
                Some("org.freedesktop.DBus"),
                "NameHasOwner",
                &"org.kde.StatusNotifierWatcher",
            )
            .await?;
        reply.body().deserialize::<bool>()
    };
    matches!(tokio::time::timeout(Duration::from_secs(2), call).await, Ok(Ok(true)))
}

#[cfg(not(target_os = "linux"))]
async fn tray_host_present() -> bool {
    true
}

/// Closing the window: hide it in the tray and stop what plays on this computer. A cast keeps playing on the TV.
/// Without a tray icon to bring the window back (kiosk mode, a failed start, no tray on this desktop), quit instead.
async fn close_to_tray(window: tauri::Window) {
    let app = window.app_handle().clone();
    if app.tray_by_id(TRAY_ID).is_none() || !tray_host_present().await {
        quit_app(app);
        return;
    }
    let _ = window.hide();
    if let Some(cast_state) = app.try_state::<casting::CastState>()
        && cast_state.active_session.lock().await.is_some()
    {
        // Stopping would also close the stream the TV is playing from.
        return;
    }
    if let Some(inhibitor) = app.try_state::<Arc<sleep_inhibit::SleepInhibitor>>() {
        inhibitor.release();
    }
    if let Some(core) = app.try_state::<Arc<AppCore>>().map(|c| c.inner().clone())
        && let Err(e) = core.stop().await
    {
        tracing::warn!("could not stop playback when closing to the tray: {}", e.message);
    }
}

/// Whether the library the tray icon needs is installed. The tray crate loads it when first used and panics without it
/// (the Flatpak doesn't have it). The names are the ones it tries.
#[cfg(target_os = "linux")]
fn tray_library_present() -> bool {
    [c"libayatana-appindicator3.so.1", c"libappindicator3.so.1", c"libayatana-appindicator3.so", c"libappindicator3.so"].iter().any(
        |name| {
            // SAFETY: a NUL-terminated name, and a system library the tray crate loads the same way. The handle is closed
            // only if it was opened.
            unsafe {
                let handle = libc::dlopen(name.as_ptr(), libc::RTLD_LAZY);
                !handle.is_null() && libc::dlclose(handle) == 0
            }
        },
    )
}

fn setup_tray(app: &tauri::AppHandle) -> tauri::Result<()> {
    #[cfg(target_os = "linux")]
    if !tray_library_present() {
        tracing::warn!("no system tray: libayatana-appindicator3 isn't installed, so closing the window quits");
        return Ok(());
    }

    let open = MenuItemBuilder::with_id("open", "Open Nimbus").build(app)?;
    let quit = MenuItemBuilder::with_id("quit", "Quit").build(app)?;
    let menu = MenuBuilder::new(app).items(&[&open, &quit]).build()?;

    let mut tray = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("Nimbus")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => focus_main_window(app),
            "quit" => quit_app(app.clone()),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = event {
                focus_main_window(tray.app_handle());
            }
        });

    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    tray.build(app)?;
    Ok(())
}

fn deliver_deep_links(app: &tauri::AppHandle, urls: Vec<String>) {
    if urls.is_empty() {
        return;
    }
    focus_main_window(app);
    let pending = app.state::<PendingDeepLinks>();
    for url in urls {
        if pending.record_or_should_emit(&url) {
            let _ = app.emit("nimbus://deep-link", url);
        }
    }
}

/// Set once the window has started closing (see `on_window_event`).
static CLOSING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// How long closing waits for playback to stop and progress to be saved. Deleting a torrent's data can be slow; if it
/// doesn't finish, the torrent engine clears its cache the next time it starts anyway.
const CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);
/// How long closing waits for Discord to be told the presence is gone. Discord clears it on its own once the
/// connection closes, so this never needs long.
const DISCORD_CLOSE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(2);

/// The Discord application whose name and art the Rich Presence card uses (Discord Developer Portal → the "Nimbus"
/// application). The ID is public, so it ships in every build. Its Rich Presence art assets should include an image
/// named `logo`. Set `NIMBUS_DISCORD_APP_ID` at build time to bake in another one, or at run time to override it.
const DISCORD_APP_ID: &str = match option_env!("NIMBUS_DISCORD_APP_ID") {
    Some(id) => id,
    None => "1576064305365917846",
};

fn discord_app_id() -> Option<String> {
    let id = std::env::var("NIMBUS_DISCORD_APP_ID").ok().unwrap_or_else(|| DISCORD_APP_ID.to_owned());
    let id = id.trim();
    (!id.is_empty() && id.len() <= 32 && id.bytes().all(|b| b.is_ascii_digit())).then(|| id.to_owned())
}

/// Portable mode: a file named `portable.txt` next to the executable keeps everything (database, logs,
/// reports, web view storage) in a `data` folder beside it instead of the user profile.
pub(crate) fn portable_data_dir() -> Option<std::path::PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    dir.join("portable.txt").is_file().then(|| dir.join("data"))
}

pub fn run() {
    // On Unix, libmpv requires `LC_NUMERIC=C` (`mpv_create` returns null otherwise).
    // Configure the process locale once on the main thread before any worker threads (Tokio,
    // GTK, WebKitGTK, libmpv) are spawned to avoid POSIX `setlocale` UB. On Linux, also disable
    // GTK's automatic `setlocale(LC_ALL, "")` so `gtk_init()` does not overwrite `LC_NUMERIC`.
    #[cfg(target_os = "linux")]
    {
        gtk::disable_setlocale();
        // SAFETY: strictly single-threaded startup before any worker threads exist.
        unsafe { libc::setlocale(libc::LC_ALL, c"".as_ptr()) };
        nimbus_playback_mpv::init_c_numeric_locale();
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    nimbus_playback_mpv::init_c_numeric_locale();

    // Before any window or thread exists: send the web view's own storage into the portable folder too.
    if let Some(dir) = portable_data_dir() {
        // SAFETY: nothing else is running yet, so no other thread can be reading the environment.
        unsafe { std::env::set_var("WEBVIEW2_USER_DATA_FOLDER", dir.join("webview")) };
    }
    #[cfg(target_os = "linux")]
    if let Some(mode) = linux_video::gdk_gl_workaround() {
        // SAFETY: as above. GTK reads this when it starts.
        unsafe { std::env::set_var("GDK_GL", mode) };
    }
    let mut builder = tauri::Builder::default()
        // Single-instance MUST be registered first so a second process launched from a `stremio://`
        // link hands off its argv to the running instance and exits cleanly.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            focus_main_window(app);
            let urls = extract_stremio_urls(argv.iter().skip(1));
            deliver_deep_links(app, urls);
        }))
        .plugin(tauri_plugin_deep_link::init())
        .register_asynchronous_uri_scheme_protocol(artwork::SCHEME, artwork::handle);
    // In Nimbus OS appliance mode (NIMBUS_KIOSK=1), updates are delivered exclusively via
    // signed RAUC A/B OS bundles rather than the in-app Tauri updater.
    if !kiosk::is_env_enabled() {
        builder = builder.plugin(tauri_plugin_updater::Builder::new().build());
    }
    builder
        // Remember size, position and maximized state between runs. Restoring
        // happens when the window is created; fit_to_work_area below still
        // shrinks it if the saved size no longer fits (e.g. a smaller monitor).
        .plugin(tauri_plugin_process::init())
        .plugin(
            tauri_plugin_window_state::Builder::default()
                .with_state_flags(
                    tauri_plugin_window_state::StateFlags::SIZE
                        | tauri_plugin_window_state::StateFlags::POSITION
                        | tauri_plugin_window_state::StateFlags::MAXIMIZED,
                )
                .build(),
        )
        .setup(|app| {
            app.manage(PendingDeepLinks::default());
            // In debug builds on Windows/Linux, register `stremio://` in user scope for local testing.
            #[cfg(all(any(windows, target_os = "linux"), debug_assertions))]
            if let Err(e) = app.deep_link().register_all() {
                tracing::debug!("could not register deep-link schemes in dev mode: {e}");
            }
            // Capture any cold-start `stremio://` URL from deep-link plugin or process argv.
            let mut startup_urls = app
                .deep_link()
                .get_current()
                .ok()
                .flatten()
                .map(|urls| extract_stremio_urls(urls.into_iter().map(|u| u.to_string())))
                .unwrap_or_default();
            startup_urls.extend(extract_stremio_urls(std::env::args().skip(1)));
            if !startup_urls.is_empty() {
                let pending = app.state::<PendingDeepLinks>();
                for url in startup_urls {
                    let _ = pending.record_or_should_emit(&url);
                }
            }
            let dl_handle = app.handle().clone();
            app.deep_link().on_open_url(move |event| {
                let urls = extract_stremio_urls(event.urls().into_iter().map(|u| u.to_string()));
                deliver_deep_links(&dl_handle, urls);
            });

            #[cfg(windows)]
            if let Some(hwnd) = app.get_webview_window("main").and_then(|w| w.hwnd().ok()) {
                titlebar::match_theme(hwnd.0 as isize);
            }
            let data_dir = match portable_data_dir() {
                Some(dir) => {
                    std::fs::create_dir_all(&dir)?;
                    dir
                }
                None => app.path().app_data_dir()?,
            };
            // Log to the console and to a size-limited file in the data folder (Settings → About → diagnostic report).
            {
                use tracing_subscriber::prelude::*;
                let filter = tracing_subscriber::EnvFilter::try_from_env("NIMBUS_LOG").unwrap_or_else(|_| "info".into());
                tracing_subscriber::registry()
                    .with(filter)
                    .with(tracing_subscriber::fmt::layer())
                    .with(
                        tracing_subscriber::fmt::layer()
                            .with_ansi(false)
                            .with_writer(nimbus_application::diagnostics::RotatingLog::open(&data_dir)),
                    )
                    .try_init()
                    .ok();
            }
            // Panics become redacted local crash reports (Settings → About).
            nimbus_application::diagnostics::install_panic_hook(&data_dir);
            let mut engine: Option<Arc<MpvPlayer>> = None;
            let core = match tauri::async_runtime::block_on(AppCore::start(&data_dir, |sink| {
                let p = Arc::new(MpvPlayer::new(MpvConfig::default(), sink));
                engine = Some(p.clone());
                p
            })) {
                Ok(core) => core,
                Err(e) => {
                    // The window still opens, and says so.
                    let failure = nimbus_application::explain_failed_start(&data_dir, &e);
                    tracing::error!(problem = ?failure.problem, "Nimbus couldn't start: {}", failure.message);
                    app.manage(FailedStart { failure, data_dir });
                    return Ok(());
                }
            };
            let engine = engine.expect("player constructed");

            // Torrent streaming (build with `--features torrent`).
            #[cfg(feature = "torrent")]
            {
                // Not started here: the engine runs a lot of threads, so it starts the first time a torrent
                // source is listed or played with torrents turned on.
                let cache = data_dir.join("torrent-cache");
                let weak_core = Arc::downgrade(&core);
                core.set_torrent_factory(Arc::new(move || {
                    let mut config = nimbus_torrent::TorrentConfig::from_env(cache.clone());
                    if let Some(core) = weak_core.upgrade() {
                        config.bind_device = core.effective_torrent_bind_device();
                    }
                    Box::pin(async move {
                        let engine = nimbus_torrent::TorrentEngine::start(config).await.map_err(|e| e.to_string())?;
                        Ok(engine as Arc<dyn nimbus_application::TorrentBackend>)
                    })
                }));
            }

            // Kiosk / Appliance mode (`NIMBUS_KIOSK=1`): launch borderless fullscreen so users cannot
            // accidentally close or minimize to an empty compositor. Otherwise fit to the monitor's work area.
            if let Some(win) = app.get_webview_window("main") {
                if kiosk::is_env_enabled() {
                    let _ = win.set_decorations(false);
                    let _ = win.set_fullscreen(true);
                    engine.set_fullscreen(true);
                } else if let Err(e) = fit_to_work_area(&win) {
                    tracing::warn!("could not fit window to screen: {e}");
                }
            }

            // Windows and Linux: draw video inside the main window, under a
            // transparent webview, the way Stremio's shell does (Windows: mpv's
            // own child window; Linux: a GL area mpv renders into). macOS: mpv
            // keeps its own window.
            // Set NIMBUS_SEPARATE_PLAYER_WINDOW=1 to keep mpv in its own window.
            #[cfg(windows)]
            if std::env::var_os("NIMBUS_SEPARATE_PLAYER_WINDOW").is_none()
                && let Some(win) = app.get_webview_window("main")
            {
                // Alpha 0 makes the WebView2 layer transparent; the page paints
                // its own background everywhere except the player.
                if let Err(e) = win.set_background_color(Some(tauri::window::Color(7, 11, 22, 0))) {
                    tracing::warn!("transparent webview unavailable, using a separate player window: {e}");
                } else if let Ok(hwnd) = win.hwnd() {
                    engine.set_embed_window(Some(hwnd.0 as isize as i64));
                }
            }
            #[cfg(target_os = "linux")]
            if std::env::var_os("NIMBUS_SEPARATE_PLAYER_WINDOW").is_none()
                && let Some(win) = app.get_webview_window("main")
            {
                match win
                    .set_background_color(Some(tauri::window::Color(7, 11, 22, 0)))
                    .map_err(|e| e.to_string())
                    .and_then(|()| linux_video::install(&win))
                {
                    Ok(()) => engine.set_video_surface(Some(Arc::new(linux_video::GlSurface))),
                    Err(e) => tracing::warn!("in-window video unavailable, using a separate player window: {e}"),
                }
            }

            // Account sync (optional; does nothing until the user signs in).
            let platform = nimbus_application::SyncPlatform {
                device_name: secrets::device_name(),
                platform: std::env::consts::OS.into(),
                secrets: Arc::new(secrets::DesktopSecrets::new(&data_dir)),
            };
            // One trip into the async runtime for what has to happen before the window is shown.
            let (settings, cast_state) = tauri::async_runtime::block_on(async {
                if let Err(e) = core.configure_sync(platform).await {
                    tracing::warn!("sync unavailable: {}", e.message);
                }
                core.init_connect().await;

                // Discord Rich Presence (Settings → General). The client connects in the background and keeps retrying,
                // so Discord can be started before or after Nimbus.
                match discord_app_id() {
                    Some(app_id) => {
                        let rpc = nimbus_application::discord::DiscordRpc::new(nimbus_application::discord::DiscordRpcConfig {
                            app_id,
                            app_name: "Nimbus".into(),
                            default_image_key: "logo".into(),
                        });
                        core.set_discord(rpc);
                    }
                    None => tracing::info!("Discord Rich Presence off: no Discord application id (NIMBUS_DISCORD_APP_ID) in this build"),
                }

                (core.settings().await, casting::CastState::new(core.safe_http()).await)
            });
            let cast_state = cast_state.map_err(|e| Box::<dyn std::error::Error>::from(e.to_string()))?;

            // Apply the saved hardware-decoding and frame-rate matching preferences.
            if let Ok(s) = settings {
                engine.set_hardware_decoding(s.hardware_decoding);
                engine.set_match_frame_rate(s.match_frame_rate);
            }

            // Windows media keys and the volume flyout's now-playing card.
            #[cfg(windows)]
            let mut media = app
                .get_webview_window("main")
                .and_then(|w| w.hwnd().ok())
                .and_then(|hwnd| media_keys::MediaKeys::start(hwnd.0 as isize, core.clone(), app.handle().clone()));
            #[cfg(windows)]
            let media_core = core.clone();

            // Forward core events to the frontend and hold a sleep/idle inhibitor while playing or buffering.
            let sleep_inhibitor = Arc::new(sleep_inhibit::SleepInhibitor::new());
            let event_inhibitor = sleep_inhibitor.clone();
            let mut rx = core.subscribe();
            let handle = app.handle().clone();
            let event_core = core.clone();
            tauri::async_runtime::spawn(async move {
                loop {
                    let ev = match rx.recv().await {
                        Ok(ev) => ev,
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                            // Events were dropped, and a lost state change would leave the UI showing the wrong thing:
                            // send the current player state so it catches up.
                            let state = event_core.player_view().snapshot.state;
                            nimbus_application::AppEvent::Player { event: nimbus_playback::PlayerEvent::StateChanged { state } }
                        }
                        Err(_) => break,
                    };
                    match &ev {
                        nimbus_application::AppEvent::Player { event: nimbus_playback::PlayerEvent::StateChanged { state } } => {
                            event_inhibitor.sync(*state).await;
                        }
                        nimbus_application::AppEvent::Player {
                            event: nimbus_playback::PlayerEvent::Error { .. } | nimbus_playback::PlayerEvent::Closed,
                        } => {
                            event_inhibitor.release();
                        }
                        _ => {}
                    }
                    #[cfg(windows)]
                    if let (Some(m), nimbus_application::AppEvent::Player { event: nimbus_playback::PlayerEvent::StateChanged { .. } }) =
                        (media.as_mut(), &ev)
                    {
                        m.sync(&media_core.player_view());
                    }
                    // A video sent here, or a PIN asked for one, while the window is closed to the tray: bring it back.
                    if matches!(
                        ev,
                        nimbus_application::AppEvent::PlaybackResumed | nimbus_application::AppEvent::ProfileUnlockRequired { .. }
                    ) && handle.get_webview_window("main").is_some_and(|w| matches!(w.is_visible(), Ok(false)))
                    {
                        focus_main_window(&handle);
                    }
                    let _ = handle.emit("nimbus://event", ev);
                }
                event_inhibitor.release();
            });

            app.manage(core);
            app.manage(Engine(engine));
            app.manage(cast_state);
            app.manage(sleep_inhibitor);
            app.manage(kiosk::KioskLockState::load(&data_dir));
            if !kiosk::is_env_enabled()
                && let Err(e) = setup_tray(app.handle())
            {
                tracing::warn!("could not create system tray icon: {e}");
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event
                && !CLOSING.load(std::sync::atomic::Ordering::SeqCst)
            {
                api.prevent_close();
                tauri::async_runtime::spawn(close_to_tray(window.clone()));
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_status,
            commands::startup_failure,
            commands::startup_open_data_folder,
            commands::startup_set_database_aside,
            commands::deep_link_take_pending,
            commands::install_info,
            commands::player_engine,
            commands::display_hdr,
            commands::window_fullscreen,
            commands::settings_get,
            commands::settings_set,
            commands::network_get,
            commands::network_set_hosts,
            commands::network_approve_host,
            commands::network_adapters_list,
            commands::torrent_bind_get,
            commands::torrent_bind_set,
            commands::providers_list,
            commands::provider_preview,
            commands::provider_install,
            commands::provider_test_jellyfin,
            commands::provider_add_jellyfin,
            commands::provider_remove,
            commands::provider_set_enabled,
            commands::provider_move,
            commands::provider_refresh,
            commands::home,
            commands::discover_catalogs,
            commands::catalog_page,
            commands::search,
            commands::details,
            commands::streams,
            commands::play,
            commands::player_state,
            commands::player_cast_target,
            commands::player_pause,
            commands::player_resume,
            commands::player_seek,
            commands::player_seek_by,
            commands::player_play_episode,
            commands::player_prefetch_next,
            commands::player_audio,
            commands::player_subtitle,
            commands::player_sub_delay,
            commands::player_volume,
            commands::player_mute,
            commands::player_stop,
            commands::library,
            commands::favorite_set,
            commands::continue_hide,
            commands::watched_set,
            commands::progress_set_position,
            commands::history_remove,
            commands::profiles_list,
            commands::profile_select,
            commands::profile_create,
            commands::profile_update,
            commands::profile_set_pin,
            commands::profile_delete,
            commands::profile_ask_at_launch,
            commands::video_choices,
            commands::player_stats,
            commands::addons_backup,
            commands::addons_backup_parse,
            commands::compat_list,
            commands::compat_forget,
            commands::player_audio_delay,
            commands::audio_devices,
            commands::set_audio_capabilities,
            commands::player_subtitle_file,
            commands::player_subtitle_vobsub,
            commands::diagnostics_report,
            commands::diagnostics_preview,
            commands::diagnostics_open,
            commands::diagnostics_crashes,
            commands::diagnostics_clear,
            commands::sync_status,
            commands::sync_set_server,
            commands::sync_sign_in,
            commands::sync_cancel_sign_in,
            commands::sync_open_login_page,
            commands::play_direct,
            commands::search_history,
            commands::search_history_add,
            commands::search_history_remove,
            commands::collections_list,
            commands::collection_create,
            commands::collection_delete,
            commands::collection_toggle_item,
            commands::ratings_list,
            commands::rating_set,
            commands::vault_status,
            commands::vault_generate_pairing_key,
            commands::vault_enable,
            commands::vault_unlock,
            commands::vault_disable,
            commands::vault_sync_now,
            commands::sync_now,
            commands::sync_sign_out,
            commands::sync_devices,
            commands::sync_revoke_device,
            commands::sync_delete_cloud_data,
            commands::start_cast_discovery,
            commands::stop_cast_discovery,
            commands::get_cast_devices,
            commands::cast_load_media,
            commands::cast_play,
            commands::cast_pause,
            commands::cast_seek,
            commands::cast_stop,
            commands::cast_set_volume,
            commands::kiosk_config,
            commands::kiosk_system_status,
            commands::kiosk_wifi_scan,
            commands::kiosk_wifi_connect,
            commands::kiosk_wifi_forget,
            commands::kiosk_bluetooth_list,
            commands::kiosk_bluetooth_connect,
            commands::kiosk_bluetooth_disconnect,
            commands::kiosk_bluetooth_remove,
            commands::kiosk_brightness_get,
            commands::kiosk_brightness_set,
            commands::kiosk_audio_get,
            commands::kiosk_audio_set_volume,
            commands::kiosk_audio_set_mute,
            commands::kiosk_audio_set_sink,
            commands::kiosk_power_action,
            commands::kiosk_os_update_status,
            commands::kiosk_os_update_trigger,
            commands::kiosk_lock_status,
            commands::kiosk_lock_verify,
            commands::kiosk_lock_relock,
            commands::kiosk_lock_configure,
            commands::connect_status,
            commands::connect_set_enabled,
            commands::connect_devices,
            commands::connect_pair_start,
            commands::connect_pair_confirm,
            commands::connect_unpair,
            commands::connect_handoff,
            commands::connect_send_action,
            commands::connect_accept_pending_handoff,
            commands::connect_dismiss_pending_handoff,
            commands::connect_clear_remote,
        ])
        .build(tauri::generate_context!())
        .expect("error while building Nimbus")
        .run(|_app, event| {
            // Clicking the Dock icon brings a window closed to the tray back.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = event {
                focus_main_window(_app);
            }
            if let tauri::RunEvent::ExitRequested { api, .. } = event
                && !CLOSING.load(std::sync::atomic::Ordering::SeqCst)
            {
                api.prevent_exit();
            }
        });
}

/// Shrink the window to 90% of the monitor's work area if it doesn't fit,
/// then center it.
fn fit_to_work_area(win: &tauri::WebviewWindow) -> tauri::Result<()> {
    // Before the window is shown some platforms can't say which monitor it's on.
    let Some(monitor) = win.current_monitor()?.or(win.primary_monitor()?) else { return Ok(()) };
    let area = monitor.work_area();
    let outer = win.outer_size()?;
    tracing::debug!(?outer, work_area = ?area.size, "fitting window");
    if outer.width <= area.size.width && outer.height <= area.size.height {
        return Ok(());
    }
    let inner = win.inner_size()?;
    // Title bar and borders, which set_size doesn't include.
    let (frame_w, frame_h) = (outer.width.saturating_sub(inner.width), outer.height.saturating_sub(inner.height));
    let target_w = outer.width.min(area.size.width * 9 / 10);
    let target_h = outer.height.min(area.size.height * 9 / 10);
    win.set_size(tauri::PhysicalSize::new(target_w.saturating_sub(frame_w), target_h.saturating_sub(frame_h)))?;
    win.center()
}
