//! `nimbus-sync/1`: what the sync client and server exchange, and the
//! conflict rules both sides apply.
//!
//! Every change is an operation stamped with the time it happened on the
//! device (`at`) and an idempotency key (`operationId`). The server merges
//! operations into per-record state with [`Stamp`] ordering, which is
//! last-writer-wins on *event time* (not arrival time), tie-broken by device
//! id. A delayed or replayed operation from earlier therefore loses to
//! anything newer, deletions are kept as tombstones so they can't be undone by
//! an old copy, and settings merge per field.

use chrono::{DateTime, Duration, Utc};
use nimbus_domain::{MediaId, MediaSummary, MediaType, PosterShape};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const PROTOCOL: &str = "nimbus-sync/1";

pub mod connect;
pub use connect::*;

/// Most operations accepted in one push.
pub const MAX_PUSH_OPS: usize = 500;
/// Most records returned by one changes page.
pub const MAX_PAGE: usize = 500;
/// Events stamped further in the future than this are clamped to the server
/// clock, so a device with a fast clock can't win every conflict.
pub const MAX_CLOCK_SKEW: Duration = Duration::minutes(5);

/// Header carrying the device id on every authenticated request.
pub const DEVICE_HEADER: &str = "x-nimbus-device";

/// The profile every install has; its data is what older apps and servers sync. Operations and records without a
/// profile belong to it.
pub const DEFAULT_PROFILE: &str = "default";
/// [`ClientConfig::features`] entry of a server that keeps every profile separately (operations may carry `profile`,
/// and `?profiles=1` on the changes endpoints returns extra profiles' records and the profile list).
pub const FEATURE_PROFILES: &str = "profiles";
/// [`ClientConfig::features`] entry of a server that accepts and serves [`Operation::ExtensionVault`].
pub const FEATURE_VAULT: &str = "vault";
/// [`ClientConfig::features`] entry of a server that accepts and serves collections, collection items, and ratings.
pub const FEATURE_COLLECTIONS: &str = "collections";
/// Most profiles one account can hold on the server (apps allow 8 per device; this leaves room for a few devices
/// that each created their own before syncing).
pub const MAX_ACCOUNT_PROFILES: i64 = 32;

/// Strict cap on encrypted extension vault ciphertext size (64 KB, including GCM tag).
pub const MAX_VAULT_CIPHERTEXT_BYTES: usize = 64 * 1024;
/// Base64 length upper bound for `MAX_VAULT_CIPHERTEXT_BYTES` (`ceil(65536 / 3) * 4`).
pub const MAX_VAULT_B64_LEN: usize = 87_384;
/// Minimum allowed PBKDF2-HMAC-SHA256 iterations for vault envelopes.
pub const MIN_VAULT_KDF_ITERS: u32 = 100_000;
/// Maximum allowed PBKDF2-HMAC-SHA256 iterations for vault envelopes.
pub const MAX_VAULT_KDF_ITERS: u32 = 1_000_000;
/// Expected AES-GCM nonce length (96 bits).
pub const VAULT_NONCE_BYTES: usize = 12;
/// Expected PBKDF2 salt length (128 bits).
pub const VAULT_SALT_BYTES: usize = 16;
/// Minimum AES-GCM ciphertext length (16-byte authentication tag).
pub const MIN_VAULT_CIPHERTEXT_BYTES: usize = 16;
/// Maximum collection name length in Unicode scalar values.
pub const MAX_COLLECTION_NAME: usize = 80;
/// Maximum collection id length in bytes.
pub const MAX_COLLECTION_ID: usize = 64;

/// A profile id: `default`, or the random lowercase hex ids the apps create (letters, digits, `-` and `_`).
pub fn valid_profile_id(id: &str) -> bool {
    (1..=64).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// A collection id: 1..=64 ASCII alphanumeric characters, `-` or `_`.
pub fn valid_collection_id(id: &str) -> bool {
    (1..=MAX_COLLECTION_ID).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Compute the decoded byte length of a strict standard-base64 string without allocating.
fn b64_decoded_len(raw: &str) -> Option<usize> {
    if raw.is_empty() || !raw.len().is_multiple_of(4) {
        return None;
    }
    let bytes = raw.as_bytes();
    let pad = if bytes.ends_with(b"==") {
        2
    } else if bytes.ends_with(b"=") {
        1
    } else {
        0
    };
    let data = &bytes[..bytes.len() - pad];
    if !data.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'+' || *b == b'/') {
        return None;
    }
    Some((bytes.len() / 4) * 3 - pad)
}

// ───────────────────────────── media ─────────────────────────────

/// The few fields another device needs to show a synced title before it has
/// fetched anything from an add-on. No provider ids, descriptions or URLs
/// beyond a poster that passed [`SyncMedia::from_summary`]'s caller's check.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMedia {
    pub id: MediaId,
    pub media_type: MediaType,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default)]
    pub poster_shape: PosterShape,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub release_info: Option<String>,
}

