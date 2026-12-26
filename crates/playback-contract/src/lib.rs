//! The playback contract. Desktop implements it with libmpv, Android TV with
//! Media3; the application layer only ever sees these types.

mod mpv_options;
mod properties;
pub use mpv_options::{HARDENED, MpvTarget, mpv_options};
pub use properties::{audio_properties, colorspace_hint, subtitle_style_properties, video_properties};

use nimbus_domain::HttpHeader;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackState {
    #[default]
    Idle,
    Resolving,
    Ready,
    Playing,
    Paused,
    Buffering,
    Ended,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    /// Player-specific id, unique within its kind.
    pub id: i64,
    pub kind: TrackKind,
    pub title: Option<String>,
    pub lang: Option<String>,
    pub codec: Option<String>,
    pub selected: bool,
    pub external: bool,
    /// For an external track, the file or URL it was loaded from (used to cast subtitles to a TV).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExternalSubtitle {
    pub url: String,
    pub lang: String,
    pub title: Option<String>,
    /// Internal request headers for fetching this subtitle via `SafeHttpClient` / `StreamProxy`. Never serialized to players.
    #[serde(default, skip_serializing)]
    pub headers: Vec<HttpHeader>,
}

/// A subtitle for what is already playing, saved to disk.
#[derive(Debug, Clone, PartialEq)]
pub struct SubtitleFile {
    pub path: std::path::PathBuf,
    pub lang: String,
    pub title: String,
    /// Show it, unless a subtitle is showing already.
    pub select: bool,
    /// The `MediaSource::session` it is for; a player on to another source ignores it.
    pub session: u64,
}

/// Everything a player needs to open a source. URLs have already passed the
/// network policy and redirect resolution by the time they get here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaSource {
    pub url: String,
    pub headers: Vec<HttpHeader>,
    pub title: String,
    pub start_ms: Option<i64>,
    /// Only for a player that can't add subtitles later (see `Player::adds_subtitles_while_playing`). Their hosts have
    /// nothing to do with the video's, so they must not be sent its `headers`.
    pub subtitles: Vec<ExternalSubtitle>,
    /// ISO 639 codes, most preferred first.
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    /// Per-device buffering and subtitle appearance.
    #[serde(default)]
    pub tuning: PlayerTuning,
    /// The source is labeled Dolby Vision. Profile 5 only looks right through the newer renderer, which can
    /// apply Dolby Vision's own color conversion; the classic one shows it green and purple.
    #[serde(default)]
    pub dolby_vision: bool,
    /// Which playback this is, counted by the core. A player reports it back with every event (see `EventSink`).
    #[serde(default)]
    pub session: u64,
}

/// Buffering and network behavior for one playback. The defaults are what Nimbus used before
/// these became settings, so an old client that doesn't send them behaves as it always did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BufferTuning {
    /// Most media kept ahead of the playhead, in MiB.
    pub cache_mib: u32,
    /// After running dry, seconds of video to gather before resuming.
    pub resume_after_secs: u32,
    /// Seconds without data before a network read gives up.
    pub network_timeout_secs: u32,
}

impl BufferTuning {
    pub const CACHE_MIB: std::ops::RangeInclusive<u32> = 16..=2048;
    pub const RESUME_SECS: std::ops::RangeInclusive<u32> = 0..=30;
    pub const TIMEOUT_SECS: std::ops::RangeInclusive<u32> = 5..=120;

    /// The same values forced into the ranges above.
    pub fn clamped(self) -> Self {
        Self {
            cache_mib: self.cache_mib.clamp(*Self::CACHE_MIB.start(), *Self::CACHE_MIB.end()),
            resume_after_secs: self.resume_after_secs.clamp(*Self::RESUME_SECS.start(), *Self::RESUME_SECS.end()),
            network_timeout_secs: self.network_timeout_secs.clamp(*Self::TIMEOUT_SECS.start(), *Self::TIMEOUT_SECS.end()),
        }
    }
}

impl Default for BufferTuning {
    fn default() -> Self {
        Self { cache_mib: 150, resume_after_secs: 4, network_timeout_secs: 30 }
    }
}

/// How subtitles are drawn (text subtitles; picture subtitles are left alone).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleStyle {
    /// Text size as a percentage of the default (50–200).
    pub size_percent: u32,
    /// Vertical position: 0 is the top of the picture, 100 the bottom (the default).
    pub position: u32,
    /// Outline thickness, 0–10.
    pub outline: u32,
    /// Drop shadow distance, 0–10.
    pub shadow: u32,
    /// Draw a translucent box behind the text.
    pub background: bool,
    /// Font family, or empty for the player's default. Only plain family names are accepted.
    pub font: String,
    /// Text color as `#RRGGBB`.
    pub color: String,
}

impl SubtitleStyle {
    pub const SIZE_PERCENT: std::ops::RangeInclusive<u32> = 50..=200;
    pub const POSITION: std::ops::RangeInclusive<u32> = 0..=100;
    pub const OUTLINE: std::ops::RangeInclusive<u32> = 0..=10;
    pub const SHADOW: std::ops::RangeInclusive<u32> = 0..=10;

    pub const DEFAULT_COLOR: &'static str = "#FFFFFF";

