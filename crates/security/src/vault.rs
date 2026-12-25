//! Zero-knowledge client-side encryption for the extension vault.
//!
//! Uses `ring::pbkdf2` (PBKDF2-HMAC-SHA256, 210,000 iterations by default) to
//! derive a 256-bit key from a user Vault Passphrase or generated 6-word
//! pairing key, and `ring::aead::AES_256_GCM` with a fresh 96-bit `getrandom`
//! nonce for authenticated encryption.
//!
//! The sync server only ever receives the opaque [`VaultEnvelope`] (base64
//! ciphertext, nonce, salt, iteration count) and never sees the key,
//! passphrase, extension URLs, or embedded tokens.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::pbkdf2;
use serde::{Deserialize, Serialize};
use std::num::NonZeroU32;

/// Default PBKDF2-HMAC-SHA256 iteration count (OWASP recommended baseline).
pub const DEFAULT_PBKDF2_ITERS: u32 = 210_000;
/// Minimum accepted iteration count when decrypting a remote envelope.
pub const MIN_PBKDF2_ITERS: u32 = 100_000;
/// Maximum accepted iteration count to avoid CPU-exhaustion DoS.
pub const MAX_PBKDF2_ITERS: u32 = 1_000_000;
/// AES-256 key length in bytes.
pub const VAULT_KEY_LEN: usize = 32;
/// PBKDF2 salt length in bytes.
pub const VAULT_SALT_LEN: usize = 16;
/// AES-GCM nonce length in bytes (96 bits).
pub const VAULT_NONCE_LEN: usize = 12;
/// Maximum allowed ciphertext length in bytes (including the 16-byte GCM tag).
pub const MAX_VAULT_CIPHERTEXT_BYTES: usize = 64 * 1024;
/// AES-GCM authentication tag length in bytes.
const GCM_TAG_LEN: usize = 16;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultEnvelope {
    pub ciphertext_b64: String,
    pub nonce_b64: String,
    pub salt_b64: String,
    pub kdf_iters: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum VaultError {
    #[error("vault passphrase must not be empty")]
    EmptyPassphrase,
    #[error("vault key derivation iterations ({0}) out of allowed range ({MIN_PBKDF2_ITERS}..={MAX_PBKDF2_ITERS})")]
    InvalidIterations(u32),
    #[error("vault payload exceeds the {MAX_VAULT_CIPHERTEXT_BYTES}-byte encrypted limit")]
    PayloadTooLarge,
    #[error("vault envelope is malformed: {0}")]
    InvalidEnvelope(String),
    #[error("vault key encoding is invalid")]
    InvalidKey,
    #[error("could not generate cryptographic randomness: {0}")]
    Random(String),
    #[error("could not encrypt vault payload")]
    EncryptFailed,
    #[error("could not decrypt vault: wrong passphrase or corrupted data")]
    DecryptFailed,
}

fn validate_iters(iters: u32) -> Result<NonZeroU32, VaultError> {
    if !(MIN_PBKDF2_ITERS..=MAX_PBKDF2_ITERS).contains(&iters) {
        return Err(VaultError::InvalidIterations(iters));
    }
    NonZeroU32::new(iters).ok_or(VaultError::InvalidIterations(iters))
}

fn random_bytes<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut buf = [0u8; N];
    getrandom::getrandom(&mut buf).map_err(|e| VaultError::Random(e.to_string()))?;
    Ok(buf)
}

/// Derive a 256-bit AES key from a passphrase and salt using PBKDF2-HMAC-SHA256.
pub fn derive_vault_key(passphrase: &str, salt: &[u8], iterations: u32) -> Result<[u8; VAULT_KEY_LEN], VaultError> {
    let trimmed = passphrase.trim();
    if trimmed.is_empty() {
        return Err(VaultError::EmptyPassphrase);
    }
    if salt.len() != VAULT_SALT_LEN {
        return Err(VaultError::InvalidEnvelope(format!("salt must be {VAULT_SALT_LEN} bytes")));
    }
    let iters = validate_iters(iterations)?;
    let mut key = [0u8; VAULT_KEY_LEN];
    pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, iters, salt, trimmed.as_bytes(), &mut key);
    Ok(key)
}

/// Encode a 256-bit vault key as standard base64 for storage in the OS `SecretStore`.
pub fn encode_key_b64(key: &[u8; VAULT_KEY_LEN]) -> String {
    STANDARD.encode(key)
}

