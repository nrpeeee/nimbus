//! Zero-knowledge client-encrypted extension vault orchestration.
//!
//! * The 256-bit AES key is derived client-side via PBKDF2-HMAC-SHA256
//!   (210,000 iterations) from the user's Vault Passphrase or generated 6-word
//!   pairing key and cached ONLY in the OS `SecretStore` (Windows Credential
//!   Manager / macOS Keychain / Secret Service / Android Keystore) — never synced.
//! * Only the opaque AES-256-GCM ciphertext envelope leaves the device.
//! * When decrypted on another device, EVERY restored extension URL still goes
//!   through `install_provider` → `SafeHttpClient` → `NetworkPolicy`. Unapproved
//!   local/private/LAN hosts fail with `LocalNeedsApproval`, remain unapproved,
//!   and are surfaced via `pendingLocalHosts` so the user can approve them
//!   explicitly on that device.

use crate::sync::SecretStore;
use crate::{AppCore, AppError, AppEvent, AppResult, ErrorCode};
use nimbus_security::{
    VaultEnvelope, decode_key_b64, decrypt_vault, encode_key_b64, encrypt_vault, generate_pairing_key, open_vault_with_passphrase,
    seal_vault_with_passphrase,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

const VAULT_PREFS_KEY: &str = "sync.vault";
const VAULT_KEY_SECRET: &str = "sync.vault_key";
/// Local-only: what this device knows the vault holds, including removals and extensions it couldn't install.
const VAULT_DOC_KEY: &str = "sync.vault_doc";
/// Local-only: the account has been read with vault support since signing in. Nothing is uploaded before that.
pub(crate) const VAULT_PULLED_KEY: &str = "sync.vault_pulled";
/// Shortest passphrase for a new vault. Existing vaults open with whatever they were made with.
pub const MIN_VAULT_PASSPHRASE_CHARS: usize = 12;
const MAX_REMOVALS: usize = 200;

/// One extension in the vault. `at` is when it was last installed or switched (ms); 0 if that isn't known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct VaultAddon {
    url: String,
    enabled: bool,
    #[serde(default)]
    at: i64,
}

/// A removed extension. Only a hash of its link is kept, as links can hold tokens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct VaultRemoval {
    id: String,
    at: i64,
}

/// The vault's plaintext: the add-on backup format plus removals. Older apps ignore `at` and `removed`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct VaultDoc {
    #[serde(default)]
    addons: Vec<VaultAddon>,
    #[serde(default)]
    removed: Vec<VaultRemoval>,
}