    /// The same style forced into the ranges above, with a font name and color that are safe to hand to the player.
    pub fn clamped(&self) -> Self {
        Self {
            size_percent: self.size_percent.clamp(*Self::SIZE_PERCENT.start(), *Self::SIZE_PERCENT.end()),
            position: self.position.min(*Self::POSITION.end()),
            outline: self.outline.min(*Self::OUTLINE.end()),
            shadow: self.shadow.min(*Self::SHADOW.end()),
            background: self.background,
            font: clean_font(&self.font),
            color: clean_color(&self.color),
        }
    }
}

/// A plain font family name (letters, digits, spaces and `- _ . ( )`, at most 64 characters), or empty.
fn clean_font(font: &str) -> String {
    let f = font.trim();
    let plain = f.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | '(' | ')'));
    if f.chars().count() <= 64 && plain { f.to_owned() } else { String::new() }
}

/// `#RRGGBB` (any case) or the default white.
fn clean_color(color: &str) -> String {
    let c = color.trim();
    let ok = c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|d| d.is_ascii_hexdigit());
    if ok { c.to_ascii_uppercase() } else { SubtitleStyle::DEFAULT_COLOR.to_owned() }
}

impl Default for SubtitleStyle {
    fn default() -> Self {
        Self {
            size_percent: 100,
            position: 100,
            outline: 3,
            shadow: 0,
            background: false,
            font: String::new(),
            color: Self::DEFAULT_COLOR.into(),
        }
    }
}

/// How sound is processed before it reaches the speakers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AudioProcessing {
    #[default]
    Off,
    /// Evens out loud and quiet stretches (dialogue vs action) with a gentle dynamic normalizer.
    Normalize,
    /// Strong compression plus a limiter, so explosions don't wake the house and whispers stay audible.
    Night,
}

/// HDMI / S/PDIF bitstream passthrough mode (per device).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AudioPassthrough {
    #[default]
    Off,
    /// Pass through standard compressed surround codecs (`ac3`, `eac3`, `dts`).
    Auto,
    /// Pass through Dolby Digital and Dolby Digital Plus (`ac3`, `eac3`).
    Ac3Eac3,
    /// Pass through all HD bitstream codecs (`ac3`, `eac3`, `dts`, `dts-hd`, `truehd`) with exclusive output.
    AllHd,
}

impl AudioPassthrough {
    /// Fixed allow-list of codecs Nimbus ever passes to libmpv's `audio-spdif` option.
    pub const ALLOWED_SPDIF_CODECS: &'static [&'static str] = &["ac3", "eac3", "dts", "dts-hd", "truehd"];

    /// Fixed-list `audio-spdif` value for libmpv; empty when passthrough is disabled.
    pub fn spdif_value(self) -> &'static str {
        match self {
            Self::Off => "",
            Self::Auto => "ac3,eac3,dts",
            Self::Ac3Eac3 => "ac3,eac3",
            Self::AllHd => "ac3,eac3,dts,dts-hd,truehd",
        }
    }

    pub fn is_active(self) -> bool {
        !matches!(self, Self::Off)
    }

    /// TrueHD / DTS-HD require exclusive device access so the OS mixer never resamples the bitstream.
    pub fn requires_exclusive(self) -> bool {
        matches!(self, Self::AllHd)
    }
}

/// Capabilities reported by the connected audio sink (TV speakers, soundbar, AVR).
/// Device-local and never synced across devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioChainCapabilities {
    /// Maximum discrete channels supported (e.g. 2 for stereo TV, 6 for 5.1, 8 for 7.1).
    pub max_channels: u8,
    /// Sink natively accepts Dolby Digital Plus with Atmos (E-AC-3 JOC).
    pub supports_eac3_atmos: bool,
    /// Sink natively accepts Dolby TrueHD (including TrueHD Atmos).
    pub supports_truehd: bool,
    /// Sink natively accepts DTS-HD (MA / HRA / DTS:X).
    pub supports_dts_hd: bool,
}

impl Default for AudioChainCapabilities {
    fn default() -> Self {
        Self { max_channels: 2, supports_eac3_atmos: false, supports_truehd: false, supports_dts_hd: false }
    }
}

impl AudioChainCapabilities {
    /// Clamp channel count into a safe range (`1..=16`).
    pub fn clamped(self) -> Self {
        Self { max_channels: self.max_channels.clamp(1, 16), ..self }
    }

    /// Whether the sink supports any HD/object bitstream format.
    pub fn supports_hd_bitstream(self) -> bool {
        self.supports_truehd || self.supports_dts_hd || self.supports_eac3_atmos
    }
}

/// Audio output choices (per device).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AudioTuning {
    /// Mix surround sound down to stereo, for speakers or headphones that aren't surround.
    pub downmix: bool,
    pub processing: AudioProcessing,
    /// HDMI / S/PDIF bitstream passthrough mode.
    pub passthrough: AudioPassthrough,
    /// The output device's name as the player lists it (see `Player::audio_devices`); empty is the system default.
    pub device: String,
}