/// Decode a base64-encoded 256-bit vault key retrieved from the OS `SecretStore`.
pub fn decode_key_b64(raw: &str) -> Result<[u8; VAULT_KEY_LEN], VaultError> {
    let bytes = STANDARD.decode(raw.trim()).map_err(|_| VaultError::InvalidKey)?;
    bytes.try_into().map_err(|_| VaultError::InvalidKey)
}

/// Encrypt `plaintext` with `key` and a fresh 96-bit random nonce.
pub fn encrypt_vault(
    plaintext: &[u8],
    key: &[u8; VAULT_KEY_LEN],
    salt: &[u8; VAULT_SALT_LEN],
    kdf_iters: u32,
) -> Result<VaultEnvelope, VaultError> {
    validate_iters(kdf_iters)?;
    if plaintext.len().saturating_add(GCM_TAG_LEN) > MAX_VAULT_CIPHERTEXT_BYTES {
        return Err(VaultError::PayloadTooLarge);
    }
    let nonce_bytes = random_bytes::<VAULT_NONCE_LEN>()?;
    let unbound = UnboundKey::new(&AES_256_GCM, key).map_err(|_| VaultError::EncryptFailed)?;
    let cipher = LessSafeKey::new(unbound);
    let mut buf = plaintext.to_vec();
    cipher
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce_bytes), Aad::empty(), &mut buf)
        .map_err(|_| VaultError::EncryptFailed)?;
    if buf.len() > MAX_VAULT_CIPHERTEXT_BYTES {
        return Err(VaultError::PayloadTooLarge);
    }
    Ok(VaultEnvelope {
        ciphertext_b64: STANDARD.encode(buf),
        nonce_b64: STANDARD.encode(nonce_bytes),
        salt_b64: STANDARD.encode(salt),
        kdf_iters,
    })
}

/// Decrypt an opaque [`VaultEnvelope`] with a 256-bit vault key.
pub fn decrypt_vault(envelope: &VaultEnvelope, key: &[u8; VAULT_KEY_LEN]) -> Result<Vec<u8>, VaultError> {
    validate_iters(envelope.kdf_iters)?;
    let salt = STANDARD.decode(envelope.salt_b64.trim()).map_err(|_| VaultError::InvalidEnvelope("bad salt base64".into()))?;
    if salt.len() != VAULT_SALT_LEN {
        return Err(VaultError::InvalidEnvelope(format!("salt must be {VAULT_SALT_LEN} bytes")));
    }
    let nonce_raw = STANDARD.decode(envelope.nonce_b64.trim()).map_err(|_| VaultError::InvalidEnvelope("bad nonce base64".into()))?;
    let nonce_bytes: [u8; VAULT_NONCE_LEN] =
        nonce_raw.try_into().map_err(|_| VaultError::InvalidEnvelope(format!("nonce must be {VAULT_NONCE_LEN} bytes")))?;
    let mut ciphertext =
        STANDARD.decode(envelope.ciphertext_b64.trim()).map_err(|_| VaultError::InvalidEnvelope("bad ciphertext base64".into()))?;
    if ciphertext.len() < GCM_TAG_LEN {
        return Err(VaultError::InvalidEnvelope("ciphertext too short".into()));
    }
    if ciphertext.len() > MAX_VAULT_CIPHERTEXT_BYTES {
        return Err(VaultError::PayloadTooLarge);
    }
    let unbound = UnboundKey::new(&AES_256_GCM, key).map_err(|_| VaultError::DecryptFailed)?;
    let cipher = LessSafeKey::new(unbound);
    let plaintext = cipher
        .open_in_place(Nonce::assume_unique_for_key(nonce_bytes), Aad::empty(), &mut ciphertext)
        .map_err(|_| VaultError::DecryptFailed)?;
    Ok(plaintext.to_vec())
}

/// Derive a fresh salt + key from `passphrase` (210,000 PBKDF2-HMAC-SHA256 iterations)
/// and encrypt `plaintext`. Returns both the encrypted envelope and the derived key
/// so the caller can cache the key in the OS `SecretStore`.
pub fn seal_vault_with_passphrase(plaintext: &[u8], passphrase: &str) -> Result<(VaultEnvelope, [u8; VAULT_KEY_LEN]), VaultError> {
    let salt = random_bytes::<VAULT_SALT_LEN>()?;
    let key = derive_vault_key(passphrase, &salt, DEFAULT_PBKDF2_ITERS)?;
    let envelope = encrypt_vault(plaintext, &key, &salt, DEFAULT_PBKDF2_ITERS)?;
    Ok((envelope, key))
}

