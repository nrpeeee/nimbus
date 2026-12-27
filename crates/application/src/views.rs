//! UI-facing return types. All camelCase JSON.

use nimbus_domain::{MediaDetails, MediaSummary, MediaType, PlaybackProgress, SubtitleDescriptor};
use nimbus_local_store::WatchEntry;
use nimbus_playback::{Chapter, PlayerSnapshot};
use nimbus_provider_api::{CatalogDef, ProviderManifest};
use nimbus_stream_resolver::RankedStream;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatus {
    pub version: String,
    pub data_dir: String,
    pub device_id: String,
    pub outbox_pending: i64,
    /// This build has a torrent engine running.
    pub torrent_available: bool,
}

/// What can be said for certain about how an add-on is reached. Nimbus can't vouch for who runs one, so this doesn't
/// claim to: it says whether the connection to it can be read or changed on the way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderTrust {
    /// A personal media server owned by the user (e.g., Jellyfin).
    Personal,
    /// On this device or the home network, at an address the user approved.
    Local,
    /// Over HTTPS.
    Encrypted,
    /// Plain HTTP over the internet.
    Unencrypted,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderInfo {
    pub manifest: ProviderManifest,
    pub manifest_url: String,
    pub trust: ProviderTrust,
    pub enabled: bool,
    /// How its recent requests went (empty until it has been used).
    pub health: crate::health::ProviderHealth,
    /// Why it couldn't be loaded, if it couldn't. For `localNeedsApproval`, `host` is the address to allow.
    pub problem: Option<crate::AppError>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderPreview {
    pub manifest: ProviderManifest,
    pub manifest_url: String,
    pub trust: ProviderTrust,
    pub already_installed: bool,
}

/// Request payload for testing or adding a personal Jellyfin server.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JellyfinCredentials {
    pub server_url: String,
    pub api_key: Option<String>,
    pub username: Option<String>,
    pub password: Option<String>,
    /// The user was told that this address isn't encrypted, and wants to sign in anyway.
    #[serde(default)]
    pub allow_unencrypted: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRow {
    pub provider_id: String,
    pub provider_name: String,
    pub catalog_id: String,
    pub media_type: MediaType,
    pub title: String,
    pub items: Vec<MediaSummary>,
    pub error: Option<String>,
    /// Served from cache because the provider couldn't be reached.
    pub stale: bool,
    /// Stable identity of the row, the same on every launch: what the saved Home layout lists.
    pub key: String,
    /// Hidden from Home. Still listed, so that it can be shown again.
    pub hidden: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeView {
    pub continue_watching: Vec<WatchEntry>,
    pub rows: Vec<CatalogRow>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverCatalog {
    pub provider_id: String,
    pub provider_name: String,
    pub catalog: CatalogDef,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogQuery {
    pub provider_id: String,
    pub catalog_id: String,
    pub media_type: MediaType,
    pub genre: Option<String>,
    #[serde(default)]
    pub skip: u32,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetailsView {
    /// Shared with the in-memory cache: a long series is a lot to copy.
    pub details: Arc<MediaDetails>,
    pub favorite: bool,
    pub progress: Vec<PlaybackProgress>,
    /// What "Play" should do: the episode/movie to continue and where.
    pub resume: Option<ResumeHint>,
    /// Details came from cache because no provider answered.
    pub offline: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ResumeHint {
    pub video_id: Option<String>,
    pub label: String,
    pub position_ms: i64,
    pub duration_ms: i64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderFailure {
    pub provider_id: String,
    pub provider_name: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamsView {
    pub streams: Vec<RankedStream>,
    pub failures: Vec<ProviderFailure>,
    /// Subtitles from subtitle-only providers, added to whichever stream plays.
    pub extra_subtitles: Vec<SubtitleDescriptor>,
}

impl StreamsView {
    /// Strip auth headers and URL secrets before sending a `StreamsView` across IPC to the webview or TV UI.
    /// Playback looks up the unredacted descriptor internally from `AppCore::streams` by stream id.
    pub fn sanitized_for_client(&self) -> Self {
        let streams = self
            .streams
            .iter()
            .cloned()
            .map(|mut r| {
                r.stream.headers.clear();
                if let nimbus_domain::StreamSource::Url { ref mut url } = r.stream.source {
                    *url = nimbus_security::redact_url(url);
                }
                for sub in &mut r.stream.subtitles {
                    sub.headers.clear();
                    sub.url = nimbus_security::redact_url(&sub.url);
                }
                r
            })
            .collect();
        let extra_subtitles = self
            .extra_subtitles
            .iter()
            .cloned()
            .map(|mut sub| {
                sub.headers.clear();
                sub.url = nimbus_security::redact_url(&sub.url);
                sub
            })
            .collect();
        Self { streams, failures: self.failures.clone(), extra_subtitles }
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NowPlayingInfo {
    pub summary: MediaSummary,
    /// Provider's grouping for "same source, next episode" (Stremio `bingeGroup`).
    pub binge_group: Option<String>,
    /// The episode after this one, if any (series only).
    pub next_video: Option<NextVideo>,
    pub video_id: Option<String>,
    pub video_title: Option<String>,
    pub stream_id: String,
    pub stream_label: String,
    pub provider_name: String,
    /// When "Up next" should appear, the same on every screen.
    pub up_next: UpNextTiming,
}

/// How long before the end "Up next" is offered: a full episode has credits, a short clip hardly any.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpNextTiming {
    pub lead_secs: u32,
    pub short_lead_secs: u32,
    /// Videos no longer than this use `short_lead_secs`.
    pub short_up_to_secs: u32,
}

pub const UP_NEXT: UpNextTiming = UpNextTiming { lead_secs: 40, short_lead_secs: 20, short_up_to_secs: 600 };

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum EpisodeOutcome {
    Started,
    /// No add-on has a source that can be played here.
    NoSource,
    /// Something else was asked for (or the player was closed) while the sources were being looked up.
    Superseded,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EpisodeStart {
    pub outcome: EpisodeOutcome,
    pub player: PlayerView,
}

/// What a TV being cast to is doing, as far as watch history cares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CastPlayback {
    Playing,
    Paused,
    Finished,
}

/// Where the video that is playing now can be fetched from, for handing it to another device (casting).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CastTarget {
    /// The address the player was given: the add-on's link after redirects, or the torrent engine's loopback address.
    pub url: String,
    /// The headers that go with `url` (kept only if they may go where the link ended up).
    pub headers: std::collections::BTreeMap<String, String>,
    /// `url` is the local torrent engine's, so only this computer can reach it directly.
    pub torrent: bool,
    /// The provider's name for the file (e.g. `Movie.2024.mkv`), when it gave one.
    pub file_name: Option<String>,
}

/// What a cast may fetch for the video playing now, checked by the core just before the hand-over.
#[derive(Debug, Clone)]
pub struct CastMedia {
    /// Where the link ended up after its redirects, each hop checked against the network policy. For a torrent, the
    /// local engine's loopback address.
    pub url: String,
    /// The headers that may go to `url`.
    pub headers: Vec<(String, String)>,
    /// `url` is the local torrent engine's.
    pub torrent: bool,
    pub file_name: Option<String>,
    /// The player session showing it; what is watched on the TV is reported back with this.
    pub playback: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextVideo {
    pub id: String,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerView {
    pub snapshot: PlayerSnapshot,
    pub now_playing: Option<NowPlayingInfo>,
    #[serde(default)]
    pub chapters: Vec<Chapter>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryView {
    pub favorites: Vec<MediaSummary>,
    pub continue_watching: Vec<WatchEntry>,
    pub history: Vec<WatchEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchGroup {
    pub provider_id: String,
    pub provider_name: String,
    pub catalog_name: String,
    pub media_type: MediaType,
    pub items: Vec<MediaSummary>,
    pub error: Option<String>,
}
