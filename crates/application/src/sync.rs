//! Account sync: sign-in, the background sync loop, and the commands the UI
//! calls. Everything here is optional; with sync off the app is unchanged.
//!
//! One cycle pushes the outbox (oldest first, compacted to the latest change
//! per record), then pulls changes after the saved cursor and merges them
//! into the local database. Cycles run shortly after a local change, every
//! minute while signed in, and with exponential backoff (plus jitter) after
//! network errors. Tokens: the refresh token lives in the platform's secret
//! store (Windows Credential Manager, macOS Keychain, Secret Service, Android
//! Keystore); access tokens only in memory.

use crate::settings::{LOCAL_ONLY_FIELDS, SETTINGS_KEY, stored_sync_fields};
use crate::{AppCore, AppError, AppEvent, AppResult, ErrorCode};
use chrono::{DateTime, Utc};
use nimbus_local_store::{OutboxEntry, Store};
use nimbus_sync_client::{ServerInfo, SyncClient, SyncError, TokenSet, qr_rows};
use nimbus_sync_protocol::{
    DeviceInfo, FEATURE_COLLECTIONS, FEATURE_PROFILES, FEATURE_VAULT, OpStatus, Operation, PushOp, PushRequest, Record, RegisterDevice,
    SyncMedia, clean_title,
};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

use crate::vault::VAULT_PULLED_KEY;

/// Local-only preference holding the sync configuration (never synced).
const SYNC_KEY: &str = "sync";
/// Local-only flag: every profile's library has been queued for upload and the account re-read since this device
/// started syncing profiles (set once per sign-in; see `start_profile_sync`).
const PROFILE_SYNC_KEY: &str = "sync.profiles";
/// Profiles whose records were passed over because this device didn't have them, since it last read the account from the
/// start. The cursor is past those records, so once such a profile does turn up, the account has to be read again.
const SKIPPED_PROFILES_KEY: &str = "sync.skippedProfiles";
const REFRESH_SECRET: &str = "sync.refresh_token";
const BATCH: usize = 200;
const POLL: Duration = Duration::from_secs(60);
const DEBOUNCE: Duration = Duration::from_secs(2);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(600);

/// Where the platform keeps secrets (implemented per platform).
pub trait SecretStore: Send + Sync {
    /// `Ok(None)` means there is no such secret. An error means the store couldn't answer just now (locked, busy, not
    /// running): the secret may well still be there, so the caller tries again later rather than giving it up.
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str);
}

// The platform keystore can block (the OS keyring waits on an unlock prompt or a slow daemon), so it is never called
// on an async worker directly.
async fn secret_get(s: &Arc<dyn SecretStore>, key: &'static str) -> Result<Option<String>, String> {
    let s = s.clone();
    tokio::task::spawn_blocking(move || s.get(key)).await.map_err(|e| e.to_string())?
}

async fn secret_set(s: &Arc<dyn SecretStore>, key: &'static str, value: String) -> Result<(), String> {
    let s = s.clone();
    tokio::task::spawn_blocking(move || s.set(key, &value)).await.map_err(|e| e.to_string())?
}

async fn secret_delete(s: &Arc<dyn SecretStore>, key: &'static str) {
    let s = s.clone();
    let _ = tokio::task::spawn_blocking(move || s.delete(key)).await;
}

/// Secrets in memory only (tests; platforms without a keystore sign in each launch).
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().get(key).cloned())
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.lock().insert(key.into(), value.into());
        Ok(())
    }
    fn delete(&self, key: &str) {
        {
            let mut m = self.0.lock();
            m.remove(key);
        }
    }
}