/// Derive the key from `passphrase` using the envelope's salt and iteration count,
/// then decrypt and verify the envelope.
pub fn open_vault_with_passphrase(envelope: &VaultEnvelope, passphrase: &str) -> Result<(Vec<u8>, [u8; VAULT_KEY_LEN]), VaultError> {
    validate_iters(envelope.kdf_iters)?;
    let salt = STANDARD.decode(envelope.salt_b64.trim()).map_err(|_| VaultError::InvalidEnvelope("bad salt base64".into()))?;
    let key = derive_vault_key(passphrase, &salt, envelope.kdf_iters)?;
    let plaintext = decrypt_vault(envelope, &key)?;
    Ok((plaintext, key))
}

/// 256 short, distinct, easy-to-type English words (1 byte per word, zero modulo bias).
const PAIRING_WORDS: &[&str; 256] = &[
    "acorn", "amber", "anchor", "apple", "apron", "arbor", "archer", "arena",
    "arrow", "aspen", "atlas", "attic", "autumn", "badge", "baker", "bamboo",
    "barrel", "basin", "beacon", "berry", "birch", "blade", "bloom", "board",
    "boulder", "breeze", "brick", "bridge", "brook", "brush", "cabin", "cactus",
    "camel", "canal", "candle", "canyon", "cargo", "carpet", "castle", "cedar",
    "cello", "chalk", "charm", "cherry", "chess", "chime", "cider", "circle",
    "cliff", "clock", "cloud", "clover", "coach", "cobalt", "coffee", "comet",
    "compass", "copper", "coral", "cotton", "cove", "crane", "creek", "crest",
    "crown", "crystal", "daisy", "dawn", "delta", "desert", "dock", "drift",
    "drum", "dune", "eagle", "echo", "ember", "emerald", "engine", "fable",
    "falcon", "feather", "ferry", "field", "fig", "finch", "fjord", "flame",
    "flint", "flora", "flute", "forest", "forge", "fossil", "fox", "frost",
    "gable", "garden", "garnet", "gate", "gecko", "ginger", "glade", "glass",
    "glen", "globe", "grain", "grape", "grove", "guitar", "harbor", "harp",
    "haven", "hazel", "hearth", "heath", "helm", "heron", "hill", "hollow",
    "honey", "horizon", "hound", "indigo", "inlet", "island", "ivory", "jade",
    "jasper", "jetty", "juniper", "kayak", "kettle", "kite", "knoll", "lagoon",
    "larch", "lark", "laurel", "leaf", "ledge", "lemon", "lichen", "lilac",
    "linden", "linen", "lotus", "lunar", "maple", "marble", "marsh", "meadow",
    "melon", "mesa", "mint", "mirror", "mist", "moss", "moth", "mount",
    "mulberry", "nectar", "needle", "nettle", "nimbus", "noble", "north", "nutmeg",
    "oak", "oasis", "ocean", "ochre", "olive", "onyx", "opal", "orbit",
    "orchid", "osprey", "otter", "owl", "paddle", "palm", "panda", "paper",
    "path", "peach", "pearl", "pebble", "peony", "pepper", "petal", "pine",
    "planet", "plaza", "plover", "plum", "pocket", "poplar", "porch", "prairie",
    "prism", "puffin", "quartz", "quill", "quilt", "radish", "rain", "raven",
    "reed", "ridge", "ripple", "river", "robin", "rock", "rowan", "ruby",
    "rush", "saffron", "sage", "sail", "salmon", "sand", "scarf", "seed",
    "shade", "shell", "shore", "silver", "slate", "slope", "smoke", "snow",
    "solar", "sorrel", "spark", "sparrow", "spire", "spruce", "star", "stone",
    "stork", "storm", "stream", "sugar", "summit", "sun", "swift", "tangle",
    "thistle", "thorn", "thrush", "tide", "timber", "topaz", "trail", "willow",
];

