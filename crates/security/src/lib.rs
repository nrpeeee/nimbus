//! The security boundary between Nimbus and everything on the network.
//!
//! * [`NetworkPolicy`] decides which destinations may be contacted. Private,
//!   loopback, link-local and metadata addresses are refused unless the user
//!   approved that host (a local media server, a self-hosted add-on).
//! * [`SafeHttpClient`] enforces the policy three times: on the URL as written,
//!   on every address DNS returns (so a rebinding name can't sneak a private
//!   address past the URL check), and on every redirect hop.
//! * Responses are size-capped while streaming, not after.
//! * [`SafeHttpClient::allowed_trackers`] applies the same policy to torrent
//!   trackers, which the torrent engine contacts on its own.
//! * What it can't reach (the player's own requests, peers) is listed in
//!   `docs/SECURITY.md` under "What the policy can't see".
//! * [`redact_url`] strips query strings and credentials before anything is logged.

mod client;
mod headers;
mod ip;
mod policy;
pub mod proxy;
pub mod vault;

pub use client::{FetchedBytes, ResolvedPlayback, SafeHttpClient};
pub use headers::{ALLOWED_PLAYBACK_HEADERS, validate_header};
pub use ip::{IpClass, classify_ip};
pub use policy::{NetworkPolicy, SharedPolicy, is_never_allowed_url, is_shareable_url, redact_url};
pub use proxy::{MAX_HLS_PLAYLIST_BYTES, ProxySession, StreamProxy};
pub use vault::{
    DEFAULT_PBKDF2_ITERS, MAX_PBKDF2_ITERS, MAX_VAULT_CIPHERTEXT_BYTES, MIN_PBKDF2_ITERS, VAULT_KEY_LEN, VAULT_NONCE_LEN, VAULT_SALT_LEN,
    VaultEnvelope, VaultError, decode_key_b64, decrypt_vault, derive_vault_key, encode_key_b64, encrypt_vault, generate_pairing_key,
    open_vault_with_passphrase, seal_vault_with_passphrase,
};

#[derive(Debug, thiserror::Error)]
pub enum SecurityError {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("URL scheme '{0}' is not allowed")]
    SchemeNotAllowed(String),
    #[error("URLs with embedded credentials are not allowed")]
    CredentialsInUrl,
    #[error("destination {host} is {class} and not approved; add it under Settings → Network to allow it")]
    DestinationBlocked { host: String, class: IpClass },
    #[error("host '{0}' is not allowed")]
    HostBlocked(String),
    #[error("too many redirects")]
    TooManyRedirects,
    #[error("response exceeded the {limit}-byte limit")]
    ResponseTooLarge { limit: usize },
    #[error("HTTP {status} from {url}")]
    HttpStatus { status: u16, url: String },
    #[error("request to {url} timed out")]
    Timeout { url: String },
    #[error("network error for {url}: {message}")]
    Network { url: String, message: String },
    #[error("invalid header: {0}")]
    InvalidHeader(String),
    #[error("could not decode response: {0}")]
    Decode(String),
    #[error("could not generate cryptographic randomness: {0}")]
    Random(String),
}