/// What the shell tells the core about this device.
pub struct SyncPlatform {
    /// Shown in the account's device list, e.g. "Living room TV".
    pub device_name: String,
    /// e.g. `windows`, `linux`, `android-tv`.
    pub platform: String,
    pub secrets: Arc<dyn SecretStore>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct SyncPrefs {
    server_url: Option<String>,
    info: Option<ServerInfo>,
    signed_in: bool,
    account_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LoginView {
    /// Open `url` in the system browser; the app hears back on a loopback port.
    #[serde(rename_all = "camelCase")]
    Browser { url: String },
    /// Show the code (and the QR code) and wait for approval on another device.
    #[serde(rename_all = "camelCase")]
    Device {
        user_code: String,
        verification_uri: String,
        verification_uri_complete: Option<String>,
        /// Rows of `'1'`/`'0'` modules for the QR code.
        qr: Vec<String>,
        expires_at: DateTime<Utc>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SyncPhase {
    Off,
    SigningIn,
    Syncing,
    Idle,
    Error,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncStatusView {
    /// False when the shell hasn't set up sync (no secret store).
    pub available: bool,
    pub server_url: Option<String>,
    pub signed_in: bool,
    pub account_name: Option<String>,
    pub phase: SyncPhase,
    pub last_sync_at: Option<String>,
    pub last_error: Option<String>,
    /// Local changes not yet on the server.
    pub pending: i64,
    pub login: Option<LoginView>,
    pub supports_browser: bool,
    pub supports_device: bool,
    pub device_name: Option<String>,
}

pub(crate) struct SyncRuntime {
    platform: Option<SyncPlatform>,
    client: SyncClient,
    tokens: Option<TokenSet>,
    phase: SyncPhase,
    last_error: Option<String>,
    login: Option<(LoginView, tokio::task::AbortHandle)>,
    engine: bool,
    /// Sync was (re)started while the engine was already running: it shouldn't sit out an earlier failure's delay.
    restart: bool,
    /// The last sign-in was refused because it continued a session that was signed out from another device: the next
    /// browser sign-in asks the identity provider for the password instead of reusing the browser's session.
    ask_password: bool,
    /// The server's configuration was read again this run, so a server upgraded since sign-in (new features such as
    /// profiles) is noticed without signing in again.
    config_refreshed: bool,
}

impl Default for SyncRuntime {
    fn default() -> Self {
        Self {
            platform: None,
            client: SyncClient::new(),
            tokens: None,
            phase: SyncPhase::Off,
            last_error: None,
            login: None,
            engine: false,
            restart: false,
            ask_password: false,
            config_refreshed: false,
        }
    }
}

/// Shown when a sign-in continues a session that was ended from another device.
const SESSION_REVOKED_MESSAGE: &str = "This sign-in was ended from another device. Sign in again and enter your password to confirm \
     it's you. (For a TV code, first sign out in the browser you approve it with.)";

fn sync_err(e: SyncError) -> AppError {
    if e == SyncError::SessionRevoked {
        return AppError::new(ErrorCode::Provider, SESSION_REVOKED_MESSAGE);
    }
    let code = match e {
        SyncError::Network(_) => ErrorCode::Network,
        SyncError::Config(_) => ErrorCode::Invalid,
        _ => ErrorCode::Provider,
    };
    AppError::new(code, e.to_string())
}

fn backoff(attempt: u32) -> Duration {
    let base = 2u64.saturating_pow(attempt.min(8)).min(300);
    // ±50% jitter so many devices don't retry in lockstep.
    let mut b = [0u8; 1];
    let _ = getrandom::getrandom(&mut b);
    let factor = 0.5 + (b[0] as f64 / 255.0);
    Duration::from_secs_f64((base as f64 * factor).max(1.0))
}

impl AppCore {
    fn rt(&self) -> parking_lot::MutexGuard<'_, SyncRuntime> {
        self.sync.lock()
    }

    async fn sync_prefs(&self) -> AppResult<SyncPrefs> {
        Ok(self.db(|s| s.get_pref::<SyncPrefs>(SYNC_KEY)).await?.unwrap_or_default())
    }

    async fn save_sync_prefs(&self, p: SyncPrefs) -> AppResult<()> {
        let signed_in = p.signed_in;
        self.db(move |s| s.set_pref(SYNC_KEY, &p, false)).await?;
        self.sync_signed_in.send_replace(signed_in);
        Ok(())
    }

    /// Replace only the saved server configuration, in one step: writing back a copy of the other preferences read
    /// earlier could undo a sign-out made in between.
    async fn save_server_info(&self, info: ServerInfo) -> AppResult<()> {
        self.db(move |s| {
            let mut prefs = s.get_pref::<SyncPrefs>(SYNC_KEY)?.unwrap_or_default();
            prefs.info = Some(info);
            s.set_pref(SYNC_KEY, &prefs, false)
        })
        .await
    }

    fn emit_sync(&self) {
        self.emit(AppEvent::SyncChanged);
    }

    /// Called by the shell once at startup. Resumes syncing if signed in.
    pub async fn configure_sync(self: &Arc<Self>, platform: SyncPlatform) -> AppResult<()> {
        self.rt().platform = Some(platform);
        // Personal media server providers (Jellyfin) keep their tokens in the OS SecretStore.
        if let Err(e) = self.reload_providers_async().await {
            tracing::warn!("could not reload providers after configuring secret store: {}", e.message);
        }
        if self.sync_prefs().await?.signed_in {
            self.sync_signed_in.send_replace(true);
            self.rt().phase = SyncPhase::Idle;
            self.start_sync_engine();
        }
        Ok(())
    }

    /// Note a local change: sync it soon.
    pub(crate) fn sync_poke(&self) {
        self.sync_wake.notify_one();
    }

    /// Access the platform's secret store (used by the encrypted extension vault).
    pub(crate) fn sync_platform_secrets(&self) -> Option<Arc<dyn SecretStore>> {
        self.rt().platform.as_ref().map(|p| p.secrets.clone())
    }

    /// Reuse the sync client, token refresh, and device id for Nimbus Connect presence.
    pub(crate) fn connect_sync_client(&self) -> SyncClient {
        self.rt().client.clone()
    }

    pub(crate) async fn connect_sync_auth(&self) -> AppResult<(ServerInfo, String, Uuid)> {
        self.authed().await
    }

    pub(crate) async fn connect_sync_auth_refresh(&self) -> AppResult<(ServerInfo, String, Uuid)> {
        self.authed_inner(true).await
    }

    pub(crate) fn connect_platform_info(&self) -> (String, String) {
        let rt = self.rt();
        match &rt.platform {
            Some(p) => (p.device_name.clone(), p.platform.clone()),
            None => ("Nimbus".into(), std::env::consts::OS.into()),
        }
    }

    pub async fn sync_status(&self) -> AppResult<SyncStatusView> {
        let prefs = self.sync_prefs().await?;
        let (snap, mut pending) = self.db(|s| Ok((s.sync_snapshot()?, s.outbox_len()?))).await?;
        // Other profiles' changes count once this server syncs them (until then they wait without being "pending").
        if prefs.signed_in && prefs.info.as_ref().is_some_and(|i| i.config.supports(FEATURE_PROFILES)) {
            for id in self.extra_profile_ids_blocking().await {
                if let Ok(store) = self.store_for_profile_blocking(&id).await {
                    pending += Self::run_on(store, |s| s.outbox_len()).await.unwrap_or(0);
                }
            }
        }
        let rt = self.rt();
        Ok(SyncStatusView {
            available: rt.platform.is_some(),
            server_url: prefs.server_url,
            signed_in: prefs.signed_in,
            account_name: prefs.account_name,
            phase: rt.phase,
            last_sync_at: snap.last_success_at,
            last_error: rt.last_error.clone(),
            pending: if prefs.signed_in { pending } else { 0 },
            login: rt.login.as_ref().map(|(v, _)| v.clone()),
            supports_browser: prefs.info.as_ref().is_some_and(|i| i.supports_browser()),
            supports_device: prefs.info.as_ref().is_some_and(|i| i.supports_device()),
            device_name: rt.platform.as_ref().map(|p| p.device_name.clone()),
        })
    }

    /// Point the app at a sync server (checks it and its identity provider).
    pub async fn sync_set_server(&self, url: &str) -> AppResult<SyncStatusView> {
        let mut prefs = self.sync_prefs().await?;
        if prefs.signed_in {
            return Err(AppError::invalid("sign out before changing the sync server"));
        }
        let client = self.rt().client.clone();
        let info = client.discover(url).await.map_err(sync_err)?;
        // A sign-in under way is for the old server: drop it, and what was learned about that server's sessions.
        self.sync_cancel_sign_in();
        prefs.server_url = Some(info.base.clone());
        prefs.info = Some(info);
        self.save_sync_prefs(prefs).await?;
        {
            let mut rt = self.rt();
            rt.last_error = None;
            rt.ask_password = false;
            rt.config_refreshed = false;
        }
        self.emit_sync();
        self.sync_status().await
    }

    /// Start signing in. `method` is `browser` (desktop) or `device` (TV:
    /// approve with a code on another device). Completes in the background;
    /// watch for `syncChanged`.
    pub async fn sync_sign_in(self: &Arc<Self>, method: &str) -> AppResult<LoginView> {
        let prefs = self.sync_prefs().await?;
        let info = prefs.info.clone().ok_or_else(|| AppError::invalid("set a sync server first"))?;
        if self.rt().platform.is_none() {
            return Err(AppError::invalid("sync isn't available in this build"));
        }
        self.sync_cancel_sign_in();
        let client = self.rt().client.clone();
        let core = self.clone();
        let (view, task) = match method {
            "browser" => {
                let ask_password = self.rt().ask_password;
                let login = client.start_browser_login(&info, ask_password).await.map_err(sync_err)?;
                let view = LoginView::Browser { url: login.authorize_url.clone() };
                let info2 = info.clone();
                let task = tokio::spawn(async move {
                    let r = client.finish_browser_login(&info2, login, LOGIN_TIMEOUT).await;
                    core.finish_sign_in(info2, r).await;
                });
                (view, task)
            }
            "device" => {
                let login = client.start_device_login(&info).await.map_err(sync_err)?;
                let qr_text = login.verification_uri_complete.clone().unwrap_or_else(|| login.verification_uri.clone());
                let view = LoginView::Device {
                    user_code: login.user_code.clone(),
                    verification_uri: login.verification_uri.clone(),
                    verification_uri_complete: login.verification_uri_complete.clone(),
                    qr: qr_rows(&qr_text),
                    expires_at: login.expires_at,
                };
                let info2 = info.clone();
                let task = tokio::spawn(async move {
                    let r = client.finish_device_login(&info2, &login).await;
                    core.finish_sign_in(info2, r).await;
                });
                (view, task)
            }
            other => return Err(AppError::invalid(format!("unknown sign-in method {other:?}"))),
        };
        {
            let mut rt = self.rt();
            rt.login = Some((view.clone(), task.abort_handle()));
            rt.phase = SyncPhase::SigningIn;
            rt.last_error = None;
        }
        self.emit_sync();
        Ok(view)
    }

    /// The page a sign-in under way is waiting on: the identity provider (browser) or the approval page (device).
    /// The UI asks to open this instead of passing a URL, so it can't make the app open anything else.
    pub fn sync_login_url(&self) -> Option<String> {
        match self.rt().login.as_ref().map(|(v, _)| v)? {
            LoginView::Browser { url } => Some(url.clone()),
            LoginView::Device { verification_uri, verification_uri_complete, .. } => {
                Some(verification_uri_complete.clone().unwrap_or_else(|| verification_uri.clone()))
            }
        }
    }

    pub fn sync_cancel_sign_in(&self) {
        let had = {
            let mut rt = self.rt();
            let had = rt.login.take().map(|(_, h)| h.abort()).is_some();
            if had && rt.phase == SyncPhase::SigningIn {
                rt.phase = SyncPhase::Off;
            }
            had
        };
        if had {
            self.emit_sync();
        }
    }

    async fn finish_sign_in(self: &Arc<Self>, info: ServerInfo, result: Result<TokenSet, SyncError>) {
        let outcome = match result {
            Ok(tokens) => self.complete_sign_in(info, tokens).await,
            Err(e) => Err(sync_err(e)),
        };
        {
            let mut rt = self.rt();
            rt.login = None;
            match &outcome {
                Ok(()) => {
                    rt.phase = SyncPhase::Idle;
                    rt.last_error = None;
                }
                Err(e) => {
                    rt.phase = SyncPhase::Off;
                    rt.last_error = Some(e.message.clone());
                }
            }
        }
        self.emit_sync();
        if outcome.is_ok() {
            self.start_sync_engine();
        }
    }

    async fn complete_sign_in(&self, info: ServerInfo, tokens: TokenSet) -> AppResult<()> {
        let refresh = tokens.refresh_token.clone().ok_or_else(|| {
            AppError::new(ErrorCode::Provider, "the identity provider didn't issue a refresh token (enable offline_access for this client)")
        })?;
        let (secrets, name, platform, client) = {
            let rt = self.rt();
            let p = rt.platform.as_ref().ok_or_else(|| AppError::invalid("sync isn't available"))?;
            (p.secrets.clone(), p.device_name.clone(), p.platform.clone(), rt.client.clone())
        };
        // Register; a revoked id from an earlier session is replaced with a fresh one.
        let mut device = self.sync_device_id().await?;
        let reg =
            |d: Uuid| RegisterDevice { device_id: d, name: name.clone(), platform: platform.clone(), id_token: tokens.id_token.clone() };
        let registered = match client.register(&info, &tokens.access_token, &reg(device)).await {
            Err(SyncError::DeviceRevoked) => {
                device = Uuid::parse_str(&self.db(|s| s.rotate_device_id()).await?).map_err(|e| AppError::invalid(e.to_string()))?;
                client.register(&info, &tokens.access_token, &reg(device)).await
            }
            other => other,
        };
        // The browser was still signed in to a session another device ended: the next try asks for the password
        // (and keeps asking until a sign-in gets through).
        match &registered {
            Err(SyncError::SessionRevoked) => self.rt().ask_password = true,
            Ok(_) => self.rt().ask_password = false,
            Err(_) => {}
        }
        registered.map_err(sync_err)?;
        nimbus_local_store::set_clock_offset(client.clock_offset());
        let account = client.account(&info, &tokens.access_token, device).await.map_err(sync_err)?;
        secret_set(&secrets, REFRESH_SECRET, refresh.to_string())
            .await
            .map_err(|e| AppError::new(ErrorCode::Storage, format!("can't save the sign-in: {e}")))?;
        self.rt().tokens = Some(tokens);
        // Merge this device's whole library into the account.
        self.db(|s| {
            let fields = stored_sync_fields(s)?;
            read_from_the_start(s)?;
            s.set_pref(PROFILE_SYNC_KEY, &false, false)?;
            s.set_pref(VAULT_PULLED_KEY, &false, false)?;
            s.enqueue_full_upload(&fields)
        })
        .await?;
        let mut prefs = self.sync_prefs().await?;
        prefs.signed_in = true;
        prefs.account_name = account.display_name;
        prefs.info = Some(info);
        self.save_sync_prefs(prefs).await
    }

    async fn sync_device_id(&self) -> AppResult<Uuid> {
        let id = self.db(|s| s.device_id()).await?;
        Uuid::parse_str(&id).map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))
    }

    /// Sign out on this device. Local data stays. `reason` is shown if set.
    async fn local_sign_out(&self, reason: Option<String>, rotate_device: bool) -> AppResult<()> {
        self.sync_cancel_sign_in();
        let secrets = self.rt().platform.as_ref().map(|p| p.secrets.clone());
        if let Some(s) = secrets {
            secret_delete(&s, REFRESH_SECRET).await;
        }
        let mut prefs = self.sync_prefs().await?;
        prefs.signed_in = false;
        prefs.account_name = None;
        self.save_sync_prefs(prefs).await?;
        if rotate_device {
            self.db(|s| s.rotate_device_id()).await?;
        }
        self.db(|s| {
            s.set_pref(PROFILE_SYNC_KEY, &false, false)?;
            s.set_pref(VAULT_PULLED_KEY, &false, false)
        })
        .await?;
        {
            let mut rt = self.rt();
            rt.tokens = None;
            rt.phase = SyncPhase::Off;
            rt.last_error = reason;
            rt.config_refreshed = false; // the next account or server is read afresh
        }
        self.emit_sync();
        Ok(())
    }

    pub async fn sync_sign_out(&self) -> AppResult<SyncStatusView> {
        // Let a sync that is under way finish, and start no other: it would find this device revoked, take that for
        // another device's doing, and drop the sign-in before it has been handed back. One stuck on the network
        // doesn't hold up signing out for long.
        let _cycle = tokio::time::timeout(Duration::from_secs(10), self.sync_cycle_lock.lock()).await;
        let client = self.rt().client.clone();
        // Best effort: remove this device from the account's list...
        if let Ok((info, token, device)) = self.authed().await {
            let _ = tokio::time::timeout(Duration::from_secs(5), client.revoke(&info, &token, device, device)).await;
        }
        // ...and have the provider void the sign-in it kept, which the server doesn't do for a device's own sign-out.
        let secrets = self.rt().platform.as_ref().map(|p| p.secrets.clone());
        if let (Some(info), Some(secrets)) = (self.sync_prefs().await?.info, secrets) {
            let _guard = self.sync_token_lock.lock().await; // a refresh under way may be replacing it
            if let Ok(Some(refresh)) = secret_get(&secrets, REFRESH_SECRET).await {
                match tokio::time::timeout(Duration::from_secs(5), client.revoke_refresh_token(&info, &refresh)).await {
                    Ok(Ok(())) => {}
                    Ok(Err(e)) => tracing::warn!("the identity provider didn't take back the sign-in: {e}"),
                    Err(_) => tracing::warn!("the identity provider didn't take back the sign-in in time"),
                }
            }
        }
        self.local_sign_out(None, true).await?;
        self.sync_status().await
    }

    /// A fresh access token (refreshing if needed) plus what goes with it.
    async fn authed(&self) -> AppResult<(ServerInfo, String, Uuid)> {
        self.authed_inner(false).await
    }

    async fn authed_inner(&self, force_refresh: bool) -> AppResult<(ServerInfo, String, Uuid)> {
        let prefs = self.sync_prefs().await?;
        let info = prefs.info.filter(|_| prefs.signed_in).ok_or_else(|| AppError::invalid("not signed in to sync"))?;
        let device = self.sync_device_id().await?;
        let _guard = self.sync_token_lock.lock().await;
        let (current, secrets, client) = {
            let rt = self.rt();
            (rt.tokens.clone(), rt.platform.as_ref().map(|p| p.secrets.clone()), rt.client.clone())
        };
        if let Some(t) = current.filter(|t| !t.stale() && !force_refresh) {
            return Ok((info, t.access_token, device));
        }
        let secrets = secrets.ok_or_else(|| AppError::invalid("sync isn't available"))?;
        // Only a store that says the sign-in is gone signs the user out; one that can't be read is tried again.
        let stored = secret_get(&secrets, REFRESH_SECRET)
            .await
            .map_err(|e| AppError::new(ErrorCode::Storage, format!("can't read the saved sign-in: {e}")))?;
        let Some(refresh) = stored else {
            self.local_sign_out(Some("Sign in again to keep syncing.".into()), false).await?;
            return Err(AppError::new(ErrorCode::Provider, "not signed in to sync"));
        };
        match client.refresh(&info, &refresh).await {
            Ok(t) => {
                if let Some(r) = &t.refresh_token
                    && *r != refresh
                {
                    secret_set(&secrets, REFRESH_SECRET, r.clone()).await.map_err(|e| AppError::new(ErrorCode::Storage, e))?;
                }
                let token = t.access_token.clone();
                self.rt().tokens = Some(t);
                Ok((info, token, device))
            }
            Err(SyncError::SignInExpired) => {
                self.local_sign_out(Some("Your sign-in expired. Sign in again to keep syncing.".into()), false).await?;
                Err(sync_err(SyncError::SignInExpired))
            }
            Err(e) => Err(sync_err(e)),
        }
    }

    /// Run an API call, refreshing the access token once if it was refused.
    async fn with_auth<T, F, Fut>(&self, f: F) -> AppResult<T>
    where
        F: Fn(SyncClient, ServerInfo, String, Uuid) -> Fut,
        Fut: std::future::Future<Output = Result<T, SyncError>>,
    {
        let client = self.rt().client.clone();
        let (info, token, device) = self.authed().await?;
        match f(client.clone(), info, token, device).await {
            Err(SyncError::Unauthorized) => {
                let (info, token, device) = self.authed_inner(true).await?;
                f(client, info, token, device).await.map_err(sync_err)
            }
            other => other.map_err(sync_err),
        }
    }

    async fn handle_fatal(&self, e: &SyncError) -> AppResult<bool> {
        let reason = match e {
            SyncError::DeviceRevoked => "This device was signed out from another device.",
            SyncError::SessionRevoked => SESSION_REVOKED_MESSAGE,
            SyncError::DeviceNotRegistered => "The cloud copy of your library was deleted. Sign in again to start syncing.",
            _ => return Ok(false),
        };
        // The browser may still be signed in to the session that was ended, which the server won't take again
        // without the password: ask for it straight away rather than after one refused try.
        if matches!(e, SyncError::DeviceRevoked | SyncError::SessionRevoked) {
            self.rt().ask_password = true;
        }
        self.local_sign_out(Some(reason.into()), true).await?;
        Ok(true)
    }

    // ───────────────────────────── the loop ─────────────────────────────

    fn start_sync_engine(self: &Arc<Self>) {
        {
            let mut rt = self.rt();
            if rt.engine {
                rt.restart = true;
                self.sync_poke();
                return;
            }
            rt.engine = true;
        }
        let core = self.clone();
        tokio::spawn(async move {
            let mut failures = 0u32;
            let mut delay = Duration::ZERO;
            // A cycle that ends the engine while still signed in must not restart it at once, or it would spin.
            let mut stopped_while_signed_in = false;
            loop {
                if core.wait_for_next_cycle(delay, failures > 0).await {
                    failures = 0;
                }
                if !core.sync_prefs().await.map(|p| p.signed_in).unwrap_or(false) {
                    break;
                }
                match core.sync_cycle().await {
                    Ok(()) => {
                        failures = 0;
                        delay = POLL;
                    }
                    Err(CycleError::Stopped) => {
                        stopped_while_signed_in = core.sync_prefs().await.map(|p| p.signed_in).unwrap_or(false);
                        break;
                    }
                    Err(CycleError::Retry) => {
                        failures += 1;
                        delay = backoff(failures);
                    }
                }
            }
            core.rt().engine = false;
            // Signed in again while this loop was winding down: that sign-in saw the engine still running and left it
            // at that, so start it here.
            if !stopped_while_signed_in && core.sync_prefs().await.map(|p| p.signed_in).unwrap_or(false) {
                core.start_sync_engine();
            }
        });
    }

    /// Wait until the next cycle is due: after `delay`, or shortly after a local change. While backing off after a
    /// failure, changes don't cut the delay short. `true`: sync was restarted, so earlier failures no longer count.
    async fn wait_for_next_cycle(&self, delay: Duration, backing_off: bool) -> bool {
        let due = tokio::time::sleep(delay);
        tokio::pin!(due);
        loop {
            tokio::select! {
                () = &mut due => return false,
                () = self.sync_wake.notified() => {
                    let restarted = std::mem::take(&mut self.rt().restart);
                    if restarted || !backing_off {
                        tokio::time::sleep(DEBOUNCE).await;
                        return restarted;
                    }
                }
            }
        }
    }

    /// Sync now and wait for the result.
    pub async fn sync_now(&self) -> AppResult<SyncStatusView> {
        if !self.sync_prefs().await?.signed_in {
            return Err(AppError::invalid("not signed in to sync"));
        }
        let _ = self.sync_cycle().await;
        self.sync_status().await
    }

    async fn sync_cycle(&self) -> Result<(), CycleError> {
        let _cycle = self.sync_cycle_lock.lock().await;
        // Signed out while waiting for it.
        if !self.sync_prefs().await.map(|p| p.signed_in).unwrap_or(false) {
            return Err(CycleError::Stopped);
        }
        self.rt().phase = SyncPhase::Syncing;
        self.emit_sync();
        let r = self.sync_cycle_inner().await;
        let stopped = match &r {
            Err(SyncFailure::Fatal(e)) => self.handle_fatal(e).await.unwrap_or(false),
            _ => false,
        };
        let signed_in = self.sync_prefs().await.map(|p| p.signed_in).unwrap_or(false);
        {
            let mut rt = self.rt();
            match &r {
                Ok(()) => {
                    rt.phase = SyncPhase::Idle;
                    rt.last_error = None;
                }
                Err(_) if stopped || !signed_in => rt.phase = SyncPhase::Off,
                Err(e) => {
                    rt.phase = SyncPhase::Error;
                    rt.last_error = Some(e.message());
                }
            }
        }
        self.emit_sync();
        match r {
            Ok(()) => Ok(()),
            Err(_) if stopped || !signed_in => Err(CycleError::Stopped),
            Err(_) => Err(CycleError::Retry),
        }
    }

    /// Read the server's configuration again, once per run, so a server upgraded after this device signed in is
    /// noticed; if that read fails, the saved configuration stays. The identity provider is pinned at sign-in: the
    /// refresh token goes wherever that configuration says, so a server that now names another one gets a sign-out
    /// instead, and the token is never sent there.
    async fn refresh_server_info(&self) -> AppResult<()> {
        if std::mem::replace(&mut self.rt().config_refreshed, true) {
            return Ok(());
        }
        let Some(base) = self.sync_prefs().await?.server_url else { return Ok(()) };
        let client = self.rt().client.clone();
        let Ok(info) = client.discover(&base).await else { return Ok(()) };
        let _guard = self.sync_token_lock.lock().await; // no token request while the configuration changes
        let prefs = self.sync_prefs().await?;
        let moved = prefs.signed_in && prefs.info.as_ref().is_some_and(|old| !same_sign_in(old, &info));
        if moved {
            let reason = "The sync server now uses a different sign-in provider. Sign in again to keep syncing.";
            self.local_sign_out(Some(reason.into()), false).await?;
        }
        self.save_server_info(info).await?;
        if moved { Err(AppError::new(ErrorCode::Provider, "not signed in to sync")) } else { Ok(()) }
    }

    /// Which optional capabilities the server supports (`profiles`, `vault`, `collections`).
    async fn server_features(&self) -> AppResult<(bool, bool, bool)> {
        self.refresh_server_info().await?;
        let info = self.sync_prefs().await?.info;
        Ok(match info {
            Some(i) => (i.config.supports(FEATURE_PROFILES), i.config.supports(FEATURE_VAULT), i.config.supports(FEATURE_COLLECTIONS)),
            None => (false, false, false),
        })
    }

    /// The first time this device syncs profiles (after signing in, or after the server gained the feature): queue
    /// every extra profile's whole library and the profile list for upload, and read the account from the start,
    /// because this device's cursor may already be past other profiles' records it was never sent.
    async fn start_profile_sync(&self) -> AppResult<()> {
        if self.db(|s| s.get_pref::<bool>(PROFILE_SYNC_KEY)).await? == Some(true) {
            return Ok(());
        }
        for id in self.extra_profile_ids_blocking().await {
            let store = self.store_for_profile_blocking(&id).await?;
            Self::run_on(store, |s| {
                // A profile that never changed a setting has none to send.
                let saved = s.get_pref::<serde_json::Value>(SETTINGS_KEY)?.is_some();
                let fields = if saved { stored_sync_fields(s)? } else { Vec::new() };
                s.enqueue_full_upload(&fields)
            })
            .await?;
        }
        self.queue_all_profiles_for_sync().await?;
        self.db(|s| {
            read_from_the_start(s)?;
            s.set_pref(PROFILE_SYNC_KEY, &true, false)
        })
        .await
    }

    /// Push one database's queued changes, tagged with `profile` (`None`: the main profile).
    async fn push_store(
        &self,
        store: Arc<Mutex<Store>>,
        profile: Option<String>,
        profiles_ok: bool,
        vault_ok: bool,
        collections_ok: bool,
    ) -> Result<(), SyncFailure> {
        loop {
            let p = profile.clone();
            let (ops, answered_locally, sent_ids) = Self::run_on(store.clone(), move |s| {
                s.compact_outbox()?;
                let entries = s.pending_outbox(BATCH)?;
                Ok(build_ops(s, &entries, p.as_deref(), profiles_ok, vault_ok, collections_ok))
            })
            .await?;
            if !answered_locally.is_empty() {
                Self::run_on(store.clone(), move |s| s.delete_outbox(&answered_locally)).await?;
            }
            if ops.is_empty() {
                break;
            }
            let full = sent_ids.len() >= BATCH;
            let req = PushRequest { operations: ops };
            let resp = self
                .api(|c, i, t, d| {
                    let req = req.clone();
                    async move { c.push(&i, &t, d, &req).await }
                })
                .await?;
            let rejected = resp.results.iter().filter(|r| r.status == OpStatus::Rejected).count();
            if rejected > 0 {
                tracing::warn!(rejected, "sync server rejected some changes; dropping them");
            }
            // Every outbox entry that produced these operations is now answered.
            Self::run_on(store.clone(), move |s| s.delete_outbox(&sent_ids)).await?;
            if !full {
                break;
            }
        }
        Ok(())
    }

    async fn sync_cycle_inner(&self) -> Result<(), SyncFailure> {
        let (profiles_ok, vault_ok, collections_ok) = self.server_features().await?;
        if profiles_ok {
            self.start_profile_sync().await?;
        }
        // The vault is pushed only after the pull, merged with what the account has. The first time, read the account
        // from the start: an older version may have moved the cursor past the vault without keeping it.
        let first_vault_read = vault_ok && !self.vault_pulled().await?;
        if first_vault_read {
            self.db(read_from_the_start).await?;
        }
        // Push: the main database first, so a new profile's record reaches the server before its library does; then
        // each extra profile's. Against a server without profiles, their changes simply wait in their queues.
        self.push_store(self.store.clone(), None, profiles_ok, false, collections_ok).await?;
        if profiles_ok {
            for id in self.extra_profile_ids_blocking().await {
                let store = self.store_for_profile_blocking(&id).await.map_err(SyncFailure::App)?;
                self.push_store(store, Some(id), profiles_ok, false, collections_ok).await?;
            }
        }
        let mut library = false;
        let mut vault_changed = false;
        let pulled = self.pull(profiles_ok, vault_ok, collections_ok, &mut library, &mut vault_changed).await;
        // Whatever was applied before a failure is there to be seen.
        if library {
            self.emit(AppEvent::LibraryChanged);
        }
        let vault_read = vault_ok && pulled.is_ok();
        if vault_read {
            self.db(|s| s.set_pref(VAULT_PULLED_KEY, &true, false)).await?;
        }
        if vault_changed {
            self.on_remote_vault_changed().await;
        } else if vault_read {
            // An account without a vault gets this device's on the first read.
            self.reconcile_vault(false, first_vault_read).await;
        }
        pulled?;
        if vault_ok {
            self.push_store(self.store.clone(), None, profiles_ok, true, collections_ok).await?;
        }
        self.db(|s| s.mark_sync_success()).await?;
        Ok(())
    }

    /// Read and apply what changed on the account since the last time. Sets `library` if anything in the library did.
    async fn pull(
        &self,
        profiles_ok: bool,
        vault_ok: bool,
        collections_ok: bool,
        library: &mut bool,
        vault_changed: &mut bool,
    ) -> Result<(), SyncFailure> {
        let mut cursor = self.db(|s| s.sync_snapshot()).await?.cursor.unwrap_or_default();
        let mut skipped: HashSet<String> = self.db(|s| s.get_pref(SKIPPED_PROFILES_KEY)).await?.unwrap_or_default();
        let mut started_over = false;
        loop {
            let c = cursor.clone();
            let page = self
                .api(|cl, i, t, d| {
                    let c = c.clone();
                    async move { cl.changes_with_features(&i, &t, d, &c, profiles_ok, vault_ok, collections_ok).await }
                })
                .await?;
            let next = page.cursor.clone();
            // The profile list first, so records for a profile created elsewhere have somewhere to go.
            let mut by_profile: HashMap<String, Vec<Record>> = HashMap::new();
            let mut remote_profiles = Vec::new();
            for rec in page.records {
                match rec {
                    Record::Profile { profile_id, name, color, deleted, at, .. } => {
                        remote_profiles.push(crate::profiles::RemoteProfile { id: profile_id, name, color, deleted, at })
                    }
                    // A setting that describes one machine (decoder, audio device...) never applies from elsewhere.
                    Record::Preference { ref key, .. }
                        if key.strip_prefix(&format!("{SETTINGS_KEY}.")).is_some_and(|field| LOCAL_ONLY_FIELDS.contains(&field)) => {}
                    other => {
                        let id = other.profile_id().unwrap_or(crate::profiles::DEFAULT_ID).to_owned();
                        by_profile.entry(id).or_default().push(other);
                    }
                }
            }
            if !remote_profiles.is_empty() {
                self.apply_remote_profiles(remote_profiles).await?;
            }
            let active = self.active_profile_id();
            let known: HashSet<String> = self.extra_profile_ids_blocking().await.into_iter().collect();
            let skipped_before = skipped.len();
            for (id, records) in by_profile {
                let store = if id == crate::profiles::DEFAULT_ID {
                    self.store.clone()
                } else if known.contains(&id) {
                    self.store_for_profile_blocking(&id).await.map_err(SyncFailure::App)?
                } else {
                    // A profile this device doesn't have: removed here, one past the per-device limit, or one whose own
                    // record is still to come (it was renamed after these changes, say).
                    skipped.insert(id);
                    continue;
                };
                let out = Self::run_on(store, move |s| s.apply_sync_records(&records, SETTINGS_KEY)).await?;
                *vault_changed |= out.vault_changed;
                if id == active {
                    *library |= out.library_changed;
                    // At once, not after the last page: should a later one fail, a save must not start from settings
                    // that are out of date.
                    if out.settings_changed {
                        self.forget_settings();
                        self.emit(AppEvent::SettingsChanged);
                    }
                }
            }
            // The cursor moves only once the whole page is applied: a crash before this re-reads the page, and
            // applying a record twice changes nothing (the newest change wins either way).
            let newly_skipped = (skipped.len() > skipped_before).then(|| skipped.clone());
            self.db(move |s| {
                // First, so that the cursor never passes records nobody remembers skipping.
                if let Some(ids) = newly_skipped {
                    s.set_pref(SKIPPED_PROFILES_KEY, &ids, false)?;
                }
                s.set_sync_cursor(Some(&next))
            })
            .await?;
            cursor = page.cursor;
            if page.has_more {
                continue;
            }
            if started_over || skipped.is_disjoint(&known) {
                break;
            }
            // A profile turned up after its library did. Records already applied change nothing the second time.
            self.db(read_from_the_start).await?;
            started_over = true;
            skipped.clear();
            cursor.clear();
        }
        Ok(())
    }

    /// Like `with_auth` but keeps fatal sync errors distinguishable.
    async fn api<T, F, Fut>(&self, f: F) -> Result<T, SyncFailure>
    where
        F: Fn(SyncClient, ServerInfo, String, Uuid) -> Fut,
        Fut: std::future::Future<Output = Result<T, SyncError>>,
    {
        let client = self.rt().client.clone();
        let (info, token, device) = self.authed().await.map_err(SyncFailure::App)?;
        let mut answer = f(client.clone(), info, token, device).await;
        if matches!(answer, Err(SyncError::Unauthorized)) {
            let (info, token, device) = self.authed_inner(true).await.map_err(SyncFailure::App)?;
            answer = f(client.clone(), info, token, device).await;
        }
        nimbus_local_store::set_clock_offset(client.clock_offset());
        answer.map_err(SyncFailure::from)
    }

    // ───────────────────────────── account ─────────────────────────────

    pub async fn sync_devices(&self) -> AppResult<Vec<DeviceInfo>> {
        self.with_auth(|c, i, t, d| async move { c.devices(&i, &t, d).await }).await
    }

    pub async fn sync_revoke_device(&self, id: Uuid) -> AppResult<()> {
        let me = self.sync_device_id().await?;
        self.with_auth(|c, i, t, d| async move { c.revoke(&i, &t, d, id).await }).await?;
        if id == me {
            self.local_sign_out(None, true).await?;
        }
        Ok(())
    }

    /// Delete everything stored on the sync server for this account and sign
    /// out here. The library on this device stays.
    pub async fn sync_delete_cloud_data(&self) -> AppResult<SyncStatusView> {
        self.with_auth(|c, i, t, d| async move { c.delete_account_data(&i, &t, d).await }).await?;
        self.local_sign_out(None, true).await?;
        self.sync_status().await
    }
}

/// The next pull reads the whole account. In this order, a crash in between only means reading it once more than needed.
fn read_from_the_start(s: &mut Store) -> nimbus_local_store::Result<()> {
    s.set_sync_cursor(None)?;
    s.set_pref(SKIPPED_PROFILES_KEY, &HashSet::<String>::new(), false)
}

enum CycleError {
    Stopped,
    Retry,
}

/// Whether a refresh token from signing in under `old` may be sent under `new`.
fn same_sign_in(old: &ServerInfo, new: &ServerInfo) -> bool {
    old.config.issuer.trim_end_matches('/') == new.config.issuer.trim_end_matches('/')
        && old.config.client_id == new.config.client_id
        && old.endpoints.token_endpoint == new.endpoints.token_endpoint
}

enum SyncFailure {
    App(AppError),
    Fatal(SyncError),
    Other(SyncError),
}

impl SyncFailure {
    fn message(&self) -> String {
        match self {
            Self::App(e) => e.message.clone(),
            Self::Fatal(e) | Self::Other(e) => e.to_string(),
        }
    }
}

impl From<SyncError> for SyncFailure {
    fn from(e: SyncError) -> Self {
        match e {
            SyncError::DeviceRevoked | SyncError::DeviceNotRegistered | SyncError::SessionRevoked => Self::Fatal(e),
            other => Self::Other(other),
        }
    }
}

impl From<AppError> for SyncFailure {
    fn from(e: AppError) -> Self {
        Self::App(e)
    }
}

/// Turn outbox entries into operations. Returns the operations, entries that
/// can't be sent (dropped), and the ids of entries the operations came from.
/// `profile` tags data operations with an extra profile's id. Profile-list entries are only turned into operations for
/// a server that keeps profiles apart (`profiles_ok`); otherwise they are left queued, neither sent nor dropped.
fn build_ops(
    s: &Store,
    entries: &[OutboxEntry],
    profile: Option<&str>,
    profiles_ok: bool,
    vault_ok: bool,
    collections_ok: bool,
) -> (Vec<PushOp>, Vec<String>, Vec<String>) {
    let mut ops = vec![];
    let mut drop = vec![];
    let mut sent = vec![];
    let shareable = nimbus_security::is_shareable_url;
    // Titles already looked up: a batch is often many episodes of a few shows.
    let mut titles: HashMap<String, Option<SyncMedia>> = HashMap::new();
    for e in entries {
        let p = &e.payload;
        let at: DateTime<Utc> = p
            .get("at")
            .and_then(|v| v.as_str())
            .or(Some(e.created_at.as_str()))
            .and_then(|t| DateTime::parse_from_rfc3339(t).ok())
            .map(|t| t.with_timezone(&Utc))
            .unwrap_or_else(Utc::now);
        let Ok(op_id) = Uuid::parse_str(&e.operation_id) else {
            drop.push(e.operation_id.clone());
            continue;
        };
        let mut media = |key: &str| -> Option<SyncMedia> {
            let raw = p.get(key)?.as_str()?;
            if let Some(known) = titles.get(raw) {
                return known.clone();
            }
            let found = raw.parse().ok().and_then(|id| s.get_media(&id).ok()?).map(|m| SyncMedia::from_summary(&m, shareable));
            titles.insert(raw.to_owned(), found.clone());
            found
        };
        let mut produced: Vec<PushOp> = vec![];
        match e.entity_type.as_str() {
            "favorite" => {
                if let (Some(m), Some(f)) = (media("mediaId"), p.get("favorite").and_then(|v| v.as_bool())) {
                    produced.push(PushOp { operation_id: op_id, op: Operation::Favorite { media: m, favorite: f, at }, profile: None });
                }
            }
            "progress" if p.get("hidden").is_some() => {
                if let Some(id) = p.get("mediaId").and_then(|v| v.as_str()).and_then(|v| v.parse().ok()) {
                    produced.push(PushOp { operation_id: op_id, op: Operation::HideProgress { media_id: id, at }, profile: None });
                }
            }
            "progress" => {
                if let Some(m) = media("mediaId") {
                    let video_id = p.get("videoId").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                    let video_title = p
                        .get("videoTitle")
                        .and_then(|v| v.as_str())
                        .map(str::to_owned)
                        .or_else(|| s.video_title(&m.id, &video_id).ok().flatten());
                    let num = |k: &str| p.get(k).and_then(|v| v.as_i64()).unwrap_or(0).max(0);
                    produced.push(PushOp {
                        operation_id: op_id,
                        op: Operation::Progress {
                            media: m,
                            video_id,
                            video_title: video_title.as_deref().and_then(clean_title),
                            position_ms: num("positionMs"),
                            duration_ms: num("durationMs"),
                            completed: p.get("completed").and_then(|v| v.as_bool()).unwrap_or(false),
                            at,
                        },
                        profile: None,
                    });
                }
            }
            "preference" => {
                let key = p.get("key").and_then(|v| v.as_str()).unwrap_or("");
                let value = p.get("value").cloned().unwrap_or(serde_json::Value::Null);
                if key == SETTINGS_KEY {
                    // Older app versions queued the whole settings object; split it per field.
                    if let serde_json::Value::Object(m) = value {
                        for (field, v) in m {
                            if LOCAL_ONLY_FIELDS.contains(&field.as_str()) {
                                continue;
                            }
                            produced.push(PushOp {
                                operation_id: Uuid::new_v5(&op_id, field.as_bytes()),
                                op: Operation::Preference { key: format!("{SETTINGS_KEY}.{field}"), value: v, at },
                                profile: None,
                            });
                        }
                    }
                } else if let Some(field) = key.strip_prefix("settings.")
                    && !LOCAL_ONLY_FIELDS.contains(&field)
                {
                    produced.push(PushOp {
                        operation_id: op_id,
                        op: Operation::Preference { key: key.to_owned(), value, at },
                        profile: None,
                    });
                }
            }
            "profile" if !profiles_ok => continue, // kept for a server that keeps profiles apart
            "profile" => {
                let text = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_owned();
                let profile_id = text("profileId");
                // An entry without a profile id can't be applied anywhere: drop it rather than send it.
                if !profile_id.is_empty() {
                    produced.push(PushOp {
                        operation_id: op_id,
                        op: Operation::Profile {
                            profile_id,
                            name: text("name"),
                            color: text("color"),
                            deleted: p.get("deleted").and_then(|v| v.as_bool()).unwrap_or(false),
                            at,
                        },
                        profile: None,
                    });
                }
            }
            "extension_vault" if !vault_ok => continue,
            "extension_vault" => {
                let text = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_owned();
                let kdf_iters = p.get("kdfIters").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                let ct = text("ciphertextB64");
                if !ct.is_empty() {
                    produced.push(PushOp {
                        operation_id: op_id,
                        op: Operation::ExtensionVault {
                            ciphertext_b64: ct,
                            nonce_b64: text("nonceB64"),
                            salt_b64: text("saltB64"),
                            kdf_iters,
                            at,
                        },
                        profile: None,
                    });
                }
            }
            "collection" | "collection_item" | "rating" if !collections_ok => continue,
            "collection" => {
                let text = |k: &str| p.get(k).and_then(|v| v.as_str()).unwrap_or("").to_owned();
                let collection_id = text("collectionId");
                if !collection_id.is_empty() {
                    produced.push(PushOp {
                        operation_id: op_id,
                        op: Operation::Collection {
                            collection_id,
                            name: text("name"),
                            deleted: p.get("deleted").and_then(|v| v.as_bool()).unwrap_or(false),
                            at,
                        },
                        profile: None,
                    });
                }
            }
            "collection_item" => {
                let collection_id = p.get("collectionId").and_then(|v| v.as_str()).unwrap_or("").to_owned();
                if !collection_id.is_empty()
                    && let Some(m) = media("mediaId")
                {
                    produced.push(PushOp {
                        operation_id: op_id,
                        op: Operation::CollectionItem {
                            collection_id,
                            media: m,
                            removed: p.get("removed").and_then(|v| v.as_bool()).unwrap_or(false),
                            at,
                        },
                        profile: None,
                    });
                }
            }
            "rating" => {
                if let Some(m) = media("mediaId") {
                    let stars = p.get("stars").and_then(|v| v.as_u64()).map(|n| n as u8);
                    produced.push(PushOp { operation_id: op_id, op: Operation::Rating { media: m, stars, at }, profile: None });
                }
            }
            _ => {}
        }
        // Data operations from an extra profile's database carry its id.
        if let Some(id) = profile {
            for op in &mut produced {
                if !matches!(op.op, Operation::Profile { .. } | Operation::ExtensionVault { .. }) {
                    op.profile = Some(id.to_owned());
                }
            }
        }
        if produced.is_empty() {
            drop.push(e.operation_id.clone());
        } else {
            ops.extend(produced);
            sent.push(e.operation_id.clone());
        }
    }
    (ops, drop, sent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_local_change_does_not_cut_a_retry_delay_short() {
        let core = crate::profiles::tests::core().await;
        let delay = Duration::from_millis(400);
        core.sync_poke();
        let began = std::time::Instant::now();
        assert!(!core.wait_for_next_cycle(delay, true).await);
        assert!(began.elapsed() >= delay);
        // Signing in again does.
        core.rt().restart = true;
        core.sync_poke();
        assert!(core.wait_for_next_cycle(Duration::from_secs(600), true).await);
    }

    #[test]
    fn a_long_or_multi_line_episode_title_does_not_cost_the_progress() {
        let mut s = Store::open_in_memory().unwrap();
        let id: nimbus_domain::MediaId = "nmock:101".parse().unwrap();
        let show = SyncMedia {
            id,
            media_type: nimbus_domain::MediaType::Series,
            name: "Show".into(),
            poster: None,
            poster_shape: Default::default(),
            release_info: None,
        };
        s.save_progress(&show.to_summary(), "e1", Some(&format!("One\n{}", "long ".repeat(100))), 5_000, 10_000).unwrap();
        let (ops, dropped, _) = build_ops(&s, &s.pending_outbox(10).unwrap(), None, true, true, true);
        assert!(dropped.is_empty());
        ops[0].validate().unwrap();
        let Operation::Progress { video_title: Some(title), position_ms: 5_000, .. } = &ops[0].op else { panic!("{ops:?}") };
        assert!(title.starts_with("One long long"));
    }

    #[test]
    fn every_change_in_a_batch_carries_its_own_title() {
        let mut s = Store::open_in_memory().unwrap();
        let title = |n: u32| {
            let show = SyncMedia {
                id: format!("nmock:{n}").parse().unwrap(),
                media_type: nimbus_domain::MediaType::Series,
                name: format!("Show {n}"),
                poster: None,
                poster_shape: Default::default(),
                release_info: None,
            };
            show.to_summary()
        };
        for e in 0..6 {
            s.save_progress(&title(e % 2), &format!("e{e}"), None, 5_000, 10_000).unwrap();
        }
        s.set_favorite(&title(0), true).unwrap();
        let mut entries = s.pending_outbox(10).unwrap();
        // Two changes to a title this device knows nothing about can't be sent.
        for i in [0, 1] {
            let mut lost = entries[i].clone();
            lost.operation_id = Uuid::new_v4().to_string();
            lost.payload["mediaId"] = "nmock:9".into();
            entries.push(lost);
        }
        let (ops, dropped, sent) = build_ops(&s, &entries, None, true, true, true);
        assert_eq!((ops.len(), dropped.len(), sent.len()), (7, 2, 7));
        for op in ops {
            let (Operation::Progress { media, .. } | Operation::Favorite { media, .. }) = op.op else { panic!("{op:?}") };
            assert_eq!(media.name, format!("Show {}", media.id.to_string().trim_start_matches("nmock:")));
        }
    }

    /// A server that only has a presence stream. Reports `true` when a stream is opened and `false` when it is let go.
    async fn presence_server() -> (String, tokio::sync::mpsc::UnboundedReceiver<bool>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let tx = tx.clone();
                tokio::spawn(async move {
                    let mut b = [0u8; 2048];
                    let _ = s.read(&mut b).await;
                    let _ = tx.send(true);
                    let _ = s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\ndata: {\"kind\":\"ping\"}\n\n").await;
                    while matches!(s.read(&mut b).await, Ok(1..)) {}
                    let _ = tx.send(false);
                });
            }
        });
        (base, rx)
    }

