//! Where the desktop app keeps the sync refresh token: Windows Credential
//! Manager, the macOS Keychain, or the Secret Service on Linux (GNOME
//! Keyring, KWallet). If none is available (e.g. a bare WSL install), it
//! falls back to a file in the app's data folder readable only by you, and
//! says so in the log. That file is replaced in one step on every write (see
//! [`crate::private_file`]), so a crash can't leave half a sign-in behind.

use nimbus_application::SecretStore;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

const SERVICE: &str = "dev.nimbus.media";

struct Cache {
    /// What the fallback file holds, read once; every write goes to the file and here.
    file: HashMap<String, String>,
    /// The OS credential store failed once, so it isn't asked again (and the log isn't filled with the same warning).
    keyring_unavailable: bool,
}

pub struct DesktopSecrets {
    fallback: PathBuf,
    cache: Mutex<Cache>,
}

impl DesktopSecrets {
    pub fn new(data_dir: &std::path::Path) -> Self {
        let fallback = data_dir.join("sync-secrets.json");
        // Older versions could leave it readable by other users.
        crate::private_file::tighten(&fallback);
        let file = Self::read_file(&fallback);
        Self { fallback, cache: Mutex::new(Cache { file, keyring_unavailable: false }) }
    }

    fn read_file(path: &std::path::Path) -> HashMap<String, String> {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn write_file(&self, map: &HashMap<String, String>) -> Result<(), String> {
        if map.is_empty() {
            let _ = std::fs::remove_file(&self.fallback);
            return Ok(());
        }
        let json = serde_json::to_string(map).map_err(|e| e.to_string())?;
        crate::private_file::write(&self.fallback, json.as_bytes()).map_err(|e| e.to_string())
    }
}

impl SecretStore for DesktopSecrets {
    fn get(&self, key: &str) -> Option<String> {
        let mut c = self.cache.lock().ok()?;
        if !c.keyring_unavailable {
            match keyring::Entry::new(SERVICE, key).and_then(|e| e.get_password()) {
                Ok(v) => return Some(v),
                Err(keyring::Error::NoEntry) => {}
                Err(_) => c.keyring_unavailable = true,
            }
        }
        c.file.get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let mut c = self.cache.lock().map_err(|e| e.to_string())?;
        if !c.keyring_unavailable {
            match keyring::Entry::new(SERVICE, key).and_then(|e| e.set_password(value)) {
                Ok(()) => {
                    // Don't leave an older copy in the fallback file.
                    if c.file.remove(key).is_some() {
                        let _ = self.write_file(&c.file);
                    }
                    return Ok(());
                }
                Err(e) => {
                    c.keyring_unavailable = true;
                    tracing::warn!("no OS credential store ({e}); keeping the sync sign-in in {}", self.fallback.display());
                }
            }
        }
        c.file.insert(key.to_owned(), value.to_owned());
        self.write_file(&c.file)
    }

    fn delete(&self, key: &str) {
        let Ok(mut c) = self.cache.lock() else { return };
        if !c.keyring_unavailable
            && let Ok(e) = keyring::Entry::new(SERVICE, key)
        {
            let _ = e.delete_credential();
        }
        if c.file.remove(key).is_some() {
            let _ = self.write_file(&c.file);
        }
    }
}

/// A readable name for this computer in the account's device list.
pub fn device_name() -> String {
    let host = std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_owned()))
        .filter(|s| !s.is_empty());
    match host {
        Some(h) => format!("Nimbus on {h}"),
        None => "Nimbus desktop".into(),
    }
}