impl SyncMedia {
    /// `poster_ok` decides whether the poster URL may leave the device
    /// (see `nimbus_security::is_shareable_url`).
    pub fn from_summary(s: &MediaSummary, poster_ok: impl Fn(&str) -> bool) -> Self {
        Self {
            id: s.id.clone(),
            media_type: s.media_type,
            name: truncate(s.name.trim(), MAX_NAME),
            poster: s.poster.as_deref().map(str::trim).filter(|p| p.len() <= MAX_URL && poster_ok(p)).map(str::to_owned),
            poster_shape: s.poster_shape,
            release_info: s.release_info.as_deref().map(str::trim).filter(|r| !r.is_empty()).map(|r| truncate(r, 40)),
        }
    }

    pub fn to_summary(&self) -> MediaSummary {
        MediaSummary {
            id: self.id.clone(),
            media_type: self.media_type,
            name: self.name.clone(),
            poster: self.poster.clone(),
            poster_shape: self.poster_shape,
            release_info: self.release_info.clone(),
            rating: None,
            genres: vec![],
            description: None,
            provider_id: String::new(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        }
    }
}

const MAX_NAME: usize = 300;
const MAX_URL: usize = 2048;
const MAX_VIDEO_ID: usize = 256;
const MAX_PREF_BYTES: usize = 4096;
/// 30 days; anything longer is not a real position.
const MAX_MS: i64 = 30 * 24 * 3600 * 1000;

/// An http(s) poster address that is safe to store and hand to other devices: the scheme in any letter case, a host,
/// no credentials, and no whitespace or control characters anywhere.
fn is_valid_poster_url(raw: &str) -> bool {
    let b = raw.as_bytes();
    let rest = if b.get(..8).is_some_and(|p| p.eq_ignore_ascii_case(b"https://")) {
        &raw[8..]
    } else if b.get(..7).is_some_and(|p| p.eq_ignore_ascii_case(b"http://")) {
        &raw[7..]
    } else {
        return false;
    };
    if b.iter().any(|c| c.is_ascii_control() || c.is_ascii_whitespace()) {
        return false;
    }
    let authority = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    !authority.is_empty() && !authority.contains('@')
}

fn truncate(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

/// An episode title as it may be sent: on one line and not too long. `None` if nothing is left.
pub fn clean_title(title: &str) -> Option<String> {
    let one_line: String = title.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let short = truncate(one_line.trim(), MAX_NAME);
    (!short.is_empty()).then(|| short.trim_end().to_owned())
}

// ───────────────────────────── operations ─────────────────────────────

/// One change made on a device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Operation {
    #[serde(rename_all = "camelCase")]
    Favorite { media: SyncMedia, favorite: bool, at: DateTime<Utc> },
    #[serde(rename_all = "camelCase")]
    Progress {
        media: SyncMedia,
        /// `""` for movies, the episode id for series.
        video_id: String,
        #[serde(default)]
        video_title: Option<String>,
        position_ms: i64,
        duration_ms: i64,
        completed: bool,
        at: DateTime<Utc>,
    },
    /// Remove a title from Continue Watching on every device. Progress
    /// recorded after `at` brings it back, as it does locally.
    #[serde(rename_all = "camelCase")]
    HideProgress { media_id: MediaId, at: DateTime<Utc> },
    /// One settings field, e.g. `settings.theme`.
    #[serde(rename_all = "camelCase")]
    Preference { key: String, value: serde_json::Value, at: DateTime<Utc> },
    /// A profile's name and color, or its removal (`deleted`), which also removes everything stored for it. PINs are
    /// never synced: a short numeric PIN's hash is easy to brute-force, so each device keeps its own.
    /// Only sent to servers that list [`FEATURE_PROFILES`].
    #[serde(rename_all = "camelCase")]
    Profile { profile_id: String, name: String, color: String, deleted: bool, at: DateTime<Utc> },
    /// Client-side AES-256-GCM encrypted extension vault envelope. The sync server only stores opaque ciphertext
    /// (strictly capped at 64 KB) and cannot read any extension URL or token. Account-wide (ignores `profile`).
    #[serde(rename_all = "camelCase")]
    ExtensionVault { ciphertext_b64: String, nonce_b64: String, salt_b64: String, kdf_iters: u32, at: DateTime<Utc> },
    /// A per-profile user collection (name or deletion tombstone).
    #[serde(rename_all = "camelCase")]
    Collection { collection_id: String, name: String, deleted: bool, at: DateTime<Utc> },
    /// Membership of one title in a per-profile collection (`removed = true` is a tombstone).
    #[serde(rename_all = "camelCase")]
    CollectionItem { collection_id: String, media: SyncMedia, removed: bool, at: DateTime<Utc> },
    /// A per-profile 1..=5 star rating, or `None` to clear (tombstone).
    #[serde(rename_all = "camelCase")]
    Rating { media: SyncMedia, stars: Option<u8>, at: DateTime<Utc> },
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidOperation {
    #[error("title name is empty")]
    EmptyName,
    #[error("{0} is out of range")]
    OutOfRange(&'static str),
    #[error("{0} is too long")]
    TooLong(&'static str),
    #[error("preference key {0:?} is not allowed")]
    BadKey(String),
    #[error("poster must be an http(s) URL")]
    BadPoster,
    #[error("profile id {0:?} is not valid")]
    BadProfile(String),
    #[error("collection id {0:?} is not valid")]
    BadCollection(String),
    #[error("vault envelope is invalid: {0}")]
    BadVault(&'static str),
}

impl Operation {
    pub fn at(&self) -> DateTime<Utc> {
        match self {
            Self::Favorite { at, .. }
            | Self::Progress { at, .. }
            | Self::HideProgress { at, .. }
            | Self::Preference { at, .. }
            | Self::Profile { at, .. }
            | Self::ExtensionVault { at, .. }
            | Self::Collection { at, .. }
            | Self::CollectionItem { at, .. }
            | Self::Rating { at, .. } => *at,
        }
    }

    pub fn at_mut(&mut self) -> &mut DateTime<Utc> {
        match self {
            Self::Favorite { at, .. }
            | Self::Progress { at, .. }
            | Self::HideProgress { at, .. }
            | Self::Preference { at, .. }
            | Self::Profile { at, .. }
            | Self::ExtensionVault { at, .. }
            | Self::Collection { at, .. }
            | Self::CollectionItem { at, .. }
            | Self::Rating { at, .. } => at,
        }
    }

    /// Mend what is only for show, so that it can't get a change refused in [`Self::validate`]: an episode's progress is
    /// worth more than its title.
    pub fn clean(&mut self) {
        if let Self::Progress { video_title, .. } = self {
            *video_title = video_title.as_deref().and_then(clean_title);
        }
    }

    /// Structural checks the server applies before merging. (Poster URL
    /// content is checked separately by the server's URL policy.)
    pub fn validate(&self) -> Result<(), InvalidOperation> {
        let media = |m: &SyncMedia| -> Result<(), InvalidOperation> {
            if m.name.trim().is_empty() {
                return Err(InvalidOperation::EmptyName);
            }
            if m.name.len() > MAX_NAME {
                return Err(InvalidOperation::TooLong("name"));
            }
            if m.release_info.as_ref().is_some_and(|r| r.len() > 40) {
                return Err(InvalidOperation::TooLong("releaseInfo"));
            }
            if let Some(p) = &m.poster {
                if p.len() > MAX_URL {
                    return Err(InvalidOperation::TooLong("poster"));
                }
                if !is_valid_poster_url(p) {
                    return Err(InvalidOperation::BadPoster);
                }
            }
            Ok(())
        };
        match self {
            Self::Favorite { media: m, .. } => media(m),
            Self::Progress { media: m, video_id, video_title, position_ms, duration_ms, .. } => {
                media(m)?;
                if video_id.len() > MAX_VIDEO_ID {
                    return Err(InvalidOperation::TooLong("videoId"));
                }
                if video_id.chars().any(char::is_control) {
                    return Err(InvalidOperation::OutOfRange("videoId"));
                }
                if let Some(t) = video_title {
                    if t.len() > MAX_NAME {
                        return Err(InvalidOperation::TooLong("videoTitle"));
                    }
                    if t.chars().any(char::is_control) {
                        return Err(InvalidOperation::OutOfRange("videoTitle"));
                    }
                }
                if !(0..=MAX_MS).contains(position_ms) {
                    return Err(InvalidOperation::OutOfRange("positionMs"));
                }
                if !(0..=MAX_MS).contains(duration_ms) {
                    return Err(InvalidOperation::OutOfRange("durationMs"));
                }
                Ok(())
            }
            Self::HideProgress { .. } => Ok(()),
            Self::Profile { profile_id, name, color, deleted, .. } => {
                // The default profile always exists and can't be renamed or removed through sync.
                if !valid_profile_id(profile_id) || profile_id == DEFAULT_PROFILE {
                    return Err(InvalidOperation::BadProfile(profile_id.clone()));
                }
                let n = name.trim();
                if n.chars().count() > 24 || n.chars().any(char::is_control) {
                    return Err(InvalidOperation::TooLong("name"));
                }
                // A removal only needs the id; its name and color may be blank.
                if !deleted && n.is_empty() {
                    return Err(InvalidOperation::EmptyName);
                }
                let valid_color = color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit());
                if !valid_color && !(*deleted && color.is_empty()) {
                    return Err(InvalidOperation::OutOfRange("color"));
                }
                Ok(())
            }
            Self::Preference { key, value, .. } => {
                if !valid_pref_key(key) {
                    return Err(InvalidOperation::BadKey(key.clone()));
                }
                if value.to_string().len() > MAX_PREF_BYTES {
                    return Err(InvalidOperation::TooLong("value"));
                }
                Ok(())
            }
            Self::ExtensionVault { ciphertext_b64, nonce_b64, salt_b64, kdf_iters, .. } => {
                if !(MIN_VAULT_KDF_ITERS..=MAX_VAULT_KDF_ITERS).contains(kdf_iters) {
                    return Err(InvalidOperation::BadVault("kdfIters out of range"));
                }
                if ciphertext_b64.len() > MAX_VAULT_B64_LEN {
                    return Err(InvalidOperation::BadVault("ciphertext exceeds 64 KB limit"));
                }
                let Some(ct_len) = b64_decoded_len(ciphertext_b64) else {
                    return Err(InvalidOperation::BadVault("invalid ciphertext base64"));
                };
                if !(MIN_VAULT_CIPHERTEXT_BYTES..=MAX_VAULT_CIPHERTEXT_BYTES).contains(&ct_len) {
                    return Err(InvalidOperation::BadVault("ciphertext decoded length out of range"));
                }
                if b64_decoded_len(nonce_b64) != Some(VAULT_NONCE_BYTES) {
                    return Err(InvalidOperation::BadVault("nonce must be 12 bytes"));
                }
                if b64_decoded_len(salt_b64) != Some(VAULT_SALT_BYTES) {
                    return Err(InvalidOperation::BadVault("salt must be 16 bytes"));
                }
                Ok(())
            }
            Self::Collection { collection_id, name, deleted, .. } => {
                if !valid_collection_id(collection_id) {
                    return Err(InvalidOperation::BadCollection(collection_id.clone()));
                }
                let n = name.trim();
                if n.chars().count() > MAX_COLLECTION_NAME || n.chars().any(char::is_control) {
                    return Err(InvalidOperation::TooLong("name"));
                }
                if !deleted && n.is_empty() {
                    return Err(InvalidOperation::EmptyName);
                }
                Ok(())
            }
            Self::CollectionItem { collection_id, media: m, .. } => {
                if !valid_collection_id(collection_id) {
                    return Err(InvalidOperation::BadCollection(collection_id.clone()));
                }
                media(m)
            }
            Self::Rating { media: m, stars, .. } => {
                if let Some(s) = stars
                    && !(1..=5).contains(s)
                {
                    return Err(InvalidOperation::OutOfRange("stars"));
                }
                media(m)
            }
        }
    }
}

/// `settings.<field>`: one or more `.`-separated segments, each starting with a lowercase letter and holding letters,
/// digits and `_`; ≤ 64 bytes in all.
pub fn valid_pref_key(key: &str) -> bool {
    let Some(rest) = key.strip_prefix("settings.") else { return false };
    key.len() <= 64
        && rest.split('.').all(|seg| {
            seg.as_bytes().first().is_some_and(u8::is_ascii_lowercase) && seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

/// Clamp an event time to at most [`MAX_CLOCK_SKEW`] ahead of `now`.
pub fn clamp_at(at: DateTime<Utc>, now: DateTime<Utc>) -> DateTime<Utc> {
    at.min(now + MAX_CLOCK_SKEW)
}

/// Total order for conflict resolution: event time, then device id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Stamp {
    pub at: DateTime<Utc>,
    pub device: Uuid,
}

impl Stamp {
    pub fn new(at: DateTime<Utc>, device: Uuid) -> Self {
        Self { at, device }
    }
    /// Whether an incoming change should replace the stored one.
    pub fn beats(&self, stored: &Stamp) -> bool {
        self > stored
    }
}

/// Whether progress hidden at `hidden_at` is still hidden after progress
/// stamped `at`: hiding only covers what was watched before it.
pub fn still_hidden(hidden_at: Option<DateTime<Utc>>, at: DateTime<Utc>) -> bool {
    hidden_at.is_some_and(|h| h >= at)
}

// ───────────────────────────── requests ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushOp {
    /// Idempotency key: sending the same operation twice applies it once.
    pub operation_id: Uuid,
    pub op: Operation,
    /// Which profile the change belongs to; absent means [`DEFAULT_PROFILE`] (all an older app ever sends).
    /// Ignored for [`Operation::Profile`], which names its profile itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<String>,
}

impl PushOp {
    /// The profile this operation's data belongs to.
    pub fn profile_id(&self) -> &str {
        self.profile.as_deref().unwrap_or(DEFAULT_PROFILE)
    }

    /// Everything the server checks before merging: the profile this operation belongs to, then the operation itself.
    pub fn validate(&self) -> Result<(), InvalidOperation> {
        let pid = self.profile_id();
        if !valid_profile_id(pid) {
            return Err(InvalidOperation::BadProfile(pid.to_owned()));
        }
        self.op.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushRequest {
    pub operations: Vec<PushOp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OpStatus {
    /// Merged; it's now the current state.
    Applied,
    /// Valid but older than what the server has; nothing changed.
    Superseded,
    /// Seen before (same operation id); the original result is returned.
    Duplicate,
    /// Invalid; the client should drop it.
    Rejected,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpResult {
    pub operation_id: Uuid,
    pub status: OpStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushResponse {
    pub results: Vec<OpResult>,
    /// The user's latest change cursor after this push.
    pub cursor: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RegisterDevice {
    pub device_id: Uuid,
    pub name: String,
    pub platform: String,
    /// The ID token from the same sign-in, when the provider issued one. Only needed to register again under an
    /// identity-provider session that was signed out from another device: it shows when the person last entered
    /// their password (`auth_time`), which a copied refresh token can't fake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInfo {
    pub id: Uuid,
    pub name: String,
    pub platform: String,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    #[serde(default)]
    pub revoked_at: Option<DateTime<Utc>>,
    /// The device making the request.
    #[serde(default)]
    pub current: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    /// Display name from the identity provider (`name`, `preferred_username` or `email`).
    pub display_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub devices: usize,
    pub favorites: i64,
    pub progress: i64,
}

/// What a client needs to sign in to this server (`GET /v1/client-config`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientConfig {
    pub protocol: String,
    pub issuer: String,
    pub client_id: String,
    pub scopes: Vec<String>,
    /// Sent as `audience` on token requests for providers that need it.
    #[serde(default)]
    pub audience: Option<String>,
    /// Optional capabilities this server has, such as [`FEATURE_PROFILES`]. Older servers send none.
    #[serde(default)]
    pub features: Vec<String>,
}

impl ClientConfig {
    pub fn supports(&self, feature: &str) -> bool {
        self.features.iter().any(|f| f == feature)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub error: ErrorCode,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCode {
    Unauthorized,
    DeviceNotRegistered,
    DeviceRevoked,
    /// The identity-provider session behind this token was signed out from another device. Registering a device
    /// with it needs a fresh sign-in (the password entered again).
    SessionRevoked,
    BadRequest,
    NotFound,
    Internal,
}

// ───────────────────────────── changes ─────────────────────────────

/// Current server state of one record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Record {
    #[serde(rename_all = "camelCase")]
    Favorite {
        media: SyncMedia,
        favorite: bool,
        at: DateTime<Utc>,
        revision: i64,
        /// Set only for extra profiles, and only to apps that asked for them (`?profiles=1`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Progress {
        media: SyncMedia,
        video_id: String,
        #[serde(default)]
        video_title: Option<String>,
        position_ms: i64,
        duration_ms: i64,
        completed: bool,
        at: DateTime<Utc>,
        #[serde(default)]
        hidden_at: Option<DateTime<Utc>>,
        revision: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Preference {
        key: String,
        value: serde_json::Value,
        at: DateTime<Utc>,
        revision: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    /// A profile in the account's list (only to apps that asked for profiles).
    #[serde(rename_all = "camelCase")]
    Profile { profile_id: String, name: String, color: String, deleted: bool, at: DateTime<Utc>, revision: i64 },
    /// The account's opaque client-encrypted extension vault (only to apps that asked for vault).
    #[serde(rename_all = "camelCase")]
    ExtensionVault { ciphertext_b64: String, nonce_b64: String, salt_b64: String, kdf_iters: u32, at: DateTime<Utc>, revision: i64 },
    /// A per-profile collection (only to apps that asked for collections).
    #[serde(rename_all = "camelCase")]
    Collection {
        collection_id: String,
        name: String,
        deleted: bool,
        at: DateTime<Utc>,
        revision: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    /// A title inside a per-profile collection (only to apps that asked for collections).
    #[serde(rename_all = "camelCase")]
    CollectionItem {
        collection_id: String,
        media: SyncMedia,
        removed: bool,
        at: DateTime<Utc>,
        revision: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
    /// A per-profile 1..=5 star rating or cleared tombstone (only to apps that asked for collections).
    #[serde(rename_all = "camelCase")]
    Rating {
        media: SyncMedia,
        stars: Option<u8>,
        at: DateTime<Utc>,
        revision: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        profile: Option<String>,
    },
}

impl Record {
    /// Which profile a data record belongs to ([`DEFAULT_PROFILE`] when unset); `None` for account-wide records.
    pub fn profile_id(&self) -> Option<&str> {
        match self {
            Self::Favorite { profile, .. }
            | Self::Progress { profile, .. }
            | Self::Preference { profile, .. }
            | Self::Collection { profile, .. }
            | Self::CollectionItem { profile, .. }
            | Self::Rating { profile, .. } => Some(profile.as_deref().unwrap_or(DEFAULT_PROFILE)),
            Self::Profile { .. } | Self::ExtensionVault { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangesPage {
    pub records: Vec<Record>,
    /// Pass back as `?cursor=` to continue.
    pub cursor: String,
    pub has_more: bool,
}

/// Cursors are opaque to clients; this one is the user's change sequence.
pub fn encode_cursor(seq: i64) -> String {
    format!("c{seq}")
}

pub fn decode_cursor(s: &str) -> Option<i64> {
    if s.is_empty() || s == "0" {
        return Some(0);
    }
    // Digits only: `parse` would also take `+42` (and `-0`), which `encode_cursor` never writes.
    let digits = s.strip_prefix('c')?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t(s: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000 + s, 0).unwrap()
    }
    fn media() -> SyncMedia {
        SyncMedia {
            id: "imdb:tt0111161".parse().unwrap(),
            media_type: MediaType::Movie,
            name: "A Film".into(),
            poster: Some("https://img.example/p.jpg".into()),
            poster_shape: PosterShape::Poster,
            release_info: Some("1994".into()),
        }
    }

    #[test]
    fn titles_are_mended_rather_than_refused() {
        assert_eq!(clean_title(" Part 1:\r\nThe\tEnd \n").as_deref(), Some("Part 1:  The End"));
        assert_eq!(clean_title("\n\u{0}"), None);
        let long = clean_title(&"é".repeat(400)).unwrap();
        assert!(long.len() <= MAX_NAME && long.chars().all(|c| c == 'é'), "cut between letters");
    }

    #[test]
    fn stamps_order_by_event_time_then_device() {
        let a = Uuid::from_u128(1);
        let b = Uuid::from_u128(2);
        assert!(Stamp::new(t(10), a).beats(&Stamp::new(t(5), b)));
        assert!(!Stamp::new(t(5), b).beats(&Stamp::new(t(10), a)), "a delayed older event never wins");
        assert!(Stamp::new(t(5), b).beats(&Stamp::new(t(5), a)), "same instant: higher device id wins, on every server");
        assert!(!Stamp::new(t(5), a).beats(&Stamp::new(t(5), a)), "a replay of the same change is not newer");
    }

    #[test]
    fn future_events_are_clamped() {
        assert_eq!(clamp_at(t(10_000), t(0)), t(0) + MAX_CLOCK_SKEW);
        assert_eq!(clamp_at(t(10), t(0)), t(10));
    }

    #[test]
    fn hiding_covers_only_earlier_progress() {
        assert!(still_hidden(Some(t(10)), t(5)));
        assert!(still_hidden(Some(t(10)), t(10)));
        assert!(!still_hidden(Some(t(10)), t(11)), "watching again brings it back");
        assert!(!still_hidden(None, t(1)));
    }

    #[test]
    fn validation() {
        let ok = Operation::Progress {
            media: media(),
            video_id: String::new(),
            video_title: None,
            position_ms: 1000,
            duration_ms: 2000,
            completed: false,
            at: t(0),
        };
        assert_eq!(ok.validate(), Ok(()));
        let mut bad = ok.clone();
        if let Operation::Progress { position_ms, .. } = &mut bad {
            *position_ms = -1;
        }
        assert_eq!(bad.validate(), Err(InvalidOperation::OutOfRange("positionMs")));
        let mut m = media();
        m.poster = Some("javascript:alert(1)".into());
        assert_eq!(Operation::Favorite { media: m, favorite: true, at: t(0) }.validate(), Err(InvalidOperation::BadPoster));
        let pref = |k: &str| Operation::Preference { key: k.into(), value: serde_json::json!(1), at: t(0) }.validate();
        assert!(pref("settings.theme").is_ok());
        assert!(pref("network.approvedHosts").is_err(), "local-only keys never sync");
        assert!(pref("settings.").is_err());
        assert!(pref("settings.a b").is_err());
    }

    #[test]
    fn wire_format_is_stable() {
        let op = PushOp {
            operation_id: Uuid::from_u128(7),
            op: Operation::HideProgress { media_id: "nmock:1".parse().unwrap(), at: t(0) },
            profile: None,
        };
        let v = serde_json::to_value(&op).unwrap();
        assert_eq!(v["op"]["kind"], "hideProgress");
        assert_eq!(v["op"]["mediaId"], "nmock:1");
        assert_eq!(serde_json::from_value::<PushOp>(v).unwrap(), op);
        let r = Record::Favorite { media: media(), favorite: false, at: t(0), revision: 3, profile: None };
        let v = serde_json::to_value(&r).unwrap();
        assert_eq!(v["kind"], "favorite");
        assert_eq!(v["media"]["mediaType"], "movie");
    }

    #[test]
    fn cursors_round_trip_and_reject_garbage() {
        assert_eq!(decode_cursor(&encode_cursor(42)), Some(42));
        assert_eq!(decode_cursor(""), Some(0));
        assert_eq!(decode_cursor("c-1"), None);
        assert_eq!(decode_cursor("42; drop table"), None);
    }

    #[test]
    fn long_names_truncate_on_char_boundaries() {
        let mut s = MediaSummary {
            id: "nmock:1".parse().unwrap(),
            media_type: MediaType::Movie,
            name: "é".repeat(400),
            poster: Some("https://x/secret-token/p.jpg".into()),
            poster_shape: PosterShape::Poster,
            release_info: None,
            rating: None,
            genres: vec![],
            description: None,
            provider_id: "p".into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        };
        let m = SyncMedia::from_summary(&s, |u| !u.contains("token"));
        assert!(m.name.len() <= MAX_NAME);
        assert_eq!(m.poster, None, "a poster the policy rejects stays on the device");
        s.poster = Some("https://img/p.jpg".into());
        assert_eq!(SyncMedia::from_summary(&s, |_| true).poster.as_deref(), Some("https://img/p.jpg"));
    }

    #[test]
    fn profiles_are_optional_on_the_wire() {
        // An older app's operation (no profile) still parses and means the main profile.
        let old = r#"{"operationId":"00000000-0000-0000-0000-000000000007","op":{"kind":"hideProgress","mediaId":"nmock:1","at":"2026-01-01T00:00:00Z"}}"#;
        let op: PushOp = serde_json::from_str(old).unwrap();
        assert_eq!(op.profile_id(), DEFAULT_PROFILE);
        // Main-profile data looks exactly as before, so older apps and servers see nothing new.
        let r = Record::Favorite { media: media(), favorite: true, at: t(0), revision: 1, profile: None };
        assert!(!serde_json::to_string(&r).unwrap().contains("profile"));
        assert_eq!(r.profile_id(), Some(DEFAULT_PROFILE));
        let r = Record::Preference {
            key: "settings.theme".into(),
            value: serde_json::json!("dark"),
            at: t(0),
            revision: 1,
            profile: Some("ab12".into()),
        };
        let back: Record = serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert_eq!(back.profile_id(), Some("ab12"));
        // A config without features (an older server) supports none.
        let cfg: ClientConfig = serde_json::from_str(r#"{"protocol":"nimbus-sync/1","issuer":"i","clientId":"c","scopes":[]}"#).unwrap();
        assert!(!cfg.supports(FEATURE_PROFILES));
    }

    #[test]
    fn profile_operations_are_checked() {
        let p = |id: &str, name: &str, color: &str| Operation::Profile {
            profile_id: id.into(),
            name: name.into(),
            color: color.into(),
            deleted: false,
            at: t(0),
        };
        assert!(p("3f9a0c", "Kids", "#F59E0B").validate().is_ok());
        assert!(p("default", "Main", "#F59E0B").validate().is_err(), "the main profile can't be renamed or removed by sync");
        assert!(p("../x", "Kids", "#F59E0B").validate().is_err());
        assert!(p("3f9a0c", "  ", "#F59E0B").validate().is_err());
        assert!(p("3f9a0c", "A name that is far too long", "#F59E0B").validate().is_err());
        assert!(p("3f9a0c", "Kids", "red").validate().is_err());
        assert!(valid_profile_id("default") && valid_profile_id("a1b2c3") && !valid_profile_id("") && !valid_profile_id("UPPER"));
        assert!(!valid_profile_id(&"a".repeat(65)));
    }

    #[test]
    fn push_op_and_cursor_strict_validation() {
        let push = |profile: Option<&str>| PushOp {
            operation_id: Uuid::from_u128(9),
            op: Operation::HideProgress { media_id: "nmock:1".parse().unwrap(), at: t(0) },
            profile: profile.map(Into::into),
        };
        assert_eq!(push(Some("../admin")).validate(), Err(InvalidOperation::BadProfile("../admin".into())));
        assert_eq!(push(Some("UPPER")).validate(), Err(InvalidOperation::BadProfile("UPPER".into())));
        assert!(push(None).validate().is_ok());
        assert!(push(Some("kid1")).validate().is_ok());
        for bad in ["c+42", "c", "c-1", "c4 2", "cx", "+42", "c99999999999999999999"] {
            assert_eq!(decode_cursor(bad), None, "{bad:?}");
        }
        assert_eq!(decode_cursor("c0"), Some(0));
        assert!(!valid_pref_key("settings..theme"));
        assert!(!valid_pref_key("settings.theme."));
        assert!(!valid_pref_key("settings.Theme"));
        assert!(!valid_pref_key("settings.a.9b"));
        assert!(valid_pref_key("settings.audioLanguages"));
        assert!(valid_pref_key("settings.player.volume_2"));
    }

    #[test]
    fn posters_and_video_fields_are_checked_strictly() {
        let fav = |poster: &str| {
            let mut m = media();
            m.poster = Some(poster.into());
            Operation::Favorite { media: m, favorite: true, at: t(0) }.validate()
        };
        assert!(fav("https://img.example/p.jpg").is_ok());
        assert!(fav("HTTPS://img.example/p.jpg").is_ok());
        for bad in [
            "https://",
            "https:///p.jpg",
            "https://user:pw@img.example/p.jpg",
            "https://img.example/a b.jpg",
            "https://img.example/a\r\nb",
            "https://\u{7f}",
            "ftp://x/p",
        ] {
            assert_eq!(fav(bad), Err(InvalidOperation::BadPoster), "{bad:?}");
        }
        let progress = |id: &str, title: Option<&str>| {
            Operation::Progress {
                media: media(),
                video_id: id.into(),
                video_title: title.map(Into::into),
                position_ms: 1,
                duration_ms: 2,
                completed: false,
                at: t(0),
            }
            .validate()
        };
        assert!(progress("tt1:1:2", Some("Pilot")).is_ok());
        assert_eq!(progress("tt1\n", None), Err(InvalidOperation::OutOfRange("videoId")));
        assert_eq!(progress("", Some("a\u{0}b")), Err(InvalidOperation::OutOfRange("videoTitle")));
    }

    #[test]
    fn profile_tombstones_may_be_blank_but_live_profiles_may_not() {
        let p = |name: &str, color: &str, deleted: bool| Operation::Profile {
            profile_id: "3f9a0c".into(),
            name: name.into(),
            color: color.into(),
            deleted,
            at: t(0),
        };
        assert_eq!(p("  ", "#F59E0B", false).validate(), Err(InvalidOperation::EmptyName));
        assert!(p("", "", true).validate().is_ok());
        assert!(p("Kids", "", true).validate().is_ok());
        assert_eq!(p("Kids", "", false).validate(), Err(InvalidOperation::OutOfRange("color")));
        assert_eq!(p("Kids", "red", true).validate(), Err(InvalidOperation::OutOfRange("color")));
        assert_eq!(p(&"x".repeat(30), "#F59E0B", true).validate(), Err(InvalidOperation::TooLong("name")));
    }

    #[test]
    fn summaries_are_trimmed_before_syncing() {
        let mut s = MediaSummary {
            id: "nmock:1".parse().unwrap(),
            media_type: MediaType::Movie,
            name: "  A Film ".into(),
            poster: Some("  https://img/p.jpg \n".into()),
            poster_shape: PosterShape::Poster,
            release_info: Some("   ".into()),
            rating: None,
            genres: vec![],
            description: None,
            provider_id: "p".into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        };
        let m = SyncMedia::from_summary(&s, |u| u == "https://img/p.jpg");
        assert_eq!(m.name, "A Film");
        assert_eq!(m.poster.as_deref(), Some("https://img/p.jpg"));
        assert_eq!(m.release_info, None, "a blank release info is no release info");
        s.release_info = Some(" 1994 ".into());
        assert_eq!(SyncMedia::from_summary(&s, |_| false).release_info.as_deref(), Some("1994"));
    }

    #[test]
    fn vault_and_collection_operations_validate_strictly() {
        // 16 bytes -> 24 base64 chars; 12 bytes -> 16 base64 chars.
        let b64_16 = "AAAAAAAAAAAAAAAAAAAAAA==".to_owned();
        let b64_12 = "AAAAAAAAAAAAAAAA".to_owned();
        let ok_vault = Operation::ExtensionVault {
            ciphertext_b64: b64_16.clone(),
            nonce_b64: b64_12.clone(),
            salt_b64: b64_16.clone(),
            kdf_iters: 210_000,
            at: t(0),
        };
        assert_eq!(ok_vault.validate(), Ok(()));
        let bad_iters = Operation::ExtensionVault {
            ciphertext_b64: b64_16.clone(),
            nonce_b64: b64_12.clone(),
            salt_b64: b64_16.clone(),
            kdf_iters: 1_000,
            at: t(0),
        };
        assert!(matches!(bad_iters.validate(), Err(InvalidOperation::BadVault(_))));
        let too_big = Operation::ExtensionVault {
            ciphertext_b64: "A".repeat(MAX_VAULT_B64_LEN + 4),
            nonce_b64: b64_12.clone(),
            salt_b64: b64_16,
            kdf_iters: 210_000,
            at: t(0),
        };
        assert!(matches!(too_big.validate(), Err(InvalidOperation::BadVault(_))));

        assert!(
            Operation::Collection { collection_id: "col_1".into(), name: "Sci-Fi".into(), deleted: false, at: t(0) }.validate().is_ok()
        );
        assert!(Operation::Collection { collection_id: "../bad".into(), name: "X".into(), deleted: false, at: t(0) }.validate().is_err());
        assert!(Operation::Collection { collection_id: "col_1".into(), name: "".into(), deleted: false, at: t(0) }.validate().is_err());
        assert!(Operation::Collection { collection_id: "col_1".into(), name: "".into(), deleted: true, at: t(0) }.validate().is_ok());

        assert!(Operation::CollectionItem { collection_id: "col_1".into(), media: media(), removed: false, at: t(0) }.validate().is_ok());
        assert!(Operation::Rating { media: media(), stars: Some(5), at: t(0) }.validate().is_ok());
        assert!(Operation::Rating { media: media(), stars: None, at: t(0) }.validate().is_ok());
        assert_eq!(Operation::Rating { media: media(), stars: Some(6), at: t(0) }.validate(), Err(InvalidOperation::OutOfRange("stars")));
        assert_eq!(Operation::Rating { media: media(), stars: Some(0), at: t(0) }.validate(), Err(InvalidOperation::OutOfRange("stars")));

        let vr = Record::ExtensionVault {
            ciphertext_b64: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
            nonce_b64: b64_12,
            salt_b64: "AAAAAAAAAAAAAAAAAAAAAA==".into(),
            kdf_iters: 210_000,
            at: t(0),
            revision: 1,
        };
        assert_eq!(vr.profile_id(), None, "vault is account-wide");
        let cr =
            Record::Collection { collection_id: "c1".into(), name: "Favs".into(), deleted: false, at: t(0), revision: 1, profile: None };
        assert_eq!(cr.profile_id(), Some(DEFAULT_PROFILE));
    }
}
