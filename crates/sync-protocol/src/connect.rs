//! Nimbus Connect (`nimbus-connect/1`): zero-URL cross-device playback handoff
//! and companion remote-control wire types.
//!
//! Security invariant: [`HandoffRequest`] NEVER carries raw stream URLs,
//! HTTP headers, or provider credentials. The receiving Nimbus instance always
//! resolves and validates streams locally through its own provider registry and
//! `SafeHttpClient`.

use nimbus_domain::PlayableRef;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const CONNECT_PROTOCOL: &str = "nimbus-connect/1";
pub const CONNECT_MDNS_SERVICE_TYPE: &str = "_nimbus-remote._tcp.local.";
/// [`crate::ClientConfig::features`] entry advertised by sync servers with ephemeral presence relay.
pub const FEATURE_CONNECT: &str = "connect";

/// Strict frame size limit on LAN TLS connections (64 KiB).
pub const MAX_CONNECT_FRAME_BYTES: usize = 64 * 1024;
/// Maximum allowed search query sent over companion remote.
pub const MAX_SEARCH_QUERY_LEN: usize = 200;
/// Maximum device name length advertised over mDNS / presence.
pub const MAX_CONNECT_DEVICE_NAME: usize = 100;
/// Maximum audio/subtitle language code length.
pub const MAX_LANG_TAG_LEN: usize = 16;
/// Maximum allowed playback position in milliseconds (30 days).
const MAX_POSITION_MS: i64 = 30 * 24 * 3600 * 1000;
/// Maximum allowed subtitle delay offset in milliseconds (±60 s).
const MAX_SUB_DELAY_MS: i64 = 60_000;
/// Maximum provider hint or binge group string length.
const MAX_HINT_LEN: usize = 128;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidConnectMessage {
    #[error("profile id {0:?} is not valid")]
    BadProfile(String),
    #[error("{0} is out of range")]
    OutOfRange(&'static str),
    #[error("{0} is too long")]
    TooLong(&'static str),
    #[error("{0} contains invalid characters")]
    InvalidChars(&'static str),
    #[error("{0} must not contain a URL")]
    UrlForbidden(&'static str),
    #[error("search query is empty")]
    EmptyQuery,
}

fn contains_url_scheme(raw: &str) -> bool {
    let lower = raw.trim().to_ascii_lowercase();
    ["http://", "https://", "magnet:", "rtsp://", "rtmp://", "file://", "ftp://", "data:", "javascript:"]
        .iter()
        .any(|p| lower.starts_with(p) || lower.contains("://"))
}

fn check_opt_hint(field: &'static str, value: &Option<String>, max_len: usize) -> Result<(), InvalidConnectMessage> {
    let Some(v) = value else { return Ok(()) };
    if v.len() > max_len {
        return Err(InvalidConnectMessage::TooLong(field));
    }
    if v.chars().any(char::is_control) {
        return Err(InvalidConnectMessage::InvalidChars(field));
    }
    if contains_url_scheme(v) {
        return Err(InvalidConnectMessage::UrlForbidden(field));
    }
    Ok(())
}

/// A reachable, paired, or online Nimbus peer unified across LAN mDNS and Sync presence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectTarget {
    pub device_id: Uuid,
    pub device_name: String,
    pub platform: String,
    pub paired: bool,
    pub lan_reachable: bool,
    pub sync_online: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cert_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lan_addr: Option<String>,
}

/// Zero-URL playback handoff request.
///
/// The target device resolves streams locally from `target` using its own
/// installed extensions and `SafeHttpClient` / `NetworkPolicy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoffRequest {
    pub profile_id: String,
    pub target: PlayableRef,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_hint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binge_group: Option<String>,
    #[serde(default)]
    pub position_ms: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle_lang: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sub_delay_ms: Option<i64>,
}

impl HandoffRequest {
    pub fn validate(&self) -> Result<(), InvalidConnectMessage> {
        if !crate::valid_profile_id(&self.profile_id) {
            return Err(InvalidConnectMessage::BadProfile(self.profile_id.clone()));
        }
        if !(0..=MAX_POSITION_MS).contains(&self.position_ms) {
            return Err(InvalidConnectMessage::OutOfRange("positionMs"));
        }
        if let Some(d) = self.sub_delay_ms
            && !(-MAX_SUB_DELAY_MS..=MAX_SUB_DELAY_MS).contains(&d)
        {
            return Err(InvalidConnectMessage::OutOfRange("subDelayMs"));
        }
        if contains_url_scheme(&self.target.id.to_string()) || contains_url_scheme(&self.target.id.to_stremio()) {
            return Err(InvalidConnectMessage::UrlForbidden("target.id"));
        }
        if let Some(vid) = &self.target.video_id {
            if vid.len() > 256 {
                return Err(InvalidConnectMessage::TooLong("target.videoId"));
            }
            if vid.chars().any(char::is_control) {
                return Err(InvalidConnectMessage::InvalidChars("target.videoId"));
            }
            if contains_url_scheme(vid) {
                return Err(InvalidConnectMessage::UrlForbidden("target.videoId"));
            }
        }
        check_opt_hint("providerHint", &self.provider_hint, MAX_HINT_LEN)?;
        check_opt_hint("bingeGroup", &self.binge_group, MAX_HINT_LEN)?;
        check_opt_hint("audioLang", &self.audio_lang, MAX_LANG_TAG_LEN)?;
        check_opt_hint("subtitleLang", &self.subtitle_lang, MAX_LANG_TAG_LEN)?;
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKindArg {
    Audio,
    Subtitle,
}

/// Companion remote-control action sent to a playing or idle Nimbus instance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RemoteAction {
    Pause,
    Resume,
    #[serde(rename_all = "camelCase")]
    Seek {
        position_ms: i64,
    },
    #[serde(rename_all = "camelCase")]
    SelectTrack {
        track_kind: TrackKindArg,
        #[serde(default)]
        track_id: Option<i64>,
    },
    Stop,
    #[serde(rename_all = "camelCase")]
    SendSearchQuery {
        query: String,
    },
}

impl RemoteAction {
    pub fn validate(&self) -> Result<(), InvalidConnectMessage> {
        match self {
            Self::Pause | Self::Resume | Self::Stop | Self::SelectTrack { .. } => Ok(()),
            Self::Seek { position_ms } => {
                if !(0..=MAX_POSITION_MS).contains(position_ms) {
                    return Err(InvalidConnectMessage::OutOfRange("positionMs"));
                }
                Ok(())
            }
            Self::SendSearchQuery { query } => {
                let trimmed = query.trim();
                if trimmed.is_empty() {
                    return Err(InvalidConnectMessage::EmptyQuery);
                }
                if query.chars().count() > MAX_SEARCH_QUERY_LEN {
                    return Err(InvalidConnectMessage::TooLong("query"));
                }
                if query.chars().any(char::is_control) {
                    return Err(InvalidConnectMessage::InvalidChars("query"));
                }
                Ok(())
            }
        }
    }
}

/// Live playback state reported by a controlled Nimbus screen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemotePlaybackStatus {
    pub device_id: Uuid,
    pub device_name: String,
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub volume: f64,
    pub muted: bool,
}

/// Envelope exchanged over both LAN mTLS and Sync server ephemeral presence relay.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ConnectCommand {
    Handoff { request: HandoffRequest },
    Action { action: RemoteAction },
    RequestStatus,
    Status { status: RemotePlaybackStatus },
    Ping,
    Pong,
}

impl ConnectCommand {
    pub fn validate(&self) -> Result<(), InvalidConnectMessage> {
        match self {
            Self::Handoff { request } => request.validate(),
            Self::Action { action } => action.validate(),
            Self::RequestStatus | Self::Ping | Self::Pong => Ok(()),
            Self::Status { status } => {
                if status.device_name.len() > MAX_CONNECT_DEVICE_NAME {
                    return Err(InvalidConnectMessage::TooLong("deviceName"));
                }
                if status.title.as_ref().is_some_and(|t| t.len() > 300) {
                    return Err(InvalidConnectMessage::TooLong("title"));
                }
                if !status.volume.is_finite() || !(0.0..=200.0).contains(&status.volume) {
                    return Err(InvalidConnectMessage::OutOfRange("volume"));
                }
                Ok(())
            }
        }
    }
}

/// An online device announced by the Sync server's in-memory presence hub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceDevice {
    pub device_id: Uuid,
    pub name: String,
    pub platform: String,
}

