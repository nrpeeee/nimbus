pub mod cast_client;
pub mod commands;
pub mod device_auth;
pub mod discovery;
pub mod media_bridge;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::sync::Arc;
use thiserror::Error;
use tokio::sync::{Mutex, RwLock};

use crate::casting::cast_client::CastSessionHandle;
use crate::casting::discovery::DiscoveryController;
use crate::casting::media_bridge::MediaBridge;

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
        SerializedCastError {
            code,
            message: self.to_string(),
            detail: None,
        }
        .serialize(serializer)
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

#[derive(Debug, Clone, Serialize, Deserialize)]
// `rename_all` alone renames only the variants; the fields inside them (`local_stream_url`, `force_proxy`,
// `video_id`) need `rename_all_fields`, or the page's `localStreamUrl` is rejected as a missing field.
#[serde(rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum CastSource {
    /// Public HTTP/HTTPS, HLS (.m3u8), or DASH (.mpd) URL
    DirectUrl {
        url: String,
        #[serde(default)]
        headers: HashMap<String, String>,
        #[serde(default)]
        force_proxy: bool,
    },
    /// Local HTTP stream URL exposed by librqbit (e.g. http://127.0.0.1:3030/torrents/0/stream/0)
    LocalTorrentStream {
        local_stream_url: String,
    },
    /// YouTube video ID (cast directly to receiver app 233637DE)
    YouTube {
        video_id: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrackRequest {
    /// Local filesystem path (.srt, .vtt, .ass) or remote HTTP(S) URL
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

pub struct CastState {
    pub devices: Arc<RwLock<HashMap<String, CastDevice>>>,
    pub discovery: Mutex<Option<DiscoveryController>>,
    pub bridge: Arc<MediaBridge>,
    pub active_session: Mutex<Option<CastSessionHandle>>,
    pub active_remux: Mutex<Option<ActiveRemuxContext>>,
    pub trust_anchors: Arc<device_auth::AuthTrustAnchors>,
}

impl CastState {
    pub async fn new() -> Result<Self, CastError> {
        // Install rustls ring CryptoProvider once for the entire process
        let _ = rustls::crypto::ring::default_provider().install_default();

        let trust_anchors = Arc::new(device_auth::AuthTrustAnchors::from_pem_bytes(
            include_bytes!("../../certs/cast_root_cas.pem"),
        )?);

        let bridge = MediaBridge::start().await?;
        Ok(Self {
            devices: Arc::new(RwLock::new(HashMap::new())),
            discovery: Mutex::new(None),
            bridge: Arc::new(bridge),
            active_session: Mutex::new(None),
            active_remux: Mutex::new(None),
            trust_anchors,
        })
    }
}