fn addon_id(url: &str) -> String {
    let key = nimbus_stremio::canonical_manifest_key(url).unwrap_or_else(|| url.to_owned());
    Sha256::digest(key.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

impl VaultDoc {
    fn encode(&self) -> String {
        serde_json::json!({ "format": crate::addon_backup::FORMAT, "version": 1, "addons": self.addons, "removed": self.removed })
            .to_string()
    }

    fn decode(plaintext: &[u8]) -> Result<Self, String> {
        let text = std::str::from_utf8(plaintext).map_err(|_| "Decrypted vault data is not valid UTF-8".to_owned())?;
        let raw: serde_json::Value = serde_json::from_str(text).unwrap_or_default();
        let removed: Vec<VaultRemoval> = raw.get("removed").and_then(|v| serde_json::from_value(v.clone()).ok()).unwrap_or_default();
        let listed = raw.get("addons").and_then(|v| v.as_array());
        // An empty list is fine here (everything was removed); the backup parser refuses one.
        if listed.is_some_and(Vec::is_empty) {
            return Ok(Self { addons: Vec::new(), removed });
        }
        let at: HashMap<&str, i64> =
            listed.into_iter().flatten().filter_map(|a| Some((a.get("url")?.as_str()?.trim(), a.get("at")?.as_i64()?))).collect();
        let addons = crate::addon_backup::parse(text)?
            .into_iter()
            .map(|e| VaultAddon { at: at.get(e.url.as_str()).copied().unwrap_or(0), url: e.url, enabled: e.enabled })
            .collect();
        Ok(Self { addons, removed })
    }

    fn at(&self, id: &str) -> Option<i64> {
        let live = self.addons.iter().find(|a| addon_id(&a.url) == id).map(|a| a.at);
        live.or_else(|| self.removed.iter().find(|r| r.id == id).map(|r| r.at))
    }

    fn put(&mut self, entry: VaultAddon) {
        let id = addon_id(&entry.url);
        self.removed.retain(|r| r.id != id);
        match self.addons.iter_mut().find(|a| addon_id(&a.url) == id) {
            Some(a) => *a = entry,
            None => self.addons.push(entry),
        }
    }

    fn bury(&mut self, removal: VaultRemoval) {
        self.addons.retain(|a| addon_id(&a.url) != removal.id);
        self.removed.retain(|r| r.id != removal.id);
        self.removed.push(removal);
        self.removed.sort_by_key(|r| std::cmp::Reverse(r.at));
        self.removed.truncate(MAX_REMOVALS);
    }

    /// Record an install or switch (`Some(enabled)`) or a removal (`None`) made on this device.
    fn record(&mut self, url: &str, state: Option<bool>) {
        let id = addon_id(url);
        let at = nimbus_local_store::change_time(None).timestamp_millis().max(self.at(&id).unwrap_or(0) + 1);
        match state {
            Some(enabled) => self.put(VaultAddon { url: url.to_owned(), enabled, at }),
            None => self.bury(VaultRemoval { id, at }),
        }
    }

    /// Per extension, the newer of the two wins; on a tie, `self`. Nothing is dropped just for being absent.
    fn merge(mut self, other: &Self) -> Self {
        for a in &other.addons {
            if self.at(&addon_id(&a.url)).is_none_or(|at| a.at > at) {
                self.put(a.clone());
            }
        }
        for r in &other.removed {
            if self.at(&r.id).is_none_or(|at| r.at > at) {
                self.bury(r.clone());
            }
        }
        self
    }

    /// Whether both hold the same, whatever the order.
    fn same(&self, other: &Self) -> bool {
        let sorted = |d: &Self| {
            let mut d = d.clone();
            d.addons.sort_by(|a, b| a.url.cmp(&b.url));
            d.removed.sort_by(|a, b| a.id.cmp(&b.id));
            d
        };
        sorted(self) == sorted(other)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct VaultPrefs {
    enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultStatusView {
    pub enabled: bool,
    pub unlocked: bool,
    pub has_remote: bool,
    pub pending_local_hosts: Vec<String>,
    pub last_updated_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Default)]
pub(crate) struct VaultRuntime {
    pending_local_hosts: Vec<String>,
    last_error: Option<String>,
    /// Held while the vault document is read, merged and written.
    guard: Arc<tokio::sync::Mutex<()>>,
}

async fn vault_secret_get(secrets: &Arc<dyn SecretStore>) -> Result<Option<String>, String> {
    let s = secrets.clone();
    tokio::task::spawn_blocking(move || s.get(VAULT_KEY_SECRET)).await.map_err(|e| e.to_string())?
}

async fn vault_secret_set(secrets: &Arc<dyn SecretStore>, value: String) -> Result<(), String> {
    let s = secrets.clone();
    tokio::task::spawn_blocking(move || s.set(VAULT_KEY_SECRET, &value)).await.map_err(|e| e.to_string())?
}

async fn vault_secret_delete(secrets: &Arc<dyn SecretStore>) {
    let s = secrets.clone();
    let _ = tokio::task::spawn_blocking(move || s.delete(VAULT_KEY_SECRET)).await;
}

impl AppCore {
    fn vault_secrets(&self) -> Option<Arc<dyn SecretStore>> {
        self.sync_platform_secrets()
    }

    async fn vault_prefs(&self) -> AppResult<VaultPrefs> {
        Ok(self.db(|s| s.get_pref::<VaultPrefs>(VAULT_PREFS_KEY)).await?.unwrap_or_default())
    }

    async fn set_vault_prefs(&self, prefs: VaultPrefs) -> AppResult<()> {
        self.db(move |s| s.set_pref(VAULT_PREFS_KEY, &prefs, false)).await
    }

    async fn cached_vault_key(&self) -> Option<[u8; nimbus_security::VAULT_KEY_LEN]> {
        let secrets = self.vault_secrets()?;
        let raw = vault_secret_get(&secrets).await.ok().flatten()?;
        decode_key_b64(&raw).ok()
    }

    /// Generate a random 6-word hyphen-separated pairing key for comfortable TV entry.
    pub fn vault_generate_pairing_key(&self) -> AppResult<String> {
        generate_pairing_key().map_err(|e| AppError::invalid(e.to_string()))
    }

    pub async fn vault_status(&self) -> AppResult<VaultStatusView> {
        let prefs = self.vault_prefs().await?;
        let row = self.db(|s| s.get_extension_vault()).await?;
        let unlocked = self.cached_vault_key().await.is_some();
        let (pending_local_hosts, last_error) = {
            let v = self.vault.lock();
            (v.pending_local_hosts.clone(), v.last_error.clone())
        };
        Ok(VaultStatusView {
            enabled: prefs.enabled,
            unlocked,
            has_remote: row.is_some(),
            pending_local_hosts,
            last_updated_at: row.map(|r| r.updated_at),
            last_error,
        })
    }

    /// Turn on encrypted extension sync. The account is read first: if it already has a vault, the passphrase opens
    /// it and the two lists are merged; only otherwise is a new one made (with a passphrase of at least
    /// [`MIN_VAULT_PASSPHRASE_CHARS`] characters).
    pub async fn vault_enable(&self, passphrase: &str) -> AppResult<VaultStatusView> {
        let trimmed = passphrase.trim();
        if trimmed.is_empty() {
            return Err(AppError::invalid("Enter a vault passphrase or pairing key"));
        }
        let secrets = self.vault_secrets().ok_or_else(|| AppError::invalid("Secure secret storage isn't available in this build"))?;
        if !self.sync_status().await?.signed_in {
            return Err(AppError::invalid("Sign in to your sync server before turning on the vault"));
        }
        let status = self.sync_now().await?;
        if status.last_error.is_some() || !self.vault_pulled().await? {
            let why = status.last_error.unwrap_or_else(|| "the sync server doesn't support the vault".into());
            return Err(AppError::new(ErrorCode::Network, format!("Couldn't check your account for an existing vault: {why}")));
        }
        if self.db(|s| s.get_extension_vault()).await?.is_some() {
            return self.vault_unlock(trimmed).await;
        }
        if trimmed.chars().count() < MIN_VAULT_PASSPHRASE_CHARS {
            return Err(AppError::invalid(format!("Use a passphrase of at least {MIN_VAULT_PASSPHRASE_CHARS} characters")));
        }
        let guard = self.vault_guard();
        {
            let _held = guard.lock().await;
            let doc = self.installed_as_changes();
            let plaintext = doc.encode();
            let pass = trimmed.to_owned();
            let (env, key) = tokio::task::spawn_blocking(move || seal_vault_with_passphrase(plaintext.as_bytes(), &pass))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
                .map_err(|e| AppError::invalid(e.to_string()))?;
            vault_secret_set(&secrets, encode_key_b64(&key))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't store vault key: {e}")))?;
            self.set_vault_prefs(VaultPrefs { enabled: true }).await?;
            self.save_vault_doc(doc).await?;
            self.db(move |s| s.put_extension_vault(&env.ciphertext_b64, &env.nonce_b64, &env.salt_b64, env.kdf_iters, true)).await?;
            self.vault.lock().last_error = None;
        }
        self.sync_poke();
        self.emit(AppEvent::SyncChanged);
        self.vault_status().await
    }

    /// Unlock an existing encrypted extension vault with the passphrase or pairing key.
    /// Stores the derived 256-bit key locally in `SecretStore` (never synced) and restores extensions
    /// through `NetworkPolicy`.
    pub async fn vault_unlock(&self, passphrase: &str) -> AppResult<VaultStatusView> {
        let trimmed = passphrase.trim();
        if trimmed.is_empty() {
            return Err(AppError::invalid("Enter a vault passphrase or pairing key"));
        }
        let secrets = self.vault_secrets().ok_or_else(|| AppError::invalid("Secure secret storage isn't available in this build"))?;
        let existing = self.db(|s| s.get_extension_vault()).await?;

        if let Some(row) = existing {
            let env = VaultEnvelope {
                ciphertext_b64: row.ciphertext_b64,
                nonce_b64: row.nonce_b64,
                salt_b64: row.salt_b64,
                kdf_iters: row.kdf_iters,
            };
            let pass = trimmed.to_owned();
            let (_, key) = tokio::task::spawn_blocking(move || open_vault_with_passphrase(&env, &pass))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
                .map_err(|e| AppError::invalid(e.to_string()))?;
            vault_secret_set(&secrets, encode_key_b64(&key))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't store vault key: {e}")))?;
            // Turning the vault on here adds what is installed here; a device that already had it on keeps its record.
            if !self.vault_prefs().await?.enabled {
                self.save_vault_doc(self.installed_as_changes()).await?;
            }
            self.set_vault_prefs(VaultPrefs { enabled: true }).await?;
            self.vault.lock().last_error = None;
            self.reconcile_vault(true, false).await;
        } else {
            // Without the account's salt there is no key to derive or check.
            return Err(AppError::invalid("No encrypted vault has arrived from your sync server yet. Run Sync now first."));
        }
        self.emit(AppEvent::SyncChanged);
        self.vault_status().await
    }

    /// Turn off encrypted extension sync on this device and wipe the cached key from `SecretStore`.
    pub async fn vault_disable(&self) -> AppResult<VaultStatusView> {
        if let Some(secrets) = self.vault_secrets() {
            vault_secret_delete(&secrets).await;
        }
        self.set_vault_prefs(VaultPrefs { enabled: false }).await?;
        self.db(|s| s.delete_pref(VAULT_DOC_KEY)).await?;
        {
            let mut v = self.vault.lock();
            v.pending_local_hosts.clear();
            v.last_error = None;
        }
        self.emit(AppEvent::SyncChanged);
        self.vault_status().await
    }

    /// Sync the vault now.
    pub async fn vault_sync_now(&self) -> AppResult<VaultStatusView> {
        if !self.vault_prefs().await?.enabled {
            return Err(AppError::invalid("Enable encrypted extension sync first"));
        }
        if self.cached_vault_key().await.is_none() {
            return Err(AppError::invalid("Unlock your extension vault first"));
        }
        if self.sync_status().await?.signed_in {
            self.sync_now().await?;
        }
        self.reconcile_vault(true, false).await;
        self.emit(AppEvent::SyncChanged);
        self.vault_status().await
    }

    pub(crate) async fn vault_pulled(&self) -> AppResult<bool> {
        Ok(self.db(|s| s.get_pref::<bool>(VAULT_PULLED_KEY)).await? == Some(true))
    }

    fn vault_guard(&self) -> Arc<tokio::sync::Mutex<()>> {
        self.vault.lock().guard.clone()
    }

    /// Installed extensions that belong in the vault, in priority order. Personal media servers keep their tokens in
    /// the OS credential store and are not synced.
    fn vault_installed(&self) -> Vec<(String, bool)> {
        self.list_providers()
            .into_iter()
            .filter(|p| p.manifest.protocol != nimbus_provider_api::ProviderProtocol::Jellyfin)
            .map(|p| (p.manifest_url, p.enabled))
            .collect()
    }

    fn installed_as_changes(&self) -> VaultDoc {
        let mut doc = VaultDoc::default();
        for (url, enabled) in self.vault_installed() {
            doc.record(&url, Some(enabled));
        }
        doc
    }

    async fn save_vault_doc(&self, doc: VaultDoc) -> AppResult<()> {
        self.db(move |s| s.set_pref(VAULT_DOC_KEY, &doc, false)).await
    }

    /// The local record. A device that had the vault on before there was one starts from what it has installed, with
    /// no times, so that anything newer elsewhere wins.
    async fn load_vault_doc(&self) -> AppResult<VaultDoc> {
        if let Some(doc) = self.db(|s| s.get_pref::<VaultDoc>(VAULT_DOC_KEY)).await? {
            return Ok(doc);
        }
        let addons = self.vault_installed().into_iter().map(|(url, enabled)| VaultAddon { url, enabled, at: 0 }).collect();
        Ok(VaultDoc { addons, removed: Vec::new() })
    }

    /// Called after an extension is installed or switched (`Some(enabled)`), or removed (`None`), on this device.
    /// Recorded even while locked or signed out, and uploaded once it can be.
    pub(crate) async fn record_vault_change(&self, url: &str, state: Option<bool>) {
        if !self.vault_prefs().await.is_ok_and(|p| p.enabled) {
            return;
        }
        let guard = self.vault_guard();
        {
            let _held = guard.lock().await;
            let saved = match self.load_vault_doc().await {
                Ok(mut doc) => {
                    doc.record(url, state);
                    self.save_vault_doc(doc).await
                }
                Err(e) => Err(e),
            };
            if let Err(e) = saved {
                tracing::warn!("could not record an extension change for the vault: {}", e.message);
            }
        }
        self.push_vault_if_enabled().await;
    }

    /// Upload the local list, merged with the newest copy this device has.
    pub(crate) async fn push_vault_if_enabled(&self) {
        self.reconcile_vault(false, true).await;
    }

    /// Called when sync pulled a vault from the account.
    pub(crate) async fn on_remote_vault_changed(&self) {
        self.reconcile_vault(true, false).await;
        self.emit(AppEvent::SyncChanged);
    }

    /// Merge the stored envelope with the local record. With `apply`, install and remove extensions to match. Upload
    /// if the result differs from the envelope, or always with `upload`, but never before the account has been read.
    /// An envelope this device can't open is left alone.
    pub(crate) async fn reconcile_vault(&self, apply: bool, upload: bool) {
        if !self.vault_prefs().await.is_ok_and(|p| p.enabled) {
            return;
        }
        // Locked: the UI shows the unlock prompt.
        let Some(key) = self.cached_vault_key().await else { return };
        let guard = self.vault_guard();
        let _held = guard.lock().await;
        if let Err(e) = self.reconcile_vault_held(&key, apply, upload).await {
            tracing::warn!("could not update the encrypted extension vault: {}", e.message);
            self.vault.lock().last_error = Some(e.message);
            self.emit(AppEvent::SyncChanged);
        }
    }

    async fn reconcile_vault_held(&self, key: &[u8; nimbus_security::VAULT_KEY_LEN], apply: bool, upload: bool) -> AppResult<()> {
        // No envelope means there is nothing to build on: a new one is only made by `vault_enable`.
        let Some(row) = self.db(|s| s.get_extension_vault()).await? else { return Ok(()) };
        let salt: [u8; nimbus_security::VAULT_SALT_LEN] = {
            use base64::Engine as _;
            base64::engine::general_purpose::STANDARD
                .decode(row.salt_b64.trim())
                .ok()
                .and_then(|raw| raw.try_into().ok())
                .ok_or_else(|| AppError::invalid("stored vault salt is corrupt"))?
        };
        let kdf_iters = row.kdf_iters;
        let env = VaultEnvelope { ciphertext_b64: row.ciphertext_b64, nonce_b64: row.nonce_b64, salt_b64: row.salt_b64, kdf_iters };
        let key_copy = *key;
        let plaintext = tokio::task::spawn_blocking(move || decrypt_vault(&env, &key_copy))
            .await
            .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
            .map_err(|e| AppError::invalid(e.to_string()))?;
        let remote = VaultDoc::decode(&plaintext).map_err(AppError::invalid)?;
        let merged = remote.clone().merge(&self.load_vault_doc().await?);
        self.save_vault_doc(merged.clone()).await?;
        if apply {
            self.apply_vault_doc(&merged).await;
        }
        self.vault.lock().last_error = None;
        if !self.vault_pulled().await? || (!upload && merged.same(&remote)) {
            return Ok(());
        }
        // Priority order as installed here, then what this device doesn't have.
        let order: HashMap<String, usize> = self.vault_installed().iter().enumerate().map(|(i, (url, _))| (addon_id(url), i)).collect();
        let mut ordered = merged;
        ordered.addons.sort_by_key(|a| order.get(&addon_id(&a.url)).copied().unwrap_or(usize::MAX));
        let text = ordered.encode();
        let key_copy = *key;
        let env = tokio::task::spawn_blocking(move || encrypt_vault(text.as_bytes(), &key_copy, &salt, kdf_iters))
            .await
            .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
            .map_err(|e| AppError::invalid(e.to_string()))?;
        self.db(move |s| s.put_extension_vault(&env.ciphertext_b64, &env.nonce_b64, &env.salt_b64, env.kdf_iters, true)).await?;
        self.sync_poke();
        Ok(())
    }

    /// Make the installed extensions match the vault. EVERY install goes through `load_provider`, which enforces
    /// `SafeHttpClient` and `NetworkPolicy`. Unapproved local/private/LAN hosts are skipped, stay in the vault, and are
    /// listed in `pending_local_hosts` (host only, never query or token) for the user to approve on THIS device.
    async fn apply_vault_doc(&self, doc: &VaultDoc) {
        let removed: HashSet<&str> = doc.removed.iter().map(|r| r.id.as_str()).collect();
        for p in self.list_providers() {
            if p.manifest.protocol != nimbus_provider_api::ProviderProtocol::Jellyfin
                && removed.contains(addon_id(&p.manifest_url).as_str())
                && let Err(e) = self.remove_provider_unrecorded(&p.manifest.id).await
            {
                tracing::warn!("vault removal failed: {}", e.message);
            }
        }
        // One that couldn't be loaded is tried again below, which repairs it or lists the address to approve.
        let existing: HashSet<String> =
            self.list_providers().iter().filter(|p| p.problem.is_none()).map(|p| addon_id(&p.manifest_url)).collect();
        let mut pending_local = Vec::new();
        for entry in &doc.addons {
            let Ok(normalized) = crate::providers::normalize_input(&entry.url) else {
                continue;
            };
            if existing.contains(&addon_id(&entry.url)) || existing.contains(&addon_id(&normalized)) {
                continue;
            }
            match self.install_provider_unrecorded(&normalized).await {
                Ok(info) => {
                    if !entry.enabled {
                        let _ = self.set_provider_enabled_unrecorded(&info.manifest.id, false).await;
                    }
                }
                Err(e) if e.code == ErrorCode::LocalNeedsApproval => {
                    let host_port = url::Url::parse(&normalized).ok().and_then(|u| {
                        let h = u.host_str()?;
                        match u.port() {
                            Some(p) => Some(format!("{h}:{p}")),
                            None => Some(h.to_owned()),
                        }
                    });
                    if let Some(host) = host_port.or(e.host)
                        && !pending_local.contains(&host)
                    {
                        pending_local.push(host);
                    }
                }
                Err(e) => {
                    tracing::warn!(host = ?url::Url::parse(&normalized).ok().and_then(|u| u.host_str().map(str::to_owned)), "vault restore skipped extension: {}", e.message);
                }
            }
        }
        self.vault.lock().pending_local_hosts = pending_local;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemorySecrets;
    use nimbus_security::DEFAULT_PBKDF2_ITERS;

    #[tokio::test]
    async fn vault_round_trips_and_blocks_unapproved_local_hosts() {
        let mock_addr =
            nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()).await.unwrap();
        let local_url = format!("http://{mock_addr}/stremio/manifest.json");

        // Device A approves the local host, installs the extension, enables encrypted vault sync.
        let core_a = crate::profiles::tests::core().await;
        let secrets_a = Arc::new(MemorySecrets::default());
        core_a
            .configure_sync(crate::SyncPlatform { device_name: "A".into(), platform: "test".into(), secrets: secrets_a.clone() })
            .await
            .unwrap();
        core_a.approve_host(&mock_addr.to_string()).await.unwrap();
        core_a.install_provider(&local_url).await.unwrap();

        let pairing = core_a.vault_generate_pairing_key().unwrap();
        assert_eq!(pairing.split('-').count(), 6);
        assert!(core_a.vault_enable(&pairing).await.is_err(), "a vault is only made once the account has been read");

        let (envelope, _) = seal_vault_with_passphrase(core_a.addons_backup().as_bytes(), &pairing).unwrap();
        assert!(!envelope.ciphertext_b64.contains("manifest.json"), "ciphertext must be opaque");
        assert_eq!(envelope.kdf_iters, DEFAULT_PBKDF2_ITERS);
        // Device B receives the opaque ciphertext WITHOUT approving the LAN host.
        let core_b = crate::profiles::tests::core().await;
        let secrets_b = Arc::new(MemorySecrets::default());
        core_b
            .configure_sync(crate::SyncPlatform { device_name: "B".into(), platform: "test".into(), secrets: secrets_b.clone() })
            .await
            .unwrap();
        let env_clone = envelope.clone();
        core_b
            .db(move |s| {
                s.put_extension_vault(&env_clone.ciphertext_b64, &env_clone.nonce_b64, &env_clone.salt_b64, env_clone.kdf_iters, false)
            })
            .await
            .unwrap();

        // Wrong passphrase fails cleanly.
        assert!(core_b.vault_unlock("wrong-passphrase-words-here").await.is_err());

        // Correct pairing key unlocks, decrypts, and REFUSES the unapproved local host!
        let status_b = core_b.vault_unlock(&pairing).await.unwrap();
        assert!(status_b.unlocked && status_b.enabled);
        assert_eq!(status_b.pending_local_hosts, vec![mock_addr.to_string()]);
        assert!(core_b.list_providers().is_empty(), "LAN extension MUST remain unapproved and uninstalled on Device B");

        // Disabling wipes the cached key from SecretStore.
        let disabled = core_b.vault_disable().await.unwrap();
        assert!(!disabled.enabled && !disabled.unlocked);
        assert!(secrets_b.get(VAULT_KEY_SECRET).unwrap().is_none());
    }

    #[tokio::test]
    async fn an_existing_vault_with_a_short_passphrase_still_unlocks() {
        let core = crate::profiles::tests::core().await;
        core.configure_sync(crate::SyncPlatform {
            device_name: "A".into(),
            platform: "test".into(),
            secrets: Arc::new(MemorySecrets::default()),
        })
        .await
        .unwrap();
        let (env, _) = seal_vault_with_passphrase(VaultDoc::default().encode().as_bytes(), "short").unwrap();
        core.db(move |s| s.put_extension_vault(&env.ciphertext_b64, &env.nonce_b64, &env.salt_b64, env.kdf_iters, false)).await.unwrap();
        assert!(core.vault_unlock("short").await.unwrap().unlocked);
    }

    #[tokio::test]
    async fn unlocking_before_a_vault_has_arrived_asks_for_a_sync() {
        let core = crate::profiles::tests::core().await;
        let secrets = Arc::new(MemorySecrets::default());
        core.configure_sync(crate::SyncPlatform { device_name: "A".into(), platform: "test".into(), secrets: secrets.clone() })
            .await
            .unwrap();
        let err = core.vault_unlock("any passphrase at all").await.unwrap_err();
        assert!(err.message.contains("Run Sync now first"), "{}", err.message);
        assert!(secrets.get(VAULT_KEY_SECRET).unwrap().is_none());
    }

    #[test]
    fn merging_keeps_the_newer_change_and_never_drops_what_is_only_absent() {
        let addon = |url: &str, at| VaultAddon { url: url.into(), enabled: true, at };
        let mut mine = VaultDoc { addons: vec![addon("https://a.example/manifest.json", 10)], removed: vec![] };
        mine.bury(VaultRemoval { id: addon_id("https://b.example/manifest.json"), at: 20 });
        let theirs = VaultDoc {
            addons: vec![addon("https://b.example/manifest.json", 0), addon("https://c.example/manifest.json", 30)],
            removed: vec![],
        };
        let merged = mine.clone().merge(&theirs);
        let urls: Vec<_> = merged.addons.iter().map(|a| a.url.as_str()).collect();
        assert_eq!(urls, ["https://a.example/manifest.json", "https://c.example/manifest.json"]);
        assert!(merged.same(&theirs.merge(&mine)), "either order gives the same result");
        assert_eq!(VaultDoc::decode(merged.encode().as_bytes()).unwrap(), merged);
    }
}