impl AudioTuning {
    /// The same choices with a device name that is safe to hand to the player: no control characters, not absurdly long.
    pub fn clamped(&self) -> Self {
        let d = self.device.trim();
        let ok = d.chars().count() <= 200 && !d.chars().any(char::is_control);
        Self {
            downmix: self.downmix,
            processing: self.processing,
            passthrough: self.passthrough,
            device: if ok { d.to_owned() } else { String::new() },
        }
    }
}

/// An audio output the player can use.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioDevice {
    pub name: String,
    pub description: String,
}

/// Expert video choices (per device). Every value is a plain name from a fixed list: anything else is replaced with
/// the default before it can reach the player, so a stored or synced value can't inject an option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct VideoTuning {
    /// Hardware decoder: `auto-safe` (the player picks one that is known to work), or a specific API.
    pub decoder: String,
    /// Video renderer: `auto`, `gpu-next` or `gpu`.
    pub renderer: String,
    /// Graphics API the renderer uses: `auto`, `d3d11`, `vulkan` or `opengl`.
    pub graphics_api: String,
    /// How HDR is squeezed onto a screen that can't show it: `auto`, `bt.2390`, `mobius`, `hable`, `reinhard`, `clip`.
    pub tone_mapping: String,
    /// Clean up interlaced video (old TV recordings and DVDs).
    pub deinterlace: bool,
    /// Send HDR to the screen as HDR instead of tone-mapping it to SDR. Experimental: needs HDR turned on in
    /// Windows display settings and the gpu-next renderer; off unless asked for.
    pub hdr_output: bool,
    /// Scaling quality: `fast`, `balanced` or `high`.
    pub quality: String,
}

impl VideoTuning {
    pub const DECODERS: &'static [&'static str] =
        &["auto-safe", "d3d11va", "d3d11va-copy", "nvdec", "nvdec-copy", "dxva2", "vaapi", "vaapi-copy", "vdpau", "videotoolbox"];
    pub const RENDERERS: &'static [&'static str] = &["auto", "gpu-next", "gpu"];
    pub const GRAPHICS_APIS: &'static [&'static str] = &["auto", "d3d11", "vulkan", "opengl"];
    pub const TONE_MAPPINGS: &'static [&'static str] = &["auto", "bt.2390", "mobius", "hable", "reinhard", "clip"];
    pub const QUALITIES: &'static [&'static str] = &["fast", "balanced", "high"];

    /// The same choices with anything not on the fixed lists put back to its default.
    pub fn clamped(&self) -> Self {
        // Spelling variants (` D3D11VA `, `BT.2390`) land on the listed value; the result is always one of the list.
        let pick = |v: &str, allowed: &[&str], default: &str| {
            let wanted = v.trim().to_ascii_lowercase();
            allowed.iter().find(|a| **a == wanted).copied().unwrap_or(default).to_owned()
        };
        Self {
            decoder: pick(&self.decoder, Self::DECODERS, "auto-safe"),
            renderer: pick(&self.renderer, Self::RENDERERS, "auto"),
            graphics_api: pick(&self.graphics_api, Self::GRAPHICS_APIS, "auto"),
            tone_mapping: pick(&self.tone_mapping, Self::TONE_MAPPINGS, "auto"),
            deinterlace: self.deinterlace,
            hdr_output: self.hdr_output,
            quality: pick(&self.quality, Self::QUALITIES, "balanced"),
        }
    }
}

impl Default for VideoTuning {
    fn default() -> Self {
        Self {
            decoder: "auto-safe".into(),
            renderer: "auto".into(),
            graphics_api: "auto".into(),
            tone_mapping: "auto".into(),
            deinterlace: false,
            hdr_output: false,
            quality: "balanced".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PlayerTuning {
    pub buffer: BufferTuning,
    pub subtitles: SubtitleStyle,
    pub audio: AudioTuning,
    pub video: VideoTuning,
    /// Switch the display refresh rate to match the video's frame rate (fullscreen only on desktop).
    pub match_frame_rate: bool,
}

/// What the player is doing right now, for the stats overlay and diagnostic reports.
/// Every field is optional because players report different things and some are unknown
/// until the first frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackStats {
    /// The player engine and its version, e.g. "libmpv client API 2.2".
    pub engine: Option<String>,
    /// Video output driver or renderer (e.g. `gpu`, `gpu-next`).
    pub video_output: Option<String>,
    /// Hardware decoder in use (e.g. `d3d11va`), `no` for software, absent when unknown.
    pub hwdec: Option<String>,
    pub video_codec: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub fps: Option<f64>,
    /// Frames per second actually being produced.
    pub display_fps: Option<f64>,
    /// Video bitrate in bits per second, as the player measures it.
    pub video_bitrate: Option<u64>,
    pub audio_codec: Option<String>,
    pub audio_bitrate: Option<u64>,
    /// Channel layout of the audio in the file, e.g. `stereo` or `5.1(side)`.
    pub audio_channels: Option<String>,
    /// Channel layout actually sent to the sound device (differs from the above when downmixing).
    pub audio_out_channels: Option<String>,
    /// Transfer function of the picture, e.g. `pq` or `hlg` for HDR.
    pub gamma: Option<String>,
    pub container: Option<String>,
    /// Frames the video output skipped to keep up.
    pub dropped_frames: Option<u64>,
    /// Frames the decoder skipped to keep up.
    pub decoder_dropped_frames: Option<u64>,
}

/// Hard cap on container-native chapters exposed to clients.
pub const MAX_CHAPTERS: usize = 128;
/// Maximum length of a sanitized chapter title in characters.
const MAX_CHAPTER_TITLE_CHARS: usize = 120;

/// Deterministic classification of a container chapter, derived solely from its title and duration bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ChapterKind {
    #[default]
    Normal,
    Recap,
    Intro,
    Credits,
    Preview,
}

/// A container-native chapter entry with sanitized title and deterministic skip classification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Chapter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub start_ms: i64,
    pub end_ms: i64,
    #[serde(default)]
    pub kind: ChapterKind,
}

