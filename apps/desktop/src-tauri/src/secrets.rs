//! Where the desktop app keeps the sync refresh token: Windows Credential
//! Manager, the macOS Keychain, or the Secret Service on Linux (GNOME
//! Keyring, KWallet). If none is available (e.g. a bare WSL install), it
//! falls back to a file in the app's data folder readable only by you, and
//! says so in the log.

use nimbus_application::SecretStore;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

const SERVICE: &str = "dev.nimbus.media";

pub struct DesktopSecrets {
    fallback: PathBuf,
    lock: Mutex<()>,
}

impl DesktopSecrets {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self { fallback: data_dir.join("sync-secrets.json"), lock: Mutex::new(()) }
    }

    fn read_file(&self) -> HashMap<String, String> {
        std::fs::read_to_string(&self.fallback).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn write_file(&self, map: &HashMap<String, String>) -> Result<(), String> {
        if map.is_empty() {
            let _ = std::fs::remove_file(&self.fallback);
            return Ok(());
        }
        let json = serde_json::to_string(map).map_err(|e| e.to_string())?;
        #[cfg(unix)]
        {
            use std::io::Write;
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(&self.fallback)
                .map_err(|e| e.to_string())?;
            f.write_all(json.as_bytes()).map_err(|e| e.to_string())
        }
        #[cfg(not(unix))]
        {
            std::fs::write(&self.fallback, json).map_err(|e| e.to_string())
        }
    }
}

impl SecretStore for DesktopSecrets {
    fn get(&self, key: &str) -> Option<String> {
        let _g = self.lock.lock().ok()?;
        if let Ok(v) = keyring::Entry::new(SERVICE, key).and_then(|e| e.get_password()) {
            return Some(v);
        }
        self.read_file().get(key).cloned()
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let _g = self.lock.lock().map_err(|e| e.to_string())?;
        match keyring::Entry::new(SERVICE, key).and_then(|e| e.set_password(value)) {
            Ok(()) => {
                // Don't leave an older copy in the fallback file.
                let mut m = self.read_file();
                if m.remove(key).is_some() {
                    let _ = self.write_file(&m);
                }
                Ok(())
            }
            Err(e) => {
                tracing::warn!("no OS credential store ({e}); keeping the sync sign-in in {}", self.fallback.display());
                let mut m = self.read_file();
                m.insert(key.to_owned(), value.to_owned());
                self.write_file(&m)
            }
        }
    }

    fn delete(&self, key: &str) {
        let Ok(_g) = self.lock.lock() else { return };
        if let Ok(e) = keyring::Entry::new(SERVICE, key) {
            let _ = e.delete_credential();
        }
        let mut m = self.read_file();
        if m.remove(key).is_some() {
            let _ = self.write_file(&m);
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