/// Body of `POST /v1/presence/command`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PresenceCommandRequest {
    pub target_device_id: Uuid,
    pub command: ConnectCommand,
}

/// Server-sent event payload emitted on `GET /v1/presence/stream`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum PresenceEvent {
    Devices {
        devices: Vec<PresenceDevice>,
    },
    #[serde(rename_all = "camelCase")]
    Command {
        from_device_id: Uuid,
        from_device_name: String,
        command: Box<ConnectCommand>,
    },
    Ping,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::{MediaId, MediaType};

    fn sample_target() -> PlayableRef {
        PlayableRef { media_type: MediaType::Movie, id: MediaId::from_stremio("tt0111161").unwrap(), video_id: None }
    }

    #[test]
    fn handoff_request_rejects_raw_urls_and_bounds_fields() {
        let ok = HandoffRequest {
            profile_id: "default".into(),
            target: sample_target(),
            provider_hint: Some("torrentio".into()),
            binge_group: Some("1080p-hdr".into()),
            position_ms: 42_000,
            audio_lang: Some("en".into()),
            subtitle_lang: Some("es".into()),
            sub_delay_ms: Some(-500),
        };
        assert_eq!(ok.validate(), Ok(()));

        let url_in_hint = HandoffRequest { provider_hint: Some("https://evil.test/stream.m3u8".into()), ..ok.clone() };
        assert_eq!(url_in_hint.validate(), Err(InvalidConnectMessage::UrlForbidden("providerHint")));

        let magnet_in_binge = HandoffRequest { binge_group: Some("magnet:?xt=urn:btih:abc".into()), ..ok.clone() };
        assert_eq!(magnet_in_binge.validate(), Err(InvalidConnectMessage::UrlForbidden("bingeGroup")));

        let url_in_target = HandoffRequest {
            target: PlayableRef {
                media_type: MediaType::Movie,
                id: MediaId::from_stremio("http://127.0.0.1/secret.mp4").unwrap(),
                video_id: None,
            },
            ..ok.clone()
        };
        assert_eq!(url_in_target.validate(), Err(InvalidConnectMessage::UrlForbidden("target.id")));

        let neg_pos = HandoffRequest { position_ms: -1, ..ok.clone() };
        assert_eq!(neg_pos.validate(), Err(InvalidConnectMessage::OutOfRange("positionMs")));

        let bad_delay = HandoffRequest { sub_delay_ms: Some(120_000), ..ok.clone() };
        assert_eq!(bad_delay.validate(), Err(InvalidConnectMessage::OutOfRange("subDelayMs")));

        let bad_profile = HandoffRequest { profile_id: "../etc".into(), ..ok };
        assert!(matches!(bad_profile.validate(), Err(InvalidConnectMessage::BadProfile(_))));
    }

    #[test]
    fn remote_actions_and_status_round_trip() {
        let actions = vec![
            RemoteAction::Pause,
            RemoteAction::Resume,
            RemoteAction::Seek { position_ms: 12_345 },
            RemoteAction::SelectTrack { track_kind: TrackKindArg::Audio, track_id: Some(2) },
            RemoteAction::SelectTrack { track_kind: TrackKindArg::Subtitle, track_id: None },
            RemoteAction::Stop,
            RemoteAction::SendSearchQuery { query: "Blade Runner".into() },
        ];
        for a in actions {
            assert_eq!(a.validate(), Ok(()));
            let json = serde_json::to_string(&a).unwrap();
            let back: RemoteAction = serde_json::from_str(&json).unwrap();
            assert_eq!(back, a);
        }
        assert_eq!(RemoteAction::SendSearchQuery { query: "   ".into() }.validate(), Err(InvalidConnectMessage::EmptyQuery));
        assert_eq!(RemoteAction::Seek { position_ms: -5 }.validate(), Err(InvalidConnectMessage::OutOfRange("positionMs")));

        let status = RemotePlaybackStatus {
            device_id: Uuid::new_v4(),
            device_name: "Living room TV".into(),
            state: "playing".into(),
            title: Some("Dune".into()),
            position_ms: 1000,
            duration_ms: 9000,
            volume: 85.0,
            muted: false,
        };
        let cmd = ConnectCommand::Status { status: status.clone() };
        assert_eq!(cmd.validate(), Ok(()));
        let back: ConnectCommand = serde_json::from_str(&serde_json::to_string(&cmd).unwrap()).unwrap();
        assert_eq!(back, ConnectCommand::Status { status });
    }
}
