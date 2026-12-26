//! Domain types shared by every Nimbus client and the sync service.
//!
//! Everything a provider sends us is converted into these types at the adapter
//! boundary, after validation. Nothing here knows about HTTP, SQL or a UI.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub mod limits;
pub mod progress;

pub use progress::{DEFAULT_WATCHED_PERCENT, PlaybackProgress, ProgressKey, is_completed, is_completed_at};

// ───────────────────────────── errors ─────────────────────────────

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DomainError {
    #[error("invalid media id: {0}")]
    InvalidMediaId(String),
    #[error("unsupported media type: {0}")]
    UnsupportedMediaType(String),
    #[error("value too long: {field} exceeds {max} bytes")]
    TooLong { field: &'static str, max: usize },
}

// ───────────────────────────── media type ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum MediaType {
    Movie,
    Series,
    Episode,
    Channel,
    /// Stremio's `tv` type (live TV). Kept distinct from `channel` because
    /// add-ons route requests by the exact type string.
    Tv,
}

impl MediaType {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaType::Movie => "movie",
            MediaType::Series => "series",
            MediaType::Episode => "episode",
            MediaType::Channel => "channel",
            MediaType::Tv => "tv",
        }
    }
}

impl fmt::Display for MediaType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for MediaType {
    type Err = DomainError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        // Compared without allocating a lowercase copy.
        let is = |name: &str| s.eq_ignore_ascii_case(name);
        if is("movie") {
            Ok(MediaType::Movie)
        } else if is("series") {
            Ok(MediaType::Series)
        } else if is("episode") {
            Ok(MediaType::Episode)
        } else if is("channel") {
            Ok(MediaType::Channel)
        } else if is("tv") {
            Ok(MediaType::Tv)
        } else {
            Err(DomainError::UnsupportedMediaType(limits::clip(&s.to_ascii_lowercase(), 32)))
        }
    }
}

// ───────────────────────────── media id ─────────────────────────────

/// A namespaced identifier. `imdb:tt0111161`, `tmdb:278`, `kitsu:1`, or an
/// opaque provider-scoped id. Ids from different namespaces are never assumed
/// to be interchangeable.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct MediaId {
    namespace: String,
    value: String,
}

/// Namespace used for ids we can't classify. They're only meaningful to the
/// provider that issued them.
pub const OPAQUE_NAMESPACE: &str = "opaque";

impl MediaId {
    pub fn new(namespace: &str, value: &str) -> Result<Self, DomainError> {
        let ns_ok = !namespace.is_empty()
            && namespace.len() <= limits::MAX_NAMESPACE_LEN
            && namespace.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.'));
        if !ns_ok {
            return Err(DomainError::InvalidMediaId(limits::clip(namespace, 40)));
        }
        if value.trim().is_empty() || value.len() > limits::MAX_ID_LEN || value.chars().any(|c| c.is_control()) {
            return Err(DomainError::InvalidMediaId(limits::clip(value, 40)));
        }
        Ok(Self { namespace: namespace.to_owned(), value: value.to_owned() })
    }

    pub fn imdb(tt: &str) -> Result<Self, DomainError> {
        if is_imdb(tt) { Self::new("imdb", tt) } else { Err(DomainError::InvalidMediaId(limits::clip(tt, 40))) }
    }

    /// Classify a raw Stremio-style id (`tt0111161`, `tmdb:278`, `kitsu:1`, anything else).
    pub fn from_stremio(raw: &str) -> Result<Self, DomainError> {
        if is_imdb(raw) {
            return Self::new("imdb", raw);
        }
        if let Some((prefix, rest)) = raw.split_once(':') {
            // `opaque:x` is not the opaque namespace's `x`: `to_stremio` drops that prefix, so it would not come back.
            let known =
                prefix != OPAQUE_NAMESPACE && prefix.len() <= 16 && !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_lowercase());
            if known && !rest.is_empty() && !rest.contains(':') {
                return Self::new(prefix, rest);
            }
        }
        Self::new(OPAQUE_NAMESPACE, raw)
    }

    /// The inverse of [`MediaId::from_stremio`].
    pub fn to_stremio(&self) -> String {
        match self.namespace.as_str() {
            "imdb" | OPAQUE_NAMESPACE => self.value.clone(),
            ns => format!("{ns}:{}", self.value),
        }
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }
    pub fn value(&self) -> &str {
        &self.value
    }
}