/// Generate a random 6-word hyphen-separated pairing key (48 bits of entropy,
/// designed to be entered comfortably on a TV remote and strengthened by
/// 210,000 PBKDF2-HMAC-SHA256 iterations).
pub fn generate_pairing_key() -> Result<String, VaultError> {
    let idx = random_bytes::<6>()?;
    let words: Vec<&str> = idx.iter().map(|&b| PAIRING_WORDS[b as usize]).collect();
    Ok(words.join("-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_with_passphrase_and_cached_key() {
        let secret = br#"{"format":"nimbus-addons","version":1,"addons":[{"url":"https://addon.example/tok/manifest.json","enabled":true}]}"#;
        let (env, key) = seal_vault_with_passphrase(secret, "correct horse battery staple").unwrap();
        assert_eq!(env.kdf_iters, DEFAULT_PBKDF2_ITERS);
        assert!(!env.ciphertext_b64.contains("addon.example"));

        let (opened, key2) = open_vault_with_passphrase(&env, "correct horse battery staple").unwrap();
        assert_eq!(opened, secret);
        assert_eq!(key, key2);

        let key_b64 = encode_key_b64(&key);
        let decoded = decode_key_b64(&key_b64).unwrap();
        assert_eq!(decrypt_vault(&env, &decoded).unwrap(), secret);
    }

    #[test]
    fn fresh_nonces_produce_distinct_ciphertexts() {
        let salt = [7u8; VAULT_SALT_LEN];
        let key = derive_vault_key("my-passphrase", &salt, DEFAULT_PBKDF2_ITERS).unwrap();
        let a = encrypt_vault(b"same payload", &key, &salt, DEFAULT_PBKDF2_ITERS).unwrap();
        let b = encrypt_vault(b"same payload", &key, &salt, DEFAULT_PBKDF2_ITERS).unwrap();
        assert_ne!(a.nonce_b64, b.nonce_b64);
        assert_ne!(a.ciphertext_b64, b.ciphertext_b64);
    }

    #[test]
    fn rejects_wrong_passphrase_and_tampered_ciphertext() {
        let (mut env, key) = seal_vault_with_passphrase(b"hello vault", "right-pass").unwrap();
        assert_eq!(open_vault_with_passphrase(&env, "wrong-pass"), Err(VaultError::DecryptFailed));

        let mut raw = STANDARD.decode(&env.ciphertext_b64).unwrap();
        raw[0] ^= 0xFF;
        env.ciphertext_b64 = STANDARD.encode(raw);
        assert_eq!(decrypt_vault(&env, &key), Err(VaultError::DecryptFailed));
    }

    #[test]
    fn enforces_size_and_iteration_bounds() {
        let salt = [1u8; VAULT_SALT_LEN];
        let key = [2u8; VAULT_KEY_LEN];
        let too_big = vec![0u8; MAX_VAULT_CIPHERTEXT_BYTES]; // plus 16-byte tag exceeds 64 KB
        assert_eq!(encrypt_vault(&too_big, &key, &salt, DEFAULT_PBKDF2_ITERS), Err(VaultError::PayloadTooLarge));

        let max_ok = vec![0x42u8; MAX_VAULT_CIPHERTEXT_BYTES - GCM_TAG_LEN];
        let env = encrypt_vault(&max_ok, &key, &salt, DEFAULT_PBKDF2_ITERS).unwrap();
        assert_eq!(decrypt_vault(&env, &key).unwrap().len(), max_ok.len());

        assert_eq!(derive_vault_key("pw", &salt, 10), Err(VaultError::InvalidIterations(10)));
        assert_eq!(derive_vault_key("   ", &salt, DEFAULT_PBKDF2_ITERS), Err(VaultError::EmptyPassphrase));
    }

    #[test]
    fn generates_six_word_pairing_key() {
        let k1 = generate_pairing_key().unwrap();
        let k2 = generate_pairing_key().unwrap();
        assert_eq!(k1.split('-').count(), 6);
        assert_ne!(k1, k2);
        let (env, _) = seal_vault_with_passphrase(b"data", &k1).unwrap();
        assert_eq!(open_vault_with_passphrase(&env, &k1).unwrap().0, b"data");
    }

    #[test]
    fn pairing_word_list_has_no_duplicates() {
        let set: std::collections::HashSet<&str> = PAIRING_WORDS.iter().copied().collect();
        assert_eq!(set.len(), 256);
    }
}