/// Strip control characters, trim whitespace, and cap length for untrusted container chapter titles.
pub fn sanitize_chapter_title(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|c| if c == '\n' || c == '\r' || c == '\t' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let clipped: String = cleaned.chars().take(MAX_CHAPTER_TITLE_CHARS).collect();
    let trimmed = clipped.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

fn contains_phrase(lower_words: &[&str], phrase: &[&str]) -> bool {
    if phrase.is_empty() || lower_words.len() < phrase.len() {
        return false;
    }
    lower_words.windows(phrase.len()).any(|w| w == phrase)
}

/// Deterministically classify a chapter from its sanitized title and duration sanity bounds.
/// Zero external API calls or heuristics beyond title tokens and timing bounds.
pub fn classify_chapter(title: Option<&str>, start_ms: i64, end_ms: i64, duration_ms: i64) -> ChapterKind {
    let Some(title) = title else {
        return ChapterKind::Normal;
    };
    let lower = title.to_ascii_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return ChapterKind::Normal;
    }
    let has = |phrase: &[&str]| contains_phrase(&words, phrase);
    let len_ms = end_ms.saturating_sub(start_ms);
    let has_len = end_ms > start_ms;

    // Recap: early short segment ("Previously on", "Recap", "Last time")
    let recap_match = has(&["recap"]) || has(&["previously", "on"]) || has(&["previously"]) || has(&["last", "time"]);
    if recap_match {
        let len_ok = !has_len || (10_000..=240_000).contains(&len_ms);
        let pos_ok = duration_ms <= 0 || start_ms <= 600_000.min(duration_ms / 2);
        if len_ok && pos_ok {
            return ChapterKind::Recap;
        }
    }

    // Intro: opening theme / title sequence bounded to 25s..=180s
    let intro_match = has(&["intro"])
        || has(&["opening", "theme"])
        || has(&["opening", "credits"])
        || has(&["opening", "title"])
        || has(&["opening", "titles"])
        || has(&["opening"])
        || has(&["op"])
        || has(&["main", "title"])
        || has(&["main", "titles"])
        || has(&["title", "sequence"])
        || has(&["theme", "song"]);
    if intro_match {
        let len_ok = !has_len || (25_000..=180_000).contains(&len_ms);
        let pos_ok = duration_ms <= 0 || start_ms <= 900_000.min(duration_ms / 2);
        if len_ok && pos_ok {
            return ChapterKind::Intro;
        }
    }

    // Preview: next-episode preview / sneak peek near the end
    let preview_match =
        has(&["preview"]) || has(&["next", "episode"]) || has(&["next", "time"]) || has(&["sneak", "peek"]) || has(&["teaser"]);
    if preview_match {
        let len_ok = !has_len || (10_000..=180_000).contains(&len_ms);
        let pos_ok = duration_ms <= 0 || start_ms >= duration_ms / 2;
        if len_ok && pos_ok {
            return ChapterKind::Preview;
        }
    }

    // Credits: end credits / outro near the end of media
    let credits_match = has(&["end", "credits"])
        || has(&["closing", "credits"])
        || has(&["ending", "theme"])
        || has(&["credits"])
        || has(&["ending"])
        || has(&["outro"])
        || has(&["closing"])
        || has(&["ed"]);
    if credits_match {
        let len_ok = !has_len || (10_000..=600_000).contains(&len_ms);
        let pos_ok = if duration_ms > 0 { start_ms >= duration_ms / 2 && duration_ms.saturating_sub(start_ms) <= 900_000 } else { false };
        if len_ok && pos_ok {
            return ChapterKind::Credits;
        }
    }

    ChapterKind::Normal
}

