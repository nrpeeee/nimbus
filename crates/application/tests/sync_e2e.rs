//! Two app instances syncing through the real sync server, PostgreSQL and the
//! test identity provider. Needs `NIMBUS_TEST_DATABASE_URL` (see
//! scripts/test-postgres.sh); skipped otherwise.

mod common;

use common::*;
use nimbus_application::{AppCore, LoginView, MemorySecrets, SecretStore, Settings, SyncPhase, SyncPlatform, Theme};
use nimbus_domain::{MediaId, MediaType, PlayableRef};
use nimbus_playback::{PlaybackState, PlayerEvent};
use nimbus_sync_server::testing::{TestServer, admin_url, spawn};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

macro_rules! server {
    () => {{
        let Some(admin) = admin_url() else {
            eprintln!("NIMBUS_TEST_DATABASE_URL not set; skipping");
            return;
        };
        spawn(&admin).await
    }};
}

async fn device(server: &TestServer, addon: SocketAddr, name: &str) -> (Arc<AppCore>, Arc<FakePlayer>) {
    let (core, fake) = core_with_fake().await;
    core.approve_host(&addon.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addon}/stremio/manifest.json")).await.unwrap();
    core.configure_sync(SyncPlatform { device_name: name.into(), platform: "test".into(), secrets: Arc::new(MemorySecrets::default()) })
        .await
        .unwrap();
    let status = core.sync_set_server(&server.url).await.unwrap();
    assert!(status.supports_browser && status.supports_device && !status.signed_in);
    (core, fake)
}

/// Desktop-style: open the authorize URL "in the browser".
async fn sign_in_browser(core: &Arc<AppCore>) {
    let LoginView::Browser { url } = core.sync_sign_in("browser").await.unwrap() else { panic!() };
    let page = reqwest::get(url).await.unwrap().text().await.unwrap();
    assert!(page.contains("Signed in"));
    signed_in(core).await;
}

/// TV-style: show a code, approve it "on the phone".
async fn sign_in_device(core: &Arc<AppCore>, server: &TestServer, subject: &str) {
    let LoginView::Device { user_code, qr, .. } = core.sync_sign_in("device").await.unwrap() else { panic!() };
    assert!(!qr.is_empty());
    assert_eq!(core.sync_status().await.unwrap().phase, SyncPhase::SigningIn);
    assert!(server.oidc.approve_device(&user_code, subject));
    signed_in(core).await;
}

async fn signed_in(core: &Arc<AppCore>) {
    eventually_within(15, || async {
        let s = core.sync_status().await.unwrap();
        assert!(s.last_error.is_none(), "{:?}", s.last_error);
        s.signed_in && s.phase != SyncPhase::SigningIn
    })
    .await;
}

fn id(s: &str) -> MediaId {
    s.parse().unwrap()
}

async fn watch(core: &Arc<AppCore>, fake: &FakePlayer, movie: &str, pos: i64) {
    let sv = core.streams(PlayableRef { media_type: MediaType::Movie, id: id(movie), video_id: None }).await.unwrap();
    core.play(&sv.streams[0].id, false).await.unwrap();
    fake.emit(PlayerEvent::Position { position_ms: pos, duration_ms: 90_000 });
    fake.emit(PlayerEvent::StateChanged { state: PlaybackState::Paused });
    eventually(|| async { core.library().await.unwrap().continue_watching.iter().any(|e| e.progress.position_ms == pos) }).await;
    core.stop().await.unwrap();
}

async fn is_fav(core: &Arc<AppCore>, m: &str) -> bool {
    core.library().await.unwrap().favorites.iter().any(|f| f.id.to_string() == m)
}

