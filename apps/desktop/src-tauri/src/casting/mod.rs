pub mod cast_client;
pub mod commands;
pub mod device_auth;
pub mod discovery;
pub mod media_bridge;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::future::Future;
use std::net::Ipv4Addr;
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::{Mutex, RwLock, watch};

use crate::casting::cast_client::CastSessionHandle;
use crate::casting::discovery::DiscoveryController;
use crate::casting::media_bridge::MediaBridge;

pub const EVENT_PLAYBACK_STATUS: &str = "cast://playback-status";
/// The cast ended without the page asking: the device is gone, the video finished or the TV was taken over.
pub const EVENT_SESSION_ENDED: &str = "cast://session-ended";

pub const DEFAULT_MEDIA_RECEIVER_APP_ID: &str = "CC1AD845";
pub const YOUTUBE_RECEIVER_APP_ID: &str = "233637DE";

#[derive(Debug, Error)]
pub enum CastError {
    #[error("Device not found: {0}")]
    DeviceNotFound(String),

    #[error("No active cast session")]
    NoActiveSession,

    #[error("mDNS discovery error: {0}")]
    Discovery(String),

    #[error("Network/TLS connection error: {0}")]
    Connection(String),

    #[error("CASTV2 protocol error: {0}")]
    Protocol(String),

    #[error("Device authentication failed: {0}")]
    Auth(String),

    #[error("Media bridge error: {0}")]
    MediaBridge(String),

    #[error("Subtitle parsing/fetch error: {0}")]
    Subtitle(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Serialize)]
struct SerializedCastError<'a> {
    code: &'static str,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<&'a str>,
}

impl Serialize for CastError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        let code = match self {
            CastError::DeviceNotFound(_) => "DEVICE_NOT_FOUND",
            CastError::NoActiveSession => "NO_ACTIVE_SESSION",
            CastError::Discovery(_) => "DISCOVERY_ERROR",
            CastError::Connection(_) => "CONNECTION_ERROR",
            CastError::Protocol(_) => "PROTOCOL_ERROR",
            CastError::Auth(_) => "DEVICE_AUTH_FAILED",
            CastError::MediaBridge(_) => "MEDIA_BRIDGE_ERROR",
            CastError::Subtitle(_) => "SUBTITLE_ERROR",
            CastError::Io(_) => "IO_ERROR",
        };
        SerializedCastError { code, message: self.to_string(), detail: None }.serialize(serializer)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CastDevice {
    pub id: String,
    pub friendly_name: String,
    pub model_name: String,
    pub ip: Ipv4Addr,
    pub port: u16,
}

/// What to cast. The page never names an address: `Current` means the video the player has open, whose link the core
/// checks and hands over itself (`AppCore::cast_media`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CastSource {
    /// The video that is playing now.
    Current,
    /// YouTube video ID (cast directly to receiver app 233637DE)
    YouTube { video_id: String },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrackRequest {
    /// The file or link of an external subtitle the player has loaded (as its track list shows). The core refuses
    /// anything else, so this can't be used to read other files or addresses.
    pub source: String,
    #[serde(default = "default_sub_lang")]
    pub language: String,
    #[serde(default = "default_sub_label")]
    pub label: String,
}

fn default_sub_lang() -> String {
    "en".to_string()
}

fn default_sub_label() -> String {
    "Subtitles".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CastMediaRequest {
    pub source: CastSource,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub poster_url: Option<String>,
    #[serde(default)]
    pub content_type: Option<String>,
    #[serde(default)]
    pub subtitle: Option<SubtitleTrackRequest>,
    #[serde(default)]
    pub start_position_secs: Option<f64>,
    /// Require the FFmpeg remux (fragmented MP4 + AAC audio); fails when FFmpeg is missing.
    #[serde(default)]
    pub use_ffmpeg_remux: bool,
    /// Best effort: remux with FFmpeg when it is installed, otherwise carry on with the plain proxy.
    #[serde(default)]
    pub prefer_ffmpeg_remux: bool,
    /// With remuxing, transcode the video to H.264 too (only needed by 1st-3rd gen Chromecasts).
    #[serde(default)]
    pub transcode_video_to_h264: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStatusEvent {
    pub device_id: String,
    pub app_id: String,
    pub player_state: String, // "IDLE" | "BUFFERING" | "PLAYING" | "PAUSED"
    pub current_time: f64,
    pub duration: Option<f64>,
    pub volume_level: f32,
    pub is_muted: bool,
    pub idle_reason: Option<String>,
}

/// The remuxed cast in progress, kept so a seek can restart FFmpeg at the new position.
#[derive(Debug, Clone)]
pub struct ActiveRemuxContext {
    pub device_id: String,
    pub request: CastMediaRequest,
}

/// Which load or stop is the newest.
#[derive(Debug)]
pub struct Requests(watch::Sender<u64>);

impl Default for Requests {
    fn default() -> Self {
        Self(watch::Sender::new(0))
    }
}

impl Requests {
    /// Start a new one, calling off those before it.
    pub fn next(&self) -> u64 {
        let mut mine = 0;
        self.0.send_modify(|n| {
            *n += 1;
            mine = *n;
        });
        mine
    }

    /// Run `work` for request `mine`, dropping it where it is as soon as a newer request comes. `None` if it was.
    pub async fn unless_superseded<T>(&self, mine: u64, work: impl Future<Output = T>) -> Option<T> {
        let mut newest = self.0.subscribe();
        tokio::select! {
            biased;
            _ = newest.wait_for(|n| *n != mine) => None,
            done = work => Some(done),
        }
    }
}

pub struct CastState {
    pub devices: Arc<RwLock<HashMap<String, CastDevice>>>,
    pub discovery: Mutex<Option<DiscoveryController>>,
    pub bridge: Arc<MediaBridge>,
    /// Held only to look at or swap the session, never across anything that waits for the TV.
    pub active_session: Mutex<Option<Arc<CastSessionHandle>>>,
    /// Held by the load under way, so loading and stopping don't set up and tear down the bridge at once.
    pub loading: Mutex<()>,
    /// Counts loads and stops; a newer one calls off the load under way.
    pub requests: Requests,
    pub active_remux: Mutex<Option<ActiveRemuxContext>>,
    pub trust_anchors: Arc<device_auth::AuthTrustAnchors>,
}

impl CastState {
    pub async fn new(http: nimbus_security::SafeHttpClient) -> Result<Self, CastError> {
        // Install rustls ring CryptoProvider once for the entire process
        let _ = rustls::crypto::ring::default_provider().install_default();

        let trust_anchors = Arc::new(device_auth::AuthTrustAnchors::from_pem_bytes(include_bytes!("../../certs/cast_root_cas.pem"))?);

        let bridge = MediaBridge::start(http).await?;
        Ok(Self {
            devices: Arc::new(RwLock::new(HashMap::new())),
            discovery: Mutex::new(None),
            bridge: Arc::new(bridge),
            active_session: Mutex::new(None),
            loading: Mutex::new(()),
            requests: Requests::default(),
            active_remux: Mutex::new(None),
            trust_anchors,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_newer_request_calls_off_the_one_under_way() {
        let requests = Requests::default();
        let first = requests.next();
        let (result, ()) = tokio::join!(requests.unless_superseded(first, std::future::pending::<()>()), async {
            tokio::task::yield_now().await;
            requests.next();
        });
        assert_eq!(result, None);
        assert_eq!(requests.unless_superseded(first, async { 1 }).await, None, "already called off");
        assert_eq!(requests.unless_superseded(requests.next(), async { 1 }).await, Some(1));
    }
}