/// Sanitize, sort, fill missing `end_ms` spans, cap at [`MAX_CHAPTERS`], and deterministically classify chapters.
pub fn normalize_chapters(raw: Vec<Chapter>, duration_ms: i64) -> Vec<Chapter> {
    let dur = duration_ms.max(0);
    let mut items: Vec<Chapter> = raw
        .into_iter()
        .filter(|c| c.start_ms >= 0)
        .map(|c| Chapter {
            title: c.title.as_deref().and_then(sanitize_chapter_title),
            start_ms: c.start_ms,
            end_ms: c.end_ms.max(0),
            kind: ChapterKind::Normal,
        })
        .collect();
    items.sort_by_key(|c| c.start_ms);
    items.truncate(MAX_CHAPTERS);

    for i in 0..items.len() {
        let start = items[i].start_ms;
        let next_start = items.get(i + 1).map(|c| c.start_ms);
        let end = if items[i].end_ms > start {
            items[i].end_ms
        } else if let Some(ns) = next_start {
            ns.max(start)
        } else if dur > start {
            dur
        } else {
            start
        };
        let end = if dur > 0 { end.min(dur.max(start)) } else { end };
        items[i].end_ms = end;
        items[i].kind = classify_chapter(items[i].title.as_deref(), start, end, dur);
    }
    items
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerSnapshot {
    pub state: PlaybackState,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub volume: f64,
    pub muted: bool,
    pub subtitle_delay_ms: i64,
    /// Audio-to-video offset in milliseconds: positive plays the sound later.
    #[serde(default)]
    pub audio_delay_ms: i64,
    pub tracks: Vec<Track>,
    pub title: Option<String>,
    pub error: Option<String>,
    /// Network read speed in bytes per second (0 when idle or unknown).
    #[serde(default)]
    pub net_bytes_per_sec: i64,
    /// Media buffered ahead of the playhead, in milliseconds.
    #[serde(default)]
    pub buffered_ms: i64,
    /// Connected BitTorrent peers when playing a torrent; `None` for non-torrent streams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm_peers: Option<u32>,
    /// Total BitTorrent peers discovered for the active torrent; `None` for non-torrent streams.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarm_seen_peers: Option<u32>,
    /// Container-native chapters, sanitized and bounded to [`MAX_CHAPTERS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chapters: Vec<Chapter>,
}

impl Default for PlayerSnapshot {
    /// A player that has not played anything yet: idle, and at full volume rather than silent.
    fn default() -> Self {
        Self {
            state: PlaybackState::default(),
            position_ms: 0,
            duration_ms: 0,
            volume: 100.0,
            muted: false,
            subtitle_delay_ms: 0,
            audio_delay_ms: 0,
            tracks: Vec::new(),
            title: None,
            error: None,
            net_bytes_per_sec: 0,
            buffered_ms: 0,
            swarm_peers: None,
            swarm_seen_peers: None,
            chapters: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PlayerEvent {
    #[serde(rename_all = "camelCase")]
    StateChanged { state: PlaybackState },
    #[serde(rename_all = "camelCase")]
    Position { position_ms: i64, duration_ms: i64 },
    #[serde(rename_all = "camelCase")]
    TracksChanged { tracks: Vec<Track> },
    #[serde(rename_all = "camelCase")]
    ChaptersChanged { chapters: Vec<Chapter> },
    #[serde(rename_all = "camelCase")]
    VolumeChanged { volume: f64, muted: bool },
    #[serde(rename_all = "camelCase")]
    SubtitleDelayChanged { delay_ms: i64 },
    #[serde(rename_all = "camelCase")]
    AudioDelayChanged { delay_ms: i64 },
    /// Download speed and read-ahead buffer, about once a second while playing.
    #[serde(rename_all = "camelCase")]
    NetStats { bytes_per_sec: i64, buffered_ms: i64 },
    /// Live BitTorrent swarm peer count and download speed, about once a second while a torrent plays.
    #[serde(rename_all = "camelCase")]
    SwarmStats { connected_peers: u32, seen_peers: u32, bytes_per_sec: i64 },
    #[serde(rename_all = "camelCase")]
    Error { message: String },
    /// The user closed the player window.
    Closed,
}

/// Takes a player's events, each with the `MediaSource::session` it is about, so one that arrives late (the last
/// position of the previous title, say) isn't taken for the current one's. 0 before anything was prepared.
pub type EventSink = Arc<dyn Fn(u64, PlayerEvent) + Send + Sync>;

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("the player engine is not available: {0}")]
    Unavailable(String),
    #[error("nothing is playing")]
    NotPlaying,
    #[error("player command failed: {0}")]
    Command(String),
}

/// Implemented once per platform.
pub trait Player: Send + Sync {
    fn prepare(&self, source: MediaSource) -> Result<(), PlayerError>;
    fn play(&self) -> Result<(), PlayerError>;
    fn pause(&self) -> Result<(), PlayerError>;
    fn seek(&self, position_ms: i64) -> Result<(), PlayerError>;
    fn select_audio_track(&self, track_id: i64) -> Result<(), PlayerError>;
    /// `None` turns subtitles off.
    fn select_subtitle_track(&self, track_id: Option<i64>) -> Result<(), PlayerError>;
    fn set_subtitle_delay(&self, delay_ms: i64) -> Result<(), PlayerError>;
    fn set_volume(&self, volume: f64) -> Result<(), PlayerError>;
    fn set_muted(&self, muted: bool) -> Result<(), PlayerError>;
    /// Load a subtitle file from disk and select it. Players without support say so.
    fn add_subtitle_file(&self, _path: &std::path::Path) -> Result<(), PlayerError> {
        Err(PlayerError::Command("this player can't load subtitle files".into()))
    }
    /// Whether `add_subtitle` works. If so the video starts right away and its subtitles follow; if not, they have to be
    /// known before `prepare`.
    fn adds_subtitles_while_playing(&self) -> bool {
        false
    }
    /// Add a subtitle track to the playback in progress, even one that is still opening.
    fn add_subtitle(&self, _subtitle: SubtitleFile) -> Result<(), PlayerError> {
        Err(PlayerError::Command("this player can't add subtitles while playing".into()))
    }
    /// Shift the sound against the picture (milliseconds; positive is later). Players without support say so.
    fn set_audio_delay(&self, _delay_ms: i64) -> Result<(), PlayerError> {
        Err(PlayerError::Command("this player can't change the audio delay".into()))
    }
    /// Change tone-mapping, deinterlacing and scaling quality, for the playback in progress. (The decoder, renderer and
    /// graphics API can only be chosen when a video starts.)
    fn set_video_tuning(&self, _video: VideoTuning) -> Result<(), PlayerError> {
        Ok(())
    }
    /// Change downmix, volume processing and output device, for the playback in progress.
    fn set_audio_tuning(&self, _audio: AudioTuning) -> Result<(), PlayerError> {
        Ok(())
    }
    /// The audio outputs available, for the settings screen. Empty when the player can't list them.
    fn audio_devices(&self) -> Vec<AudioDevice> {
        Vec::new()
    }
    /// Change how subtitles look, for the playback in progress.
    fn set_subtitle_style(&self, _style: SubtitleStyle) -> Result<(), PlayerError> {
        Ok(())
    }
    fn stop(&self) -> Result<(), PlayerError>;
    fn snapshot(&self) -> PlayerSnapshot;
    /// Decoder, codec, resolution, bitrate and dropped frames. `None` when the player can't say.
    fn stats(&self) -> Option<PlaybackStats> {
        None
    }
    /// The engine and its version, even when nothing is playing.
    fn engine_info(&self) -> String {
        String::new()
    }
}

// ───────────────────────────── progress policy ─────────────────────────────

/// Decides when position updates are worth persisting, so the player never
/// waits on storage and the database isn't written every frame.
#[derive(Debug)]
pub struct ProgressThrottle {
    interval: Duration,
    /// When and where the last save happened; `None` before the first one.
    last_saved: Option<(Instant, i64)>,
}

impl ProgressThrottle {
    pub fn new(interval: Duration) -> Self {
        Self { interval, last_saved: None }
    }

    /// Returns true when this update should be saved.
    pub fn on_position(&mut self, position_ms: i64, duration_ms: i64, now: Instant) -> bool {
        if duration_ms <= 0 || position_ms <= 0 {
            return false;
        }
        let (due, jumped) = match self.last_saved {
            None => (true, false),
            Some((t, prev_pos)) => (
                now.saturating_duration_since(t) >= self.interval,
                // A seek of more than the interval also counts as a meaningful change.
                u128::from(position_ms.abs_diff(prev_pos)) > self.interval.as_millis().saturating_mul(2),
            ),
        };
        if due || jumped {
            self.mark(position_ms, now);
            true
        } else {
            false
        }
    }

    /// Force a save on pause, stop, end or close.
    pub fn mark(&mut self, position_ms: i64, now: Instant) {
        self.last_saved = Some((now, position_ms));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn video_choices_ignore_spacing_and_case_and_the_throttle_survives_extreme_positions() {
        let v = VideoTuning { decoder: " D3D11VA ".into(), tone_mapping: "BT.2390".into(), quality: "HIGH".into(), ..Default::default() };
        let c = v.clamped();
        assert_eq!((c.decoder.as_str(), c.tone_mapping.as_str(), c.quality.as_str()), ("d3d11va", "bt.2390", "high"));
        assert_eq!(PlayerSnapshot::default().volume, 100.0);
        let mut t = ProgressThrottle::new(Duration::from_secs(10));
        let t0 = Instant::now();
        assert!(t.on_position(i64::MAX, i64::MAX, t0));
        assert!(!t.on_position(i64::MAX - 1, i64::MAX, t0 + Duration::from_secs(1)));
        assert!(t.on_position(1, i64::MAX, t0 + Duration::from_secs(2)), "a jump back far enough counts");
    }

    #[test]
    fn throttle_saves_on_interval_and_jumps() {
        let mut t = ProgressThrottle::new(Duration::from_secs(10));
        let t0 = Instant::now();
        assert!(!t.on_position(0, 100_000, t0), "position 0 is not progress");
        assert!(t.on_position(1_000, 100_000, t0));
        assert!(!t.on_position(2_000, 100_000, t0 + Duration::from_secs(1)));
        assert!(t.on_position(11_000, 100_000, t0 + Duration::from_secs(10)));
        assert!(t.on_position(70_000, 100_000, t0 + Duration::from_secs(11)), "seek forward");
    }

    #[test]
    fn tuning_defaults_match_the_old_hardcoded_values_and_clamp() {
        let d = PlayerTuning::default();
        assert_eq!((d.buffer.cache_mib, d.buffer.resume_after_secs, d.buffer.network_timeout_secs), (150, 4, 30));
        // A source from an older client has no `tuning` at all.
        let src: MediaSource = serde_json::from_str(
            r#"{"url":"u","headers":[],"title":"t","startMs":null,"subtitles":[],"audioLanguages":[],"subtitleLanguages":[]}"#,
        )
        .unwrap();
        assert_eq!(src.tuning, d);
        let wild = BufferTuning { cache_mib: 1_000_000, resume_after_secs: 999, network_timeout_secs: 0 }.clamped();
        assert_eq!((wild.cache_mib, wild.resume_after_secs, wild.network_timeout_secs), (2048, 30, 5));
        let sub =
            SubtitleStyle { size_percent: 1, position: 500, outline: 99, shadow: 99, background: true, ..Default::default() }.clamped();
        assert_eq!((sub.size_percent, sub.position, sub.outline, sub.shadow), (50, 100, 10, 10));
    }

    #[test]
    fn video_choices_come_from_fixed_lists() {
        let d = VideoTuning::default();
        assert_eq!(d.clamped(), d);
        let wild = VideoTuning {
            decoder: "auto-safe\nvo=null".into(),
            renderer: "gpu;--script=evil".into(),
            graphics_api: "metal".into(),
            tone_mapping: "".into(),
            deinterlace: true,
            hdr_output: true,
            quality: "ultra".into(),
        }
        .clamped();
        assert_eq!(
            (wild.decoder.as_str(), wild.renderer.as_str(), wild.graphics_api.as_str(), wild.quality.as_str()),
            ("auto-safe", "auto", "auto", "balanced")
        );
        assert!(wild.deinterlace && wild.hdr_output && wild.tone_mapping == "auto");
        let ok = VideoTuning {
            decoder: "d3d11va".into(),
            renderer: "gpu".into(),
            graphics_api: "vulkan".into(),
            tone_mapping: "bt.2390".into(),
            deinterlace: false,
            hdr_output: false,
            quality: "high".into(),
        };
        assert_eq!(ok.clamped(), ok);
        // A source from before video settings existed still parses, with defaults.
        let src: MediaSource = serde_json::from_str(
            r#"{"url":"u","headers":[],"title":"t","startMs":null,"subtitles":[],"audioLanguages":[],"subtitleLanguages":[],"tuning":{}}"#,
        )
        .unwrap();
        assert_eq!(src.tuning.video, d);
    }

    #[test]
    fn audio_passthrough_and_capabilities_defaults_and_clamping() {
        assert_eq!(AudioPassthrough::Off.spdif_value(), "");
        assert!(!AudioPassthrough::Off.is_active());
        assert_eq!(AudioPassthrough::Auto.spdif_value(), "ac3,eac3,dts");
        assert_eq!(AudioPassthrough::Ac3Eac3.spdif_value(), "ac3,eac3");
        assert_eq!(AudioPassthrough::AllHd.spdif_value(), "ac3,eac3,dts,dts-hd,truehd");
        assert!(AudioPassthrough::AllHd.requires_exclusive());
        assert!(!AudioPassthrough::Auto.requires_exclusive());
        assert!(!AudioPassthrough::Ac3Eac3.requires_exclusive());
        for mode in [AudioPassthrough::Auto, AudioPassthrough::Ac3Eac3, AudioPassthrough::AllHd] {
            assert!(mode.is_active());
            for codec in mode.spdif_value().split(',') {
                assert!(AudioPassthrough::ALLOWED_SPDIF_CODECS.contains(&codec), "unexpected codec {codec}");
            }
        }
        let d = AudioChainCapabilities::default();
        assert_eq!(d.max_channels, 2);
        assert!(!d.supports_hd_bitstream());
        assert_eq!(AudioChainCapabilities { max_channels: 0, ..d }.clamped().max_channels, 1);
        assert_eq!(AudioChainCapabilities { max_channels: 99, ..d }.clamped().max_channels, 16);
        assert!(AudioChainCapabilities { supports_truehd: true, ..d }.supports_hd_bitstream());
        assert!(!PlayerTuning::default().match_frame_rate);
    }

    #[test]
    fn audio_device_names_are_checked_and_old_sources_still_parse() {
        let a = |d: &str| AudioTuning { device: d.into(), ..Default::default() }.clamped().device;
        assert_eq!(a("  wasapi/{abc}  "), "wasapi/{abc}");
        assert_eq!(a("bad\nname"), "");
        assert_eq!(a(&"x".repeat(201)), "");
        let src: MediaSource = serde_json::from_str(r#"{"url":"u","headers":[],"title":"t","startMs":null,"subtitles":[],"audioLanguages":[],"subtitleLanguages":[],"tuning":{"buffer":{"cacheMib":300}}}"#).unwrap();
        assert_eq!(src.tuning.buffer.cache_mib, 300);
        assert_eq!(src.tuning.audio, AudioTuning::default(), "a source from before audio settings existed");
        assert_eq!(
            serde_json::to_string(&PlayerEvent::AudioDelayChanged { delay_ms: 40 }).unwrap(),
            r#"{"type":"audioDelayChanged","delayMs":40}"#
        );
    }

    #[test]
    fn subtitle_font_and_color_are_checked_before_they_reach_the_player() {
        let style = |font: &str, color: &str| SubtitleStyle { font: font.into(), color: color.into(), ..Default::default() }.clamped();
        assert_eq!(style("  Segoe UI ", "#ffd400").font, "Segoe UI");
        assert_eq!(style("Segoe UI", "#ffd400").color, "#FFD400");
        assert_eq!(style("Arial\nsub-file=x", "").font, "", "no line breaks or odd characters in a font name");
        assert_eq!(style("a;b=c", "").font, "");
        assert_eq!(style(&"x".repeat(65), "").font, "");
        for bad in ["", "red", "#12345", "#GGGGGG", "#1234567", "FFFFFF"] {
            assert_eq!(style("", bad).color, "#FFFFFF", "{bad}");
        }
    }

    #[test]
    fn events_serialize_for_the_ui() {
        let e = PlayerEvent::Position { position_ms: 5, duration_ms: 10 };
        assert_eq!(serde_json::to_string(&e).unwrap(), r#"{"type":"position","positionMs":5,"durationMs":10}"#);
        let n = PlayerEvent::NetStats { bytes_per_sec: 1_250_000, buffered_ms: 8_000 };
        assert_eq!(serde_json::to_string(&n).unwrap(), r#"{"type":"netStats","bytesPerSec":1250000,"bufferedMs":8000}"#);
    }

    #[test]
    fn chapters_sanitize_cap_and_classify_deterministically() {
        let raw = vec![
            Chapter { title: Some("  Previously\non\x07 Show  ".into()), start_ms: 0, end_ms: 0, kind: ChapterKind::Normal },
            Chapter { title: Some("OP - Theme".into()), start_ms: 30_000, end_ms: 0, kind: ChapterKind::Normal },
            Chapter { title: Some("Stop and Hope".into()), start_ms: 120_000, end_ms: 0, kind: ChapterKind::Intro },
            Chapter { title: Some("Act One".into()), start_ms: 200_000, end_ms: 0, kind: ChapterKind::Normal },
            Chapter { title: Some("End Credits".into()), start_ms: 1_300_000, end_ms: 0, kind: ChapterKind::Normal },
            Chapter { title: Some("Next Episode Preview".into()), start_ms: 1_400_000, end_ms: 0, kind: ChapterKind::Normal },
            Chapter { title: Some("Negative Start".into()), start_ms: -5, end_ms: 10_000, kind: ChapterKind::Normal },
        ];
        let out = normalize_chapters(raw, 1_450_000);
        assert_eq!(out.len(), 6, "negative start dropped");
        assert_eq!(out[0].title.as_deref(), Some("Previously on Show"));
        assert_eq!(out[0].kind, ChapterKind::Recap);
        assert_eq!(out[0].end_ms, 30_000);
        assert_eq!(out[1].kind, ChapterKind::Intro);
        assert_eq!(out[1].end_ms, 120_000);
        assert_eq!(out[2].kind, ChapterKind::Normal, "substring 'op' inside 'Stop'/'Hope' must not trigger Intro");
        assert_eq!(out[3].kind, ChapterKind::Normal);
        assert_eq!(out[4].kind, ChapterKind::Credits);
        assert_eq!(out[5].kind, ChapterKind::Preview);
        assert_eq!(out[5].end_ms, 1_450_000);

        // Intro shorter than 25s or longer than 180s stays Normal.
        assert_eq!(classify_chapter(Some("Intro"), 0, 20_000, 1_200_000), ChapterKind::Normal);
        assert_eq!(classify_chapter(Some("Intro"), 0, 200_000, 1_200_000), ChapterKind::Normal);
        assert_eq!(classify_chapter(Some("Intro"), 0, 90_000, 1_200_000), ChapterKind::Intro);

        // Credits early in media stays Normal.
        assert_eq!(classify_chapter(Some("Credits"), 10_000, 60_000, 1_200_000), ChapterKind::Normal);
        // Credits without duration stays Normal.
        assert_eq!(classify_chapter(Some("Credits"), 1_000_000, 1_120_000, 0), ChapterKind::Normal);

        // Capped to MAX_CHAPTERS.
        let many: Vec<Chapter> = (0..(MAX_CHAPTERS + 20))
            .map(|i| Chapter { title: Some(format!("Ch {i}")), start_ms: i as i64 * 10_000, end_ms: 0, kind: ChapterKind::Normal })
            .collect();
        assert_eq!(normalize_chapters(many, 5_000_000).len(), MAX_CHAPTERS);

        // Serialization check.
        let ev = PlayerEvent::ChaptersChanged { chapters: vec![out[1].clone()] };
        let j = serde_json::to_string(&ev).unwrap();
        assert!(j.contains(r#""type":"chaptersChanged""#) && j.contains(r#""kind":"intro""#));
    }

    #[test]
    fn desktop_mpv_options_enforce_tls_verify_and_exclude_httpproxy() {
        let src = MediaSource {
            url: "https://cdn.example/video.mp4".into(),
            headers: vec![],
            title: "Test".into(),
            start_ms: None,
            subtitles: vec![],
            audio_languages: vec![],
            subtitle_languages: vec![],
            tuning: PlayerTuning::default(),
            dolby_vision: false,
            session: 1,
        };
        let opts =
            mpv_options(&MpvTarget::Desktop { headless: true, embed_window: None, own_surface: false, hardware_decoding: false }, &src);
        assert!(opts.iter().any(|(k, v)| k == "tls-verify" && v == "yes"), "desktop mpv must set tls-verify=yes");
        for (k, v) in &opts {
            if k == "stream-lavf-o" || k == "demuxer-lavf-o" {
                assert!(!v.contains("httpproxy"), "{k} must not allow httpproxy: {v}");
            }
        }
    }
}