    #[tokio::test]
    async fn the_presence_stream_follows_the_sign_in_and_the_network() {
        const SOON: Duration = Duration::from_secs(3); // well under any of the loop's own waits
        const A_WHILE: Duration = Duration::from_millis(300);
        let (base, mut streams) = presence_server().await;
        let core = crate::profiles::tests::core().await;
        let info: ServerInfo = serde_json::from_value(serde_json::json!({
            "base": base,
            "config": { "protocol": "nimbus-sync-v1", "issuer": base, "clientId": "c", "scopes": [], "features": [] },
            "endpoints": { "issuer": base, "token_endpoint": format!("{base}/token") },
        }))
        .unwrap();
        let sign_in = || {
            core.rt().tokens = Some(TokenSet {
                access_token: "t".into(),
                refresh_token: None,
                expires_at: Utc::now() + chrono::Duration::hours(1),
                id_token: None,
            });
            core.save_sync_prefs(SyncPrefs { info: Some(info.clone()), signed_in: true, ..Default::default() })
        };
        let looping = tokio::spawn(crate::connect::run_presence_loop(core.clone()));

        assert!(tokio::time::timeout(A_WHILE, streams.recv()).await.is_err(), "nothing to connect to while signed out");
        sign_in().await.unwrap();
        assert_eq!(tokio::time::timeout(SOON, streams.recv()).await.expect("connects on signing in"), Some(true));

        core.network_changed(false);
        assert_eq!(tokio::time::timeout(SOON, streams.recv()).await.expect("lets go when offline"), Some(false));
        assert!(tokio::time::timeout(A_WHILE, streams.recv()).await.is_err(), "no tries while offline");
        core.network_changed(true);
        assert_eq!(tokio::time::timeout(SOON, streams.recv()).await.expect("connects once back online"), Some(true));

        core.local_sign_out(None, false).await.unwrap();
        assert_eq!(tokio::time::timeout(SOON, streams.recv()).await.expect("lets go on signing out"), Some(false));
        assert!(tokio::time::timeout(A_WHILE, streams.recv()).await.is_err(), "no tries while signed out");
        sign_in().await.unwrap();
        assert_eq!(tokio::time::timeout(SOON, streams.recv()).await.expect("connects on signing in again"), Some(true));
        looping.abort();
    }
}
