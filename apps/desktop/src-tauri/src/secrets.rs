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

/// The OS credential store, behind a trait so tests can stand in for it.
trait Keyring: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

struct OsKeyring;

impl Keyring for OsKeyring {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        match keyring::Entry::new(SERVICE, key).and_then(|e| e.get_password()) {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        keyring::Entry::new(SERVICE, key).and_then(|e| e.set_password(value)).map_err(|e| e.to_string())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        match keyring::Entry::new(SERVICE, key).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

struct Cache {
    /// What the fallback file holds, once it has been read; every write goes to the file and here.
    file: Option<HashMap<String, String>>,
    /// The log already says the OS credential store can't be written to.
    warned: bool,
}

pub struct DesktopSecrets {
    fallback: PathBuf,
    keyring: Box<dyn Keyring>,
    cache: Mutex<Cache>,
}

impl DesktopSecrets {
    pub fn new(data_dir: &std::path::Path) -> Self {
        Self::with_keyring(data_dir, Box::new(OsKeyring))
    }

    fn with_keyring(data_dir: &std::path::Path, keyring: Box<dyn Keyring>) -> Self {
        let fallback = data_dir.join("sync-secrets.json");
        // Older versions could leave it readable by other users.
        crate::private_file::tighten(&fallback);
        Self { fallback, keyring, cache: Mutex::new(Cache { file: None, warned: false }) }
    }

    /// The fallback file's contents. A file that can't be read is an error (and is read again next time), so it isn't
    /// taken for an empty one; one that doesn't parse holds nothing that could ever be used.
    fn file<'a>(&self, cache: &'a mut Option<HashMap<String, String>>) -> Result<&'a mut HashMap<String, String>, String> {
        let map = match cache.take() {
            Some(map) => map,
            None => match std::fs::read(&self.fallback) {
                Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
                Err(e) => return Err(format!("can't read {}: {e}", self.fallback.display())),
            },
        };
        Ok(cache.insert(map))
    }

    fn write_file(&self, map: &HashMap<String, String>) -> Result<(), String> {
        if map.is_empty() {
            return match std::fs::remove_file(&self.fallback) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                _ => Ok(()),
            };
        }
        let json = serde_json::to_string(map).map_err(|e| e.to_string())?;
        crate::private_file::write(&self.fallback, json.as_bytes()).map_err(|e| e.to_string())
    }
}

impl SecretStore for DesktopSecrets {
    /// The fallback file comes first: it only holds a secret the OS store wouldn't take, so it is the newer of the two.
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        let mut c = self.cache.lock().map_err(|e| e.to_string())?;
        if let Some(v) = self.file(&mut c.file)?.get(key) {
            return Ok(Some(v.clone()));
        }
        self.keyring.get(key)
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        let mut guard = self.cache.lock().map_err(|e| e.to_string())?;
        let Cache { file, warned } = &mut *guard;
        let file = self.file(file)?;
        match self.keyring.set(key, value) {
            Ok(()) => {
                // Don't leave an older copy in the fallback file, where it would win. If it can't be taken out,
                // put the new value there instead.
                if file.remove(key).is_some() && self.write_file(file).is_err() {
                    file.insert(key.to_owned(), value.to_owned());
                    return self.write_file(file);
                }
                Ok(())
            }
            Err(e) => {
                if !std::mem::replace(warned, true) {
                    tracing::warn!("no OS credential store ({e}); keeping the sync sign-in in {}", self.fallback.display());
                }
                file.insert(key.to_owned(), value.to_owned());
                self.write_file(file)
            }
        }
    }

    fn delete(&self, key: &str) {
        let Ok(mut c) = self.cache.lock() else { return };
        if let Err(e) = self.keyring.delete(key) {
            tracing::warn!("couldn't remove the sign-in from the OS credential store: {e}");
        }
        let removed = match self.file(&mut c.file) {
            Ok(file) => match file.remove(key) {
                Some(_) => self.write_file(file),
                None => Ok(()),
            },
            // Unreadable, so it can't be edited: take the whole file away.
            Err(_) => self.write_file(&HashMap::new()),
        };
        if let Err(e) = removed {
            tracing::warn!("couldn't remove the sign-in from {}: {e}", self.fallback.display());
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[derive(Default)]
    struct FakeKeyring {
        stored: Mutex<Option<String>>,
        broken: std::sync::atomic::AtomicBool,
    }

    impl FakeKeyring {
        fn set_broken(&self, broken: bool) {
            self.broken.store(broken, std::sync::atomic::Ordering::SeqCst);
        }
        fn check(&self) -> Result<(), String> {
            if self.broken.load(std::sync::atomic::Ordering::SeqCst) { Err("locked".into()) } else { Ok(()) }
        }
    }

    impl Keyring for Arc<FakeKeyring> {
        fn get(&self, _: &str) -> Result<Option<String>, String> {
            self.check()?;
            Ok(self.stored.lock().unwrap().clone())
        }
        fn set(&self, _: &str, value: &str) -> Result<(), String> {
            self.check()?;
            *self.stored.lock().unwrap() = Some(value.to_owned());
            Ok(())
        }
        fn delete(&self, _: &str) -> Result<(), String> {
            self.check()?;
            *self.stored.lock().unwrap() = None;
            Ok(())
        }
    }

    fn setup() -> (tempfile_dir::Dir, Arc<FakeKeyring>, DesktopSecrets) {
        let dir = tempfile_dir::Dir::new();
        let keyring = Arc::new(FakeKeyring::default());
        let secrets = DesktopSecrets::with_keyring(&dir.0, Box::new(keyring.clone()));
        (dir, keyring, secrets)
    }

    mod tempfile_dir {
        pub struct Dir(pub std::path::PathBuf);
        impl Dir {
            pub fn new() -> Self {
                static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
                let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let path = std::env::temp_dir().join(format!("nimbus-secrets-{}-{n}", std::process::id()));
                let _ = std::fs::remove_dir_all(&path);
                std::fs::create_dir_all(&path).unwrap();
                Self(path)
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }

    #[test]
    fn a_locked_credential_store_is_an_error_not_a_missing_secret() {
        let (_dir, keyring, secrets) = setup();
        assert_eq!(secrets.get("k"), Ok(None));
        secrets.set("k", "token").unwrap();
        keyring.set_broken(true);
        assert!(secrets.get("k").is_err());
        keyring.set_broken(false);
        assert_eq!(secrets.get("k"), Ok(Some("token".into())), "asked again once it works");
    }

    #[test]
    fn the_newer_token_in_the_fallback_file_wins_and_both_places_are_cleared() {
        let (dir, keyring, secrets) = setup();
        secrets.set("k", "old").unwrap();
        keyring.set_broken(true);
        secrets.set("k", "new").unwrap();
        keyring.set_broken(false);
        // The next run, with the old token still in the OS store.
        let secrets = DesktopSecrets::with_keyring(&dir.0, Box::new(keyring.clone()));
        assert_eq!(secrets.get("k"), Ok(Some("new".into())));
        secrets.delete("k");
        assert_eq!(secrets.get("k"), Ok(None));
        assert!(keyring.stored.lock().unwrap().is_none());
    }

    #[test]
    fn a_fallback_file_that_cant_be_read_is_not_taken_for_an_empty_one() {
        let (dir, _keyring, secrets) = setup();
        // A folder in the file's place can't be read as a file.
        std::fs::create_dir(dir.0.join("sync-secrets.json")).unwrap();
        assert!(secrets.get("k").is_err());
        std::fs::remove_dir(dir.0.join("sync-secrets.json")).unwrap();
        assert_eq!(secrets.get("k"), Ok(None));
    }
}