fn is_imdb(s: &str) -> bool {
    s.len() > 2 && s.len() <= 12 && s.starts_with("tt") && s[2..].bytes().all(|b| b.is_ascii_digit())
}

impl fmt::Display for MediaId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.value)
    }
}

impl FromStr for MediaId {
    type Err = DomainError;
    /// Parses the canonical `namespace:value` form produced by `Display`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (ns, v) = s.split_once(':').ok_or_else(|| DomainError::InvalidMediaId(limits::clip(s, 40)))?;
        Self::new(ns, v)
    }
}

impl Serialize for MediaId {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for MediaId {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

// ───────────────────────────── catalog models ─────────────────────────────

/// Artwork aspect: 2:3 posters, 16:9 stills (live TV, channels), or square logos.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PosterShape {
    #[default]
    Poster,
    Landscape,
    Square,
}

impl PosterShape {
    /// Stremio's `posterShape` (`poster`, `landscape`, `square`; legacy `regular`).
    pub fn parse(s: &str) -> Option<Self> {
        match s.to_ascii_lowercase().as_str() {
            "poster" | "regular" => Some(Self::Poster),
            "landscape" => Some(Self::Landscape),
            "square" => Some(Self::Square),
            _ => None,
        }
    }
}

/// Optional current or upcoming Live TV program slot supplied by a provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProgramSlot {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_utc: Option<String>,
}

/// What a catalog row or search result shows.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSummary {
    pub id: MediaId,
    pub media_type: MediaType,
    pub name: String,
    pub poster: Option<String>,
    /// Older stored summaries lack this field, hence the default.
    #[serde(default)]
    pub poster_shape: PosterShape,
    pub release_info: Option<String>,
    pub rating: Option<f32>,
    pub genres: Vec<String>,
    pub description: Option<String>,
    /// The provider this summary came from.
    pub provider_id: String,
    /// Other identifiers known to refer to the same title (e.g. an IMDb id alongside a TMDB id).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternate_ids: Vec<MediaId>,
    /// Optional currently airing Live TV program info.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epg_now: Option<ProgramSlot>,
    /// Optional next Live TV program info.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub epg_next: Option<ProgramSlot>,
}

/// Full details for a title.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaDetails {
    pub id: MediaId,
    pub media_type: MediaType,
    pub name: String,
    pub poster: Option<String>,
    #[serde(default)]
    pub poster_shape: PosterShape,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub description: Option<String>,
    pub release_info: Option<String>,
    pub runtime: Option<String>,
    pub rating: Option<f32>,
    pub genres: Vec<String>,
    pub cast: Vec<String>,
    pub directors: Vec<String>,
    /// Episodes for a series; empty for movies.
    pub videos: Vec<Video>,
    pub provider_id: String,
    /// Other identifiers known to refer to the same title (e.g. an IMDb id alongside a TMDB or Jellyfin id).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alternate_ids: Vec<MediaId>,
}

impl MediaDetails {
    pub fn summary(&self) -> MediaSummary {
        MediaSummary {
            id: self.id.clone(),
            media_type: self.media_type,
            name: self.name.clone(),
            poster: self.poster.clone(),
            poster_shape: self.poster_shape,
            release_info: self.release_info.clone(),
            rating: self.rating,
            genres: self.genres.clone(),
            // A summary's description is capped well below a full page's.
            description: self.description.as_deref().map(|d| limits::clip(d, 600)),
            provider_id: self.provider_id.clone(),
            alternate_ids: self.alternate_ids.clone(),
            epg_now: None,
            epg_next: None,
        }
    }
}

/// An episode (or other playable child) of a title.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Video {
    /// The id used to request streams for this video (Stremio: `tt123:1:2`).
    pub id: String,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub released: Option<String>,
    pub thumbnail: Option<String>,
    pub overview: Option<String>,
}

/// What to fetch streams for: a title, and optionally one of its videos.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayableRef {
    pub media_type: MediaType,
    pub id: MediaId,
    pub video_id: Option<String>,
}

