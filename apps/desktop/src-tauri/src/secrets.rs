//! Where the desktop app keeps the sync refresh token: Windows Credential
//! Manager, the macOS Keychain, or the Secret Service on Linux (GNOME
//! Keyring, KWallet). If none is available (e.g. a bare WSL install), it
//! falls back to a file in the app's data folder readable only by you, and
//! says so in the log. That file is replaced in one step on every write (see
//! [`crate::private_file`]), so a crash can't leave half a sign-in behind.

use nimbus_application::SecretStore;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::hkdf::{HKDF_SHA256, KeyType, Salt};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

const SERVICE: &str = "dev.nimbus.media";
const ENVELOPE_VERSION: u8 = 1;
const ENVELOPE_INFO: &[u8] = b"nimbus-desktop-fallback-secrets-v1";
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;

#[derive(Serialize, Deserialize)]
struct EncryptedFallback {
    v: u8,
    salt: String,
    nonce: String,
    ciphertext: String,
}

struct Aes256KeyLen;
impl KeyType for Aes256KeyLen {
    fn len(&self) -> usize {
        32
    }
}

/// Build zero-interaction machine-bound input keying material for the fallback secret file.
/// On Nimbus OS, `/etc/machine-id` is bind-mounted persistently from `/data/etc/machine-id` across
/// RAUC A/B updates; if absent or empty (e.g. bare container/CI), falls back gracefully to host/user identity.
fn machine_binding_ikm(fallback_path: &Path) -> Vec<u8> {
    let mut ikm = Vec::with_capacity(128);
    ikm.extend_from_slice(ENVELOPE_INFO);
    ikm.push(0);

    #[cfg(target_os = "linux")]
    {
        let machine_id = std::fs::read_to_string("/etc/machine-id")
            .ok()
            .or_else(|| std::fs::read_to_string("/var/lib/dbus/machine-id").ok())
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        if let Some(id) = machine_id {
            ikm.extend_from_slice(b"mid:");
            ikm.extend_from_slice(id.as_bytes());
        } else {
            let host = std::fs::read_to_string("/etc/hostname").ok().or_else(|| std::env::var("HOSTNAME").ok()).unwrap_or_default();
            ikm.extend_from_slice(b"host:");
            ikm.extend_from_slice(host.trim().as_bytes());
        }
        ikm.push(0);
        // SAFETY: `geteuid` is always safe to call and has no preconditions.
        let uid = unsafe { libc::geteuid() };
        ikm.extend_from_slice(&uid.to_le_bytes());
    }

    #[cfg(not(target_os = "linux"))]
    {
        for var in ["COMPUTERNAME", "HOSTNAME", "USERDOMAIN", "USERNAME", "USER", "HOME"] {
            if let Ok(v) = std::env::var(var)
                && !v.trim().is_empty()
            {
                ikm.extend_from_slice(var.as_bytes());
                ikm.push(b'=');
                ikm.extend_from_slice(v.trim().as_bytes());
                ikm.push(0);
            }
        }
    }

    ikm.push(0);
    if let Some(name) = fallback_path.file_name().and_then(|n| n.to_str()) {
        ikm.extend_from_slice(name.as_bytes());
    }
    ikm
}

fn derive_fallback_key(ikm: &[u8], salt: &[u8; SALT_LEN]) -> Result<LessSafeKey, String> {
    let prk = Salt::new(HKDF_SHA256, salt).extract(ikm);
    let okm = prk.expand(&[ENVELOPE_INFO], Aes256KeyLen).map_err(|_| "failed to expand fallback key".to_owned())?;
    let mut raw = [0u8; 32];
    okm.fill(&mut raw).map_err(|_| "failed to fill fallback key".to_owned())?;
    let unbound = UnboundKey::new(&AES_256_GCM, &raw).map_err(|_| "failed to initialize AES-256-GCM key".to_owned())?;
    Ok(LessSafeKey::new(unbound))
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

fn hex_decode(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    let (pairs, rem) = s.as_bytes().as_chunks::<2>();
    if !rem.is_empty() {
        return Err("invalid hex length".into());
    }
    let mut out = Vec::with_capacity(pairs.len());
    for pair in pairs {
        let hi = (pair[0] as char).to_digit(16).ok_or_else(|| "invalid hex".to_owned())?;
        let lo = (pair[1] as char).to_digit(16).ok_or_else(|| "invalid hex".to_owned())?;
        out.push(((hi << 4) | lo) as u8);
    }
    Ok(out)
}

fn encrypt_fallback_map(map: &HashMap<String, String>, ikm: &[u8]) -> Result<Vec<u8>, String> {
    let mut salt = [0u8; SALT_LEN];
    let mut nonce = [0u8; NONCE_LEN];
    getrandom::getrandom(&mut salt).map_err(|e| format!("failed to generate salt: {e}"))?;
    getrandom::getrandom(&mut nonce).map_err(|e| format!("failed to generate nonce: {e}"))?;

    let key = derive_fallback_key(ikm, &salt)?;
    let mut buf = serde_json::to_vec(map).map_err(|e| e.to_string())?;
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(ENVELOPE_INFO), &mut buf)
        .map_err(|_| "failed to encrypt fallback secrets".to_owned())?;

    let env = EncryptedFallback { v: ENVELOPE_VERSION, salt: hex_encode(&salt), nonce: hex_encode(&nonce), ciphertext: hex_encode(&buf) };
    serde_json::to_vec(&env).map_err(|e| e.to_string())
}

