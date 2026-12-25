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
    DEFAULT_PBKDF2_ITERS, VaultEnvelope, decode_key_b64, decrypt_vault, derive_vault_key, encode_key_b64, encrypt_vault,
    generate_pairing_key, open_vault_with_passphrase, seal_vault_with_passphrase,
};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const VAULT_PREFS_KEY: &str = "sync.vault";
const VAULT_KEY_SECRET: &str = "sync.vault_key";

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
    /// True while reconciling decrypted extensions into the local provider store, so automatic
    /// vault re-encryption doesn't fire recursively for every installed extension.
    restoring: AtomicBool,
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

    /// Enable encrypted extension sync using a user passphrase or generated 6-word pairing key.
    /// If a remote vault envelope already exists, it is decrypted and restored first (still gated by
    /// `NetworkPolicy`!); otherwise the current local extensions are encrypted and queued for sync.
    pub async fn vault_enable(&self, passphrase: &str) -> AppResult<VaultStatusView> {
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
            let (plaintext, key) = tokio::task::spawn_blocking(move || open_vault_with_passphrase(&env, &pass))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
                .map_err(|e| AppError::invalid(e.to_string()))?;
            vault_secret_set(&secrets, encode_key_b64(&key))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't store vault key: {e}")))?;
            self.set_vault_prefs(VaultPrefs { enabled: true }).await?;
            self.reconcile_vault_plaintext(&plaintext).await;
            self.vault.lock().last_error = None;
        } else {
            let backup = self.addons_backup();
            let pass = trimmed.to_owned();
            let (env, key) = tokio::task::spawn_blocking(move || seal_vault_with_passphrase(backup.as_bytes(), &pass))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
                .map_err(|e| AppError::invalid(e.to_string()))?;
            vault_secret_set(&secrets, encode_key_b64(&key))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't store vault key: {e}")))?;
            self.set_vault_prefs(VaultPrefs { enabled: true }).await?;
            self.db(move |s| s.put_extension_vault(&env.ciphertext_b64, &env.nonce_b64, &env.salt_b64, env.kdf_iters, true)).await?;
            self.vault.lock().last_error = None;
            self.sync_poke();
        }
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
            let (plaintext, key) = tokio::task::spawn_blocking(move || open_vault_with_passphrase(&env, &pass))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
                .map_err(|e| AppError::invalid(e.to_string()))?;
            vault_secret_set(&secrets, encode_key_b64(&key))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't store vault key: {e}")))?;
            self.set_vault_prefs(VaultPrefs { enabled: true }).await?;
            self.reconcile_vault_plaintext(&plaintext).await;
            self.vault.lock().last_error = None;
        } else {
            // No envelope downloaded yet (fresh device before first pull): derive a deterministic
            // placeholder check is impossible without the remote salt, so save the passphrase-less
            // enabled state? Actually we store the passphrase ONLY long enough? No, never store
            // plaintext passphrase. Ask user to sync first or derive with existing salt if present.
            let salt = [0u8; nimbus_security::VAULT_SALT_LEN];
            let pass = trimmed.to_owned();
            let _ = tokio::task::spawn_blocking(move || derive_vault_key(&pass, &salt, DEFAULT_PBKDF2_ITERS))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
                .map_err(|e| AppError::invalid(e.to_string()))?;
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
        {
            let mut v = self.vault.lock();
            v.pending_local_hosts.clear();
            v.last_error = None;
        }
        self.emit(AppEvent::SyncChanged);
        self.vault_status().await
    }

    /// Encrypt and queue the current local extensions using the cached 256-bit key.
    pub async fn vault_sync_now(&self) -> AppResult<VaultStatusView> {
        let prefs = self.vault_prefs().await?;
        if !prefs.enabled {
            return Err(AppError::invalid("Enable encrypted extension sync first"));
        }
        let Some(key) = self.cached_vault_key().await else {
            return Err(AppError::invalid("Unlock your extension vault first"));
        };
        self.encrypt_and_queue_local_vault(&key).await?;
        self.sync_poke();
        self.emit(AppEvent::SyncChanged);
        self.vault_status().await
    }

    async fn encrypt_and_queue_local_vault(&self, key: &[u8; nimbus_security::VAULT_KEY_LEN]) -> AppResult<()> {
        let existing = self.db(|s| s.get_extension_vault()).await?;
        let (salt, kdf_iters) = match existing {
            Some(r) => {
                use base64::Engine as _;
                let raw = base64::engine::general_purpose::STANDARD
                    .decode(r.salt_b64.trim())
                    .map_err(|_| AppError::invalid("stored vault salt is corrupt"))?;
                let salt: [u8; nimbus_security::VAULT_SALT_LEN] =
                    raw.try_into().map_err(|_| AppError::invalid("stored vault salt has invalid length"))?;
                (salt, r.kdf_iters)
            }
            None => {
                let mut salt = [0u8; nimbus_security::VAULT_SALT_LEN];
                getrandom::getrandom(&mut salt).map_err(|e| AppError::invalid(e.to_string()))?;
                (salt, DEFAULT_PBKDF2_ITERS)
            }
        };
        let backup = self.addons_backup();
        let key_copy = *key;
        let env = tokio::task::spawn_blocking(move || encrypt_vault(backup.as_bytes(), &key_copy, &salt, kdf_iters))
            .await
            .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
            .map_err(|e| AppError::invalid(e.to_string()))?;
        self.db(move |s| s.put_extension_vault(&env.ciphertext_b64, &env.nonce_b64, &env.salt_b64, env.kdf_iters, true)).await?;
        Ok(())
    }

    /// Called automatically after installing, removing, enabling, or reordering an extension.
    /// Does nothing if vault sync is disabled, locked, or currently restoring a remote vault.
    pub(crate) async fn push_vault_if_enabled(&self) {
        if self.vault.lock().restoring.load(Ordering::Relaxed) {
            return;
        }
        let Ok(prefs) = self.vault_prefs().await else { return };
        if !prefs.enabled {
            return;
        }
        let Some(key) = self.cached_vault_key().await else { return };
        if let Err(e) = self.encrypt_and_queue_local_vault(&key).await {
            tracing::warn!("could not update encrypted extension vault: {e}");
            self.vault.lock().last_error = Some(e.message);
            self.emit(AppEvent::SyncChanged);
            return;
        }
        self.sync_poke();
    }

    /// Called when sync pulls a newer encrypted extension vault envelope from another device.
    pub(crate) async fn on_remote_vault_changed(&self) {
        let Some(key) = self.cached_vault_key().await else {
            // Vault is locked on this device: emit SyncChanged so the UI shows the Unlock prompt.
            self.emit(AppEvent::SyncChanged);
            return;
        };
        let Ok(Some(row)) = self.db(|s| s.get_extension_vault()).await else { return };
        let env = VaultEnvelope {
            ciphertext_b64: row.ciphertext_b64,
            nonce_b64: row.nonce_b64,
            salt_b64: row.salt_b64,
            kdf_iters: row.kdf_iters,
        };
        let decrypted = tokio::task::spawn_blocking(move || decrypt_vault(&env, &key)).await;
        match decrypted {
            Ok(Ok(plaintext)) => {
                self.reconcile_vault_plaintext(&plaintext).await;
                self.vault.lock().last_error = None;
            }
            Ok(Err(e)) => {
                self.vault.lock().last_error = Some(e.to_string());
            }
            Err(e) => {
                self.vault.lock().last_error = Some(e.to_string());
            }
        }
        self.emit(AppEvent::SyncChanged);
    }

    /// Decrypt-side reconciliation: EVERY restored URL goes through `install_provider`, which
    /// enforces `SafeHttpClient` and `NetworkPolicy`. Any unapproved local/private/LAN host is
    /// skipped and recorded in `pending_local_hosts` (host only, never query/token) so the user
    /// must explicitly approve it on THIS device.
    async fn reconcile_vault_plaintext(&self, plaintext: &[u8]) {
        let Ok(text) = std::str::from_utf8(plaintext) else {
            self.vault.lock().last_error = Some("Decrypted vault data is not valid UTF-8".into());
            return;
        };
        let entries = match crate::addon_backup::parse(text) {
            Ok(e) => e,
            Err(msg) => {
                self.vault.lock().last_error = Some(msg);
                return;
            }
        };
        self.vault.lock().restoring.store(true, Ordering::Relaxed);
        let existing_urls: HashSet<String> = self.list_providers().into_iter().map(|p| p.manifest_url).collect();
        let mut pending_local = Vec::new();
        let mut installed_any = false;

        for entry in entries {
            let Ok(normalized) = crate::providers::normalize_input(&entry.url) else {
                continue;
            };
            if existing_urls.contains(&normalized) || existing_urls.contains(&entry.url) {
                continue;
            }
            match self.install_provider(&normalized).await {
                Ok(info) => {
                    installed_any = true;
                    if !entry.enabled {
                        let _ = self.set_provider_enabled(&info.manifest.id, false).await;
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

        let mut v = self.vault.lock();
        v.restoring.store(false, Ordering::Relaxed);
        v.pending_local_hosts = pending_local;
        drop(v);
        if installed_any {
            self.emit(AppEvent::ProvidersChanged);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::MemorySecrets;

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
        let status_a = core_a.vault_enable(&pairing).await.unwrap();
        assert!(status_a.enabled && status_a.unlocked && status_a.has_remote);

        let envelope = core_a.db(|s| s.get_extension_vault()).await.unwrap().unwrap();
        assert!(!envelope.ciphertext_b64.contains("manifest.json"), "ciphertext must be opaque");
        assert_eq!(envelope.kdf_iters, DEFAULT_PBKDF2_ITERS);
        assert!(secrets_a.get(VAULT_KEY_SECRET).unwrap().is_some(), "key cached in SecretStore");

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
}