#[tokio::test(flavor = "multi_thread")]
async fn library_progress_and_settings_follow_the_account() {
    let server = server!();
    let addon = mock().await;
    let (desktop, fake_d) = device(&server, addon, "Desktop").await;
    let (tv, _fake_t) = device(&server, addon, "Living room TV").await;

    // Offline, before signing in: the TV already has a favorite.
    tv.set_favorite(MediaType::Movie, &id("nmock:3"), true).await.unwrap();

    sign_in_browser(&desktop).await;
    desktop.set_favorite(MediaType::Series, &id("nmock:101"), true).await.unwrap();
    watch(&desktop, &fake_d, "nmock:1", 45_000).await;
    desktop.sync_now().await.unwrap();

    sign_in_device(&tv, &server, "user-1").await;
    tv.sync_now().await.unwrap();
    assert!(is_fav(&tv, "nmock:101").await, "desktop favorite reached the TV");
    let cw = tv.library().await.unwrap().continue_watching;
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0].progress.position_ms, 45_000);
    assert_eq!(cw[0].summary.name, "Signal Garden");
    // And it resumes there on the TV.
    let view = tv.details(MediaType::Movie, &id("nmock:1"), None).await.unwrap();
    assert_eq!(view.resume.unwrap().position_ms, 45_000);

    desktop.sync_now().await.unwrap();
    assert!(is_fav(&desktop, "nmock:3").await, "the TV's offline favorite reached the desktop");

    // Settings merge per field; machine-specific ones stay put.
    let mut s = tv.settings().await.unwrap();
    s.theme = Theme::Light;
    s.hardware_decoding = false;
    tv.set_settings(s).await.unwrap();
    let mut d = desktop.settings().await.unwrap();
    d.autoplay_next = false; // changed on the desktop at about the same time
    desktop.set_settings(d).await.unwrap();
    tv.sync_now().await.unwrap();
    desktop.sync_now().await.unwrap();
    tv.sync_now().await.unwrap();
    let (ds, ts): (Settings, Settings) = (desktop.settings().await.unwrap(), tv.settings().await.unwrap());
    assert_eq!(ds.theme, Theme::Light);
    assert!(!ds.autoplay_next && !ts.autoplay_next, "both changes survive");
    assert!(ds.hardware_decoding, "hardware decoding is per device");
    assert!(!ts.hardware_decoding);

    // Conflicting edits: the later one wins wherever it arrives first.
    desktop.set_favorite(MediaType::Series, &id("nmock:101"), false).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    // The TV already has it saved, and saving again records nothing, so it removes and re-adds: a real, later edit.
    tv.set_favorite(MediaType::Series, &id("nmock:101"), false).await.unwrap();
    tokio::time::sleep(Duration::from_millis(20)).await;
    tv.set_favorite(MediaType::Series, &id("nmock:101"), true).await.unwrap();
    tv.sync_now().await.unwrap();
    desktop.sync_now().await.unwrap(); // its older removal is superseded
    tv.sync_now().await.unwrap();
    assert!(is_fav(&desktop, "nmock:101").await && is_fav(&tv, "nmock:101").await);

    // Hiding from Continue Watching follows too.
    tv.hide_from_continue_watching(&id("nmock:1")).await.unwrap();
    tv.sync_now().await.unwrap();
    desktop.sync_now().await.unwrap();
    assert!(desktop.library().await.unwrap().continue_watching.is_empty());
    assert_eq!(desktop.sync_status().await.unwrap().pending, 0);
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn changes_sync_in_the_background() {
    let server = server!();
    let addon = mock().await;
    let (a, _) = device(&server, addon, "A").await;
    let (b, _) = device(&server, addon, "B").await;
    sign_in_browser(&a).await;
    sign_in_device(&b, &server, "user-1").await;
    // No sync_now: A pushes shortly after the change; B polls every minute,
    // so poke it the way a local change would.
    a.set_favorite(MediaType::Movie, &id("nmock:2"), true).await.unwrap();
    eventually_within(10, || async { a.sync_status().await.unwrap().pending == 0 }).await;
    b.set_favorite(MediaType::Movie, &id("nmock:4"), true).await.unwrap();
    eventually_within(10, || async { is_fav(&b, "nmock:2").await }).await;
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn revoked_devices_and_deleted_cloud_data_sign_out() {
    let server = server!();
    let addon = mock().await;
    let (a, _) = device(&server, addon, "Desktop").await;
    let (b, _) = device(&server, addon, "TV").await;
    sign_in_browser(&a).await;
    sign_in_device(&b, &server, "user-1").await;
    b.set_favorite(MediaType::Movie, &id("nmock:2"), true).await.unwrap();

    let devices = a.sync_devices().await.unwrap();
    assert_eq!(devices.len(), 2);
    let tv = devices.iter().find(|d| d.name == "TV").unwrap();
    let tv_id_before = b.status().await.unwrap().device_id;
    a.sync_revoke_device(tv.id).await.unwrap();
    let st = b.sync_now().await;
    let st = match st {
        Ok(s) => s,
        Err(_) => b.sync_status().await.unwrap(),
    };
    assert!(!st.signed_in);
    assert!(st.last_error.unwrap().contains("signed out from another device"));
    assert_ne!(b.status().await.unwrap().device_id, tv_id_before, "the revoked id is retired");
    assert!(is_fav(&b, "nmock:2").await, "local library is untouched");
    // Signing in again registers as a new device.
    sign_in_device(&b, &server, "user-1").await;
    assert_eq!(a.sync_devices().await.unwrap().iter().filter(|d| d.revoked_at.is_none()).count(), 2);

    // Deleting the cloud copy signs everyone out but keeps each device's library.
    b.sync_now().await.unwrap();
    let st = a.sync_delete_cloud_data().await.unwrap();
    assert!(!st.signed_in);
    let _ = b.sync_now().await;
    let st = b.sync_status().await.unwrap();
    assert!(!st.signed_in);
    assert!(st.last_error.unwrap().contains("deleted"));
    assert!(is_fav(&b, "nmock:2").await);
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn tokens_refresh_and_expired_sign_ins_are_reported() {
    let server = server!();
    let addon = mock().await;
    // Access tokens this short are always "stale", so every call refreshes
    // (and the provider rotates the refresh token each time).
    server.oidc.set_token_ttl(Duration::from_secs(30));
    let (a, _) = device(&server, addon, "A").await;
    sign_in_browser(&a).await;
    for i in 1..=3 {
        a.set_favorite(MediaType::Movie, &id(&format!("nmock:{i}")), true).await.unwrap();
        let st = a.sync_now().await.unwrap();
        assert_eq!(st.phase, SyncPhase::Idle, "{:?}", st.last_error);
    }
    // The user signs out everywhere at the identity provider.
    server.oidc.revoke_refresh_tokens();
    let _ = a.sync_now().await;
    let st = a.sync_status().await.unwrap();
    assert!(!st.signed_in);
    assert!(st.last_error.unwrap().contains("expired"));
    server.cleanup().await;
}

/// A keystore that can be told to fail, as a locked or busy one does.
#[derive(Default)]
struct FlakySecrets {
    inner: MemorySecrets,
    failing: std::sync::atomic::AtomicBool,
}

impl SecretStore for FlakySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        if self.failing.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("the keystore is busy".into());
        }
        self.inner.get(key)
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.inner.set(key, value)
    }
    fn delete(&self, key: &str) {
        self.inner.delete(key)
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_keystore_that_fails_for_a_moment_does_not_sign_out() {
    let server = server!();
    let addon = mock().await;
    // Always "stale", so every call has to read the refresh token.
    server.oidc.set_token_ttl(Duration::from_secs(30));
    let (core, _) = core_with_fake().await;
    core.approve_host(&addon.to_string()).await.unwrap();
    let secrets = Arc::new(FlakySecrets::default());
    core.configure_sync(SyncPlatform { device_name: "A".into(), platform: "test".into(), secrets: secrets.clone() }).await.unwrap();
    core.sync_set_server(&server.url).await.unwrap();
    sign_in_browser(&core).await;
    core.sync_now().await.unwrap();

    secrets.failing.store(true, std::sync::atomic::Ordering::SeqCst);
    let st = core.sync_now().await.unwrap();
    assert!(st.signed_in, "{:?}", st.last_error);
    assert_eq!(st.phase, SyncPhase::Error);

    secrets.failing.store(false, std::sync::atomic::Ordering::SeqCst);
    let st = core.sync_now().await.unwrap();
    assert!(st.signed_in && st.phase == SyncPhase::Idle, "{:?}", st.last_error);

    // Gone for good is another matter.
    secrets.delete("sync.refresh_token");
    let _ = core.sync_now().await;
    assert!(!core.sync_status().await.unwrap().signed_in);
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_names_another_sign_in_provider_gets_a_sign_out_not_the_token() {
    let server = server!();
    let dir = std::env::temp_dir().join(format!("nimbus-pin-{}", uuid::Uuid::new_v4()));
    let secrets = Arc::new(MemorySecrets::default());
    let platform = || SyncPlatform { device_name: "A".into(), platform: "test".into(), secrets: secrets.clone() };
    let first = core_in(&dir).await;
    first.configure_sync(platform()).await.unwrap();
    first.sync_set_server(&server.url).await.unwrap();
    sign_in_browser(&first).await;
    first.sync_now().await.unwrap();

    let other = nimbus_test_fixtures::oidc::spawn_oidc("127.0.0.1:0".parse().unwrap()).await.unwrap();
    *server.advertised_issuer.lock().unwrap() = Some(other.issuer.clone());
    // The next run reads the configuration again.
    let second = core_in(&dir).await;
    second.configure_sync(platform()).await.unwrap();
    eventually(|| async { !second.sync_status().await.unwrap().signed_in }).await;
    let st = second.sync_status().await.unwrap();
    assert!(st.last_error.unwrap().contains("different sign-in provider"));
    assert_eq!(secrets.get("sync.refresh_token"), Ok(None));
    assert_eq!(other.refresh_tokens(), 0);
    server.cleanup().await;
    std::fs::remove_dir_all(dir).ok();
}

/// Phase 8 exit criterion: a database from the previous version is upgraded,
/// used offline, signed in and synchronized to another device.
#[tokio::test(flavor = "multi_thread")]
async fn an_upgraded_install_works_offline_then_syncs() {
    let server = server!();
    let addon = mock().await;
    let dir = std::env::temp_dir().join(format!("nimbus-upgrade-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    {
        // Schema 1, as 0.1.0 wrote it, with a favorite.
        let c = rusqlite::Connection::open(dir.join("nimbus.db")).unwrap();
        c.execute_batch(include_str!("../../../migrations/local/0001_init.sql")).unwrap();
        c.pragma_update(None, "user_version", 1).unwrap();
        let s = serde_json::json!({"id":"nmock:5","mediaType":"movie","name":"Old Favorite","poster":null,"releaseInfo":null,"rating":null,"genres":[],"description":null,"providerId":"x"});
        c.execute("INSERT INTO media_items VALUES ('nmock:5','movie','Old Favorite',?1,'2026-01-01T00:00:00+00:00')", [s.to_string()])
            .unwrap();
        c.execute("INSERT INTO favorites VALUES ('nmock:5','2026-01-01T00:00:00+00:00',1,NULL)", []).unwrap();
        c.execute("INSERT INTO sync_state (id, device_id) VALUES (1, ?1)", [uuid::Uuid::new_v4().to_string()]).unwrap();
    }
    let holder = std::sync::Arc::new(std::sync::Mutex::new(None));
    let h2 = holder.clone();
    let old = AppCore::start(&dir, move |sink| {
        let p = Arc::new(FakePlayer {
            sink,
            prepared: Default::default(),
            snap: Default::default(),
            prepare_ms: Default::default(),
            subtitles_later: Default::default(),
            subtitles: Default::default(),
            stop_fails: Default::default(),
        });
        *h2.lock().unwrap() = Some(p.clone());
        p
    })
    .await
    .unwrap();
    // Offline use first: add-on, another favorite.
    old.approve_host(&addon.to_string()).await.unwrap();
    old.install_provider(&format!("http://{addon}/stremio/manifest.json")).await.unwrap();
    old.set_favorite(MediaType::Movie, &id("nmock:1"), true).await.unwrap();
    old.configure_sync(SyncPlatform {
        device_name: "Upgraded".into(),
        platform: "test".into(),
        secrets: Arc::new(MemorySecrets::default()),
    })
    .await
    .unwrap();
    old.sync_set_server(&server.url).await.unwrap();
    sign_in_browser(&old).await;
    old.sync_now().await.unwrap();

    let (fresh, _) = device(&server, addon, "Fresh").await;
    sign_in_device(&fresh, &server, "user-1").await;
    fresh.sync_now().await.unwrap();
    assert!(is_fav(&fresh, "nmock:5").await, "data from before the upgrade synced");
    assert!(is_fav(&fresh, "nmock:1").await, "offline change synced");
    server.cleanup().await;
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_signed_out_computer_signs_back_in_only_with_the_password() {
    let server = server!();
    let addon = mock().await;
    let (laptop, _) = device(&server, addon, "Laptop").await;
    let (tv, _) = device(&server, addon, "TV").await;
    sign_in_browser(&laptop).await;
    sign_in_device(&tv, &server, "user-1").await;
    // auth_time has whole-second precision: let the laptop's sign-in be clearly before the sign-out.
    tokio::time::sleep(Duration::from_millis(1100)).await;

    let devices = tv.sync_devices().await.unwrap();
    let laptop_id = devices.iter().find(|d| d.name == "Laptop").unwrap().id;
    tv.sync_revoke_device(laptop_id).await.unwrap();
    let _ = laptop.sync_now().await;
    assert!(!laptop.sync_status().await.unwrap().signed_in);
    assert!(tv.sync_now().await.unwrap().signed_in, "the TV has a sign-in of its own and stays signed in");

    // The browser is still signed in to the ended session. Coming back through it without the password is refused...
    let LoginView::Browser { url } = laptop.sync_sign_in("browser").await.unwrap() else { panic!() };
    assert!(url.contains("prompt=login"), "a signed-out device asks for the password straight away: {url}");
    let skipped_password = url.replace("&prompt=login", "");
    reqwest::get(skipped_password).await.unwrap().text().await.unwrap();
    eventually_within(15, || async { laptop.sync_status().await.unwrap().phase != SyncPhase::SigningIn }).await;
    let st = laptop.sync_status().await.unwrap();
    assert!(!st.signed_in);
    assert!(st.last_error.as_deref().unwrap_or("").contains("enter your password"), "{:?}", st.last_error);

    // ...and entering the password gets it back in, as a new device.
    let LoginView::Browser { url } = laptop.sync_sign_in("browser").await.unwrap() else { panic!() };
    assert!(url.contains("prompt=login"));
    reqwest::get(url).await.unwrap().text().await.unwrap();
    signed_in(&laptop).await;
    let active: Vec<_> = tv.sync_devices().await.unwrap().into_iter().filter(|d| d.revoked_at.is_none()).collect();
    assert_eq!(active.len(), 2);
    assert!(active.iter().all(|d| d.id != laptop_id), "the old id stays retired");

    // Once back in, it signs in normally again.
    let LoginView::Browser { url } = laptop.sync_sign_in("browser").await.unwrap() else { panic!() };
    assert!(!url.contains("prompt=login"));
    laptop.sync_cancel_sign_in();
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn after_an_ordinary_sign_out_the_next_sign_in_just_works() {
    let server = server!();
    let addon = mock().await;
    let (laptop, _) = device(&server, addon, "Laptop").await;
    sign_in_browser(&laptop).await;
    assert_eq!(server.oidc.refresh_tokens(), 1);
    assert!(!laptop.sync_sign_out().await.unwrap().signed_in);
    assert_eq!(server.oidc.refresh_tokens(), 0, "a copy of the old sign-in is worthless");

    // Same browser, same session, and no password asked.
    sign_in_browser(&laptop).await;
    assert!(laptop.sync_now().await.unwrap().signed_in);
    let active = laptop.sync_devices().await.unwrap().into_iter().filter(|d| d.revoked_at.is_none()).count();
    assert_eq!(active, 1);
    server.cleanup().await;
}

async fn profile_id(core: &Arc<AppCore>, name: &str) -> Option<String> {
    core.profiles_view().profiles.into_iter().find(|p| p.name == name).map(|p| p.id)
}

#[tokio::test(flavor = "multi_thread")]
async fn extra_profiles_and_their_libraries_follow_the_account() {
    let server = server!();
    let addon = mock().await;
    let (desktop, fake_d) = device(&server, addon, "Desktop").await;
    let (tv, _fake_t) = device(&server, addon, "Living room TV").await;

    // Made offline, before signing in, with a PIN: the profile and its library upload once signed in.
    let kids = desktop.create_profile("Kids", Some("#22AA55".into()), Some("1234".into())).await.unwrap();
    desktop.select_profile(&kids.id, Some("1234".into())).await.unwrap();
    desktop.set_favorite(MediaType::Movie, &id("nmock:2"), true).await.unwrap();
    watch(&desktop, &fake_d, "nmock:1", 30_000).await;
    let mut s = desktop.settings().await.unwrap();
    s.theme = Theme::Light;
    desktop.set_settings(s).await.unwrap();
    desktop.select_profile("default", None).await.unwrap();
    desktop.set_favorite(MediaType::Series, &id("nmock:101"), true).await.unwrap();

    sign_in_browser(&desktop).await;
    desktop.sync_now().await.unwrap();
    sign_in_device(&tv, &server, "user-1").await;
    tv.sync_now().await.unwrap();

    let on_tv = tv.profiles_view().profiles.into_iter().find(|p| p.id == kids.id).expect("the profile reached the TV");
    assert_eq!((on_tv.name.as_str(), on_tv.color.as_str()), ("Kids", "#22AA55"));
    assert!(!on_tv.has_pin, "PINs stay on the device that set them");
    // The main profile has only its own title, and the kids' profile has its own.
    assert!(is_fav(&tv, "nmock:101").await && !is_fav(&tv, "nmock:2").await);
    assert!(tv.library().await.unwrap().continue_watching.is_empty());
    tv.select_profile(&kids.id, None).await.unwrap();
    assert!(is_fav(&tv, "nmock:2").await && !is_fav(&tv, "nmock:101").await);
    let cw = tv.library().await.unwrap().continue_watching;
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0].progress.position_ms, 30_000);
    assert_eq!(tv.settings().await.unwrap().theme, Theme::Light, "the profile's settings came along");

    // Changes made in the profile on the TV go back to the desktop's copy of it, not its main profile.
    tv.set_favorite(MediaType::Movie, &id("nmock:3"), true).await.unwrap();
    // And a profile made on the TV appears on the desktop.
    let guest = tv.create_profile("Guest", None, None).await.unwrap();
    tv.select_profile(&guest.id, None).await.unwrap();
    tv.set_favorite(MediaType::Movie, &id("nmock:1"), true).await.unwrap();
    tv.sync_now().await.unwrap();
    desktop.sync_now().await.unwrap();
    assert!(!is_fav(&desktop, "nmock:3").await, "not in the desktop's main profile");
    assert_eq!(profile_id(&desktop, "Guest").await.as_deref(), Some(guest.id.as_str()));
    desktop.select_profile(&kids.id, Some("1234".into())).await.unwrap();
    assert!(is_fav(&desktop, "nmock:3").await && is_fav(&desktop, "nmock:2").await);
    assert!(desktop.profiles_view().profiles.iter().any(|p| p.id == kids.id && p.has_pin), "the desktop keeps its PIN");

    // Renames follow; deleting a profile removes it (and its library) everywhere.
    desktop.select_profile("default", None).await.unwrap();
    desktop.update_profile(&kids.id, Some("Little ones".into()), None).await.unwrap();
    desktop.delete_profile(&guest.id, None).await.unwrap();
    desktop.sync_now().await.unwrap();
    tv.sync_now().await.unwrap();
    assert_eq!(profile_id(&tv, "Little ones").await.as_deref(), Some(kids.id.as_str()));
    assert!(profile_id(&tv, "Guest").await.is_none(), "deleted everywhere");
    assert_eq!(tv.profiles_view().active_id, "default", "the TV left the deleted profile it was using");
    assert!(is_fav(&tv, "nmock:101").await);

    // Nothing is left waiting on either side.
    tv.sync_now().await.unwrap();
    desktop.sync_now().await.unwrap();
    assert_eq!(desktop.sync_status().await.unwrap().pending, 0);
    assert_eq!(tv.sync_status().await.unwrap().pending, 0);
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_profile_that_arrives_after_its_library_still_gets_it() {
    let server = server!();
    let addon = mock().await;
    let (desktop, _) = device(&server, addon, "Desktop").await;
    sign_in_browser(&desktop).await;
    let kids = desktop.create_profile("Kids", None, None).await.unwrap();
    desktop.select_profile(&kids.id, None).await.unwrap();
    desktop.set_favorite(MediaType::Movie, &id("nmock:2"), true).await.unwrap();
    desktop.select_profile("default", None).await.unwrap();
    desktop.sync_now().await.unwrap();

    // More than a page of other changes, and only then a rename: the server lists the profile by its latest change.
    let http = reqwest::Client::new();
    let token = server.oidc.access_token("user-1", nimbus_test_fixtures::oidc::TEST_AUDIENCE, Duration::from_secs(600));
    let me = uuid::Uuid::new_v4();
    let post = |path: &str, body: serde_json::Value| {
        let req = http.post(format!("{}{path}", server.url)).bearer_auth(&token).header("x-nimbus-device", me.to_string()).json(&body);
        async move {
            let r = req.send().await.unwrap();
            assert!(r.status().is_success(), "{:?}", r.text().await);
        }
    };
    post("/v1/devices/register", serde_json::json!({"deviceId": me, "name": "Busy", "platform": "test"})).await;
    for batch in 0..6 {
        let ops: Vec<_> = (0..100)
            .map(|n| {
                serde_json::json!({"operationId": uuid::Uuid::new_v4(), "op": {"kind": "favorite", "favorite": true, "at": chrono::Utc::now(),
                    "media": {"id": format!("nmock:9{batch}{n:03}"), "mediaType": "movie", "name": "Filler"}}})
            })
            .collect();
        post("/v1/sync/changes", serde_json::json!({ "operations": ops })).await;
    }
    desktop.update_profile(&kids.id, Some("Little ones".into()), None).await.unwrap();
    desktop.sync_now().await.unwrap();

    let (tv, _) = device(&server, addon, "TV").await;
    sign_in_device(&tv, &server, "user-1").await;
    tv.sync_now().await.unwrap();
    assert_eq!(tv.library().await.unwrap().favorites.len(), 600);
    tv.select_profile(&kids.id, None).await.unwrap();
    assert!(is_fav(&tv, "nmock:2").await, "the profile's library wasn't left behind");
    server.cleanup().await;
}

// ───────────────────── Extension vault ─────────────────────

const VAULT_PASS: &str = "correct-horse-battery-staple-vault-pass";

/// A device with no extensions of its own, set up for `server`.
async fn bare(core: &Arc<AppCore>, server: &TestServer, name: &str) {
    core.configure_sync(SyncPlatform { device_name: name.into(), platform: "test".into(), secrets: Arc::new(MemorySecrets::default()) })
        .await
        .unwrap();
    core.sync_set_server(&server.url).await.unwrap();
}

async fn install(core: &Arc<AppCore>, addon: SocketAddr) {
    core.approve_host(&addon.to_string()).await.unwrap();
    core.install_provider(&format!("http://{addon}/stremio/manifest.json")).await.unwrap();
}

/// What a brand new device finds in the account's vault: the LAN hosts it is asked to approve.
async fn hosts_in_the_vault(server: &TestServer) -> Vec<String> {
    let (core, _) = core_with_fake().await;
    bare(&core, server, "Auditor").await;
    sign_in_device(&core, server, "user-1").await;
    core.sync_now().await.unwrap();
    core.vault_unlock(VAULT_PASS).await.unwrap().pending_local_hosts
}

#[tokio::test(flavor = "multi_thread")]
async fn vault_enable_pulls_before_the_first_upload() {
    let server = server!();
    let addon = mock().await;
    let (a, _) = core_with_fake().await;
    let (b, _) = core_with_fake().await;
    bare(&a, &server, "A").await;
    bare(&b, &server, "B").await;
    install(&a, addon).await;
    sign_in_browser(&a).await;
    sign_in_device(&b, &server, "user-1").await;
    b.sync_now().await.unwrap();

    a.vault_enable(VAULT_PASS).await.unwrap();
    a.sync_now().await.unwrap();
    // B has not polled since, so it doesn't know there is a vault.
    b.vault_enable(VAULT_PASS).await.unwrap();
    b.sync_now().await.unwrap();

    assert_eq!(hosts_in_the_vault(&server).await, vec![addon.to_string()], "B's empty list replaced the vault");
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn vault_reaches_a_device_that_synced_past_it_on_an_older_version() {
    let server = server!();
    let addon = mock().await;
    let dir = std::env::temp_dir().join(format!("nimbus-vault-old-{}", uuid::Uuid::new_v4()));
    let (a, _) = core_with_fake().await;
    bare(&a, &server, "A").await;
    install(&a, addon).await;
    sign_in_browser(&a).await;
    a.vault_enable(VAULT_PASS).await.unwrap();
    a.sync_now().await.unwrap();

    let b = core_in(&dir).await;
    bare(&b, &server, "B").await;
    sign_in_device(&b, &server, "user-1").await;
    b.sync_now().await.unwrap();
    // What an older version leaves behind: the cursor is past the vault record and the record was never stored.
    // (It also never wrote the marker a fixed version would.)
    let c = rusqlite::Connection::open(dir.join("nimbus.db")).unwrap();
    assert_eq!(c.execute("DELETE FROM extension_vault", []).unwrap(), 1);
    c.execute("DELETE FROM user_preferences WHERE key = 'sync.vault_pulled'", []).unwrap();
    drop(c);

    b.sync_now().await.unwrap();
    assert!(b.vault_status().await.unwrap().has_remote, "B never reads the vault again");
    server.cleanup().await;
    std::fs::remove_dir_all(dir).ok();
}

#[tokio::test(flavor = "multi_thread")]
async fn vault_keeps_a_lan_extension_a_device_has_not_approved() {
    let server = server!();
    let lan = mock().await;
    let other = mock().await;
    let (a, _) = core_with_fake().await;
    let (b, _) = core_with_fake().await;
    bare(&a, &server, "A").await;
    bare(&b, &server, "B").await;
    install(&a, lan).await;
    sign_in_browser(&a).await;
    a.vault_enable(VAULT_PASS).await.unwrap();
    a.sync_now().await.unwrap();

    sign_in_device(&b, &server, "user-1").await;
    b.sync_now().await.unwrap();
    assert_eq!(b.vault_unlock(VAULT_PASS).await.unwrap().pending_local_hosts, vec![lan.to_string()]);
    // Any change on B re-encrypts its list.
    install(&b, other).await;
    b.sync_now().await.unwrap();

    let hosts = hosts_in_the_vault(&server).await;
    assert!(hosts.contains(&lan.to_string()), "the skipped extension was dropped from the vault: {hosts:?}");
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn vault_removal_reaches_other_devices() {
    let server = server!();
    let addon = mock().await;
    let (a, _) = core_with_fake().await;
    let (b, _) = core_with_fake().await;
    bare(&a, &server, "A").await;
    bare(&b, &server, "B").await;
    install(&a, addon).await;
    sign_in_browser(&a).await;
    a.vault_enable(VAULT_PASS).await.unwrap();
    a.sync_now().await.unwrap();

    b.approve_host(&addon.to_string()).await.unwrap();
    sign_in_device(&b, &server, "user-1").await;
    b.sync_now().await.unwrap();
    b.vault_unlock(VAULT_PASS).await.unwrap();
    assert_eq!(b.list_providers().len(), 1);

    a.remove_provider(&a.list_providers()[0].manifest.id).await.unwrap();
    a.sync_now().await.unwrap();
    b.sync_now().await.unwrap();

    assert!(b.list_providers().is_empty(), "the removal never reached B");
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn vault_changes_made_on_two_devices_at_once_both_survive() {
    let server = server!();
    let (one, two) = (mock().await, mock().await);
    let (a, _) = core_with_fake().await;
    let (b, _) = core_with_fake().await;
    bare(&a, &server, "A").await;
    bare(&b, &server, "B").await;
    sign_in_browser(&a).await;
    a.vault_enable(VAULT_PASS).await.unwrap();
    a.sync_now().await.unwrap();
    sign_in_device(&b, &server, "user-1").await;
    b.sync_now().await.unwrap();
    b.vault_unlock(VAULT_PASS).await.unwrap();

    // Neither has seen the other's change when it makes its own.
    install(&a, one).await;
    install(&b, two).await;
    for _ in 0..2 {
        a.sync_now().await.unwrap();
        b.sync_now().await.unwrap();
    }

    let mut hosts = hosts_in_the_vault(&server).await;
    hosts.sort();
    let mut expected = vec![one.to_string(), two.to_string()];
    expected.sort();
    assert_eq!(hosts, expected);
    server.cleanup().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_vault_needs_a_passphrase_of_twelve_characters() {
    let server = server!();
    let (a, _) = core_with_fake().await;
    bare(&a, &server, "A").await;
    sign_in_browser(&a).await;
    let err = a.vault_enable("elevenchars").await.unwrap_err();
    assert!(err.message.contains("at least 12"), "{}", err.message);
    assert!(!a.vault_status().await.unwrap().has_remote);
    assert!(a.vault_enable("twelve-chars").await.unwrap().has_remote);
    server.cleanup().await;
}