fn decrypt_fallback_envelope(env: &EncryptedFallback, ikm: &[u8]) -> Result<HashMap<String, String>, String> {
    if env.v != ENVELOPE_VERSION {
        return Err(format!("unsupported fallback secret version {}", env.v));
    }
    let salt_vec = hex_decode(&env.salt)?;
    let salt: [u8; SALT_LEN] = salt_vec.try_into().map_err(|_| "invalid fallback salt length".to_owned())?;
    let nonce_vec = hex_decode(&env.nonce)?;
    let nonce: [u8; NONCE_LEN] = nonce_vec.try_into().map_err(|_| "invalid fallback nonce length".to_owned())?;
    let mut ct = hex_decode(&env.ciphertext)?;

    let key = derive_fallback_key(ikm, &salt)?;
    let plain = key
        .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(ENVELOPE_INFO), &mut ct)
        .map_err(|_| "could not decrypt fallback secrets (wrong machine or corrupted file)".to_owned())?;
    serde_json::from_slice(plain).map_err(|e| format!("fallback secrets JSON invalid: {e}"))
}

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

    /// The fallback file's contents. A file that can't be read or decrypted is an error (and is read again next time),
    /// so it isn't taken for an empty one; legacy plaintext files migrate transparently to encrypted v1 format.
    fn file<'a>(&self, cache: &'a mut Option<HashMap<String, String>>) -> Result<&'a mut HashMap<String, String>, String> {
        let map = match cache.take() {
            Some(map) => map,
            None => match std::fs::read(&self.fallback) {
                Ok(bytes) => {
                    let ikm = machine_binding_ikm(&self.fallback);
                    if let Ok(env) = serde_json::from_slice::<EncryptedFallback>(&bytes) {
                        decrypt_fallback_envelope(&env, &ikm)?
                    } else if let Ok(legacy) = serde_json::from_slice::<HashMap<String, String>>(&bytes) {
                        // Transparently migrate legacy plaintext fallback secrets to encrypted v1 envelope.
                        if !legacy.is_empty()
                            && let Err(e) = self.write_file(&legacy)
                        {
                            tracing::warn!("couldn't migrate legacy fallback secrets file to encrypted format: {e}");
                        }
                        legacy
                    } else {
                        HashMap::new()
                    }
                }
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
        let ikm = machine_binding_ikm(&self.fallback);
        let encrypted = encrypt_fallback_map(map, &ikm)?;
        crate::private_file::write(&self.fallback, &encrypted).map_err(|e| e.to_string())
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
                    tracing::warn!(
                        "no OS credential store ({e}); storing secrets in encrypted owner-only fallback file {}",
                        self.fallback.display()
                    );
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

    #[test]
    fn fallback_file_is_encrypted_at_rest_detects_tampering_and_migrates_legacy_plaintext() {
        let (dir, keyring, secrets) = setup();
        keyring.set_broken(true);
        secrets.set("sync.refresh", "super-secret-refresh-token").unwrap();

        // Raw file on disk must be encrypted v1 envelope, never plaintext.
        let raw = std::fs::read_to_string(dir.0.join("sync-secrets.json")).unwrap();
        assert!(!raw.contains("super-secret-refresh-token"), "fallback file must not store plaintext secret");
        assert!(raw.contains("\"v\":1") && raw.contains("\"ciphertext\""), "unexpected envelope: {raw}");

        // Fresh DesktopSecrets instance decrypts cleanly on reload.
        let reloaded = DesktopSecrets::with_keyring(&dir.0, Box::new(keyring.clone()));
        assert_eq!(reloaded.get("sync.refresh"), Ok(Some("super-secret-refresh-token".into())));

        // Tampered ciphertext returns an error rather than pretending the store is empty.
        let mut env: EncryptedFallback = serde_json::from_str(&raw).unwrap();
        env.ciphertext.replace_range(0..2, if env.ciphertext.starts_with("00") { "ff" } else { "00" });
        std::fs::write(dir.0.join("sync-secrets.json"), serde_json::to_vec(&env).unwrap()).unwrap();
        let tampered = DesktopSecrets::with_keyring(&dir.0, Box::new(keyring.clone()));
        assert!(tampered.get("sync.refresh").is_err(), "tampered ciphertext must fail authentication");

        // Legacy plaintext JSON migrates transparently to encrypted v1 envelope on read.
        std::fs::write(dir.0.join("sync-secrets.json"), br#"{"legacy.key":"legacy-secret-val"}"#).unwrap();
        let migrated = DesktopSecrets::with_keyring(&dir.0, Box::new(keyring));
        assert_eq!(migrated.get("legacy.key"), Ok(Some("legacy-secret-val".into())));
        let upgraded_raw = std::fs::read_to_string(dir.0.join("sync-secrets.json")).unwrap();
        assert!(!upgraded_raw.contains("legacy-secret-val"), "legacy plaintext must be re-encrypted on disk");
        assert!(upgraded_raw.contains("\"v\":1"));
    }
}