// ───────────────────────────── streams ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum StreamSource {
    /// A direct HTTP(S) URL the player can open.
    Url { url: String },
    /// A BitTorrent info hash, played by the torrent engine when the build has one
    /// (otherwise listed but not playable).
    Torrent {
        #[serde(rename = "infoHash")]
        info_hash: String,
        #[serde(rename = "fileIdx")]
        file_idx: Option<u32>,
        /// Tracker announce URLs the add-on listed under `sources`.
        #[serde(default)]
        trackers: Vec<String>,
    },
    /// A YouTube video id.
    YouTube { id: String },
    /// A web page to open in the system browser.
    External { url: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HttpHeader {
    pub name: String,
    pub value: String,
}

/// A playable source exactly as a provider described it, after validation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamDescriptor {
    pub provider_id: String,
    pub provider_name: String,
    pub source: StreamSource,
    /// Short label (Stremio `name`), e.g. "Mock\n1080p".
    pub name: Option<String>,
    /// Longer description (Stremio `title`/`description`).
    pub description: Option<String>,
    pub filename: Option<String>,
    pub size_bytes: Option<u64>,
    pub binge_group: Option<String>,
    /// Headers the player must send. Already validated.
    pub headers: Vec<HttpHeader>,
    /// The provider says this URL expires and must not be stored.
    pub expires: bool,
    pub subtitles: Vec<SubtitleDescriptor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleDescriptor {
    pub id: String,
    pub url: String,
    /// ISO 639 code as given by the provider (`eng`, `en`, …).
    pub lang: String,
    pub label: Option<String>,
    pub provider_id: String,
    /// Optional validated request headers (e.g. same-origin Jellyfin auth). Stripped before IPC to UI.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<HttpHeader>,
}

// ───────────────────────────── library ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryEntry {
    pub summary: MediaSummary,
    pub favorite: bool,
    pub progress: Option<PlaybackProgress>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_stremio_ids() {
        let a = MediaId::from_stremio("tt0111161").unwrap();
        assert_eq!((a.namespace(), a.value()), ("imdb", "tt0111161"));
        let b = MediaId::from_stremio("tmdb:278").unwrap();
        assert_eq!((b.namespace(), b.value()), ("tmdb", "278"));
        let c = MediaId::from_stremio("mock-42").unwrap();
        assert_eq!(c.namespace(), OPAQUE_NAMESPACE);
        // An episode-shaped id is not a known namespace: stays opaque.
        let d = MediaId::from_stremio("tt1:1:2").unwrap();
        assert_eq!(d.namespace(), OPAQUE_NAMESPACE);
        for raw in ["tt0111161", "tmdb:278", "mock-42", "tt1:1:2"] {
            assert_eq!(MediaId::from_stremio(raw).unwrap().to_stremio(), raw);
        }
    }

    #[test]
    fn an_id_that_starts_with_opaque_still_round_trips_and_blank_values_are_refused() {
        let id = MediaId::from_stremio("opaque:foo").unwrap();
        assert_eq!((id.namespace(), id.value()), (OPAQUE_NAMESPACE, "opaque:foo"));
        assert_eq!(id.to_stremio(), "opaque:foo");
        assert!(MediaId::new("tmdb", "   ").is_err());
        assert!(MediaId::new("tmdb", "").is_err());
        assert_eq!("MOVIE".parse::<MediaType>().unwrap(), MediaType::Movie);
        assert!("film".parse::<MediaType>().is_err());
    }

    #[test]
    fn canonical_round_trip() {
        let id = MediaId::from_stremio("kitsu:7442").unwrap();
        let s = id.to_string();
        assert_eq!(s, "kitsu:7442");
        assert_eq!(s.parse::<MediaId>().unwrap(), id);
        let json = serde_json::to_string(&id).unwrap();
        assert_eq!(json, "\"kitsu:7442\"");
        assert_eq!(serde_json::from_str::<MediaId>(&json).unwrap(), id);
    }

    #[test]
    fn rejects_bad_ids() {
        assert!(MediaId::new("IMDB", "tt1").is_err());
        assert!(MediaId::new("", "x").is_err());
        assert!(MediaId::new("imdb", "").is_err());
        assert!(MediaId::new("imdb", "a\nb").is_err());
        assert!(MediaId::new("imdb", &"x".repeat(limits::MAX_ID_LEN + 1)).is_err());
        assert!(MediaId::imdb("nm123").is_err());
        assert!("noseparator".parse::<MediaId>().is_err());
    }

    #[test]
    fn media_types() {
        assert_eq!("tv".parse::<MediaType>().unwrap(), MediaType::Tv);
        // Round-trips exactly: add-ons route on the type string.
        for t in ["movie", "series", "channel", "tv"] {
            assert_eq!(t.parse::<MediaType>().unwrap().as_str(), t);
        }
        assert_eq!("Movie".parse::<MediaType>().unwrap(), MediaType::Movie);
        assert!("podcast".parse::<MediaType>().is_err());
    }
}
