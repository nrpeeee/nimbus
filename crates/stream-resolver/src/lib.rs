//! Turns the streams every provider returned into one ranked list.
//!
//! Ranking is deterministic and explainable: each stream carries the reasons
//! behind its score so the UI can show them. A higher resolution label is not
//! treated as automatically better; distance from the user's preferred
//! resolution is what counts.

use nimbus_domain::{StreamDescriptor, StreamSource};
use nimbus_playback::AudioChainCapabilities;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Resolution {
    #[serde(rename = "480p")]
    Sd,
    #[serde(rename = "720p")]
    Hd,
    #[serde(rename = "1080p")]
    FullHd,
    #[serde(rename = "2160p")]
    Uhd,
}

impl Resolution {
    fn rank(self) -> i32 {
        self as i32
    }
    pub fn label(self) -> &'static str {
        match self {
            Resolution::Sd => "480p",
            Resolution::Hd => "720p",
            Resolution::FullHd => "1080p",
            Resolution::Uhd => "4K",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceKind {
    Cam,
    Web,
    BluRay,
    Remux,
}

/// Space kept free on the device when streaming a torrent (matches `nimbus-torrent`'s 1 GiB reserve).
pub const TORRENT_DISK_RESERVE_BYTES: u64 = 1 << 30;
/// Minimum ring-buffer cache budget supported when streaming large torrents on small disks (512 MiB).
pub const TORRENT_MIN_CACHE_BUDGET_BYTES: u64 = 512 * 1024 * 1024;
/// Default auto ring-buffer cache budget on tight disks (1536 MiB / 1.5 GiB).
pub const TORRENT_DEFAULT_AUTO_CACHE_BUDGET_BYTES: u64 = 1536 * 1024 * 1024;

/// Default ranking boost applied to streams served from a personal or local-network media server.
pub const DEFAULT_PERSONAL_SERVER_BOOST: i32 = 30;

fn default_personal_server_boost() -> i32 {
    DEFAULT_PERSONAL_SERVER_BOOST
}

/// Whether an HTTP stream is already cached by a provider/debrid service for instant playback,
/// or is a placeholder that triggers a remote download first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CacheStatus {
    Cached,
    Uncached,
}

/// What can be inferred from a stream's labels.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityInfo {
    pub resolution: Option<Resolution>,
    pub hdr: bool,
    pub dolby_vision: bool,
    pub codec: Option<String>,
    pub source: Option<SourceKind>,
    pub audio: Option<String>,
    pub size_bytes: Option<u64>,
    pub languages: Vec<String>,
    pub multi_audio: bool,
    pub seeders: Option<u32>,
    pub cache_status: Option<CacheStatus>,
}

/// A video codec the user would rather get when sources offer a choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodecPreference {
    Av1,
    Hevc,
    H264,
}

impl CodecPreference {
    /// The label `parse_quality` gives this codec.
    pub fn label(self) -> &'static str {
        match self {
            Self::Av1 => "AV1",
            Self::Hevc => "HEVC",
            Self::H264 => "H.264",
        }
    }
}

/// A codec that has run badly on this device before (software decoding, many dropped frames), and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CodecTrouble {
    /// A label as `parse_quality` gives it: `AV1`, `HEVC` or `H.264`.
    pub codec: String,
    pub reason: String,
}

/// Whether to favour HDR or SDR pictures. HDR on a screen that can't show it looks washed out,
/// so "SDR" is a real choice and not just the absence of "HDR".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum HdrPreference {
    #[default]
    Any,
    Hdr,
    Sdr,
}

/// Which sound to favour when sources offer a choice. Surround on a stereo setup only costs bandwidth, and Atmos needs
/// a receiver or TV that decodes it, so stereo is a real choice too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AudioFormatPreference {
    #[default]
    Any,
    Atmos,
    Surround,
    Stereo,
}

/// What the player on this platform can open.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlayerCapabilities {
    pub http: bool,
    pub torrent: bool,
    pub youtube: bool,
}

impl Default for PlayerCapabilities {
    fn default() -> Self {
        Self { http: true, torrent: false, youtube: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankingPreferences {
    /// `None` means no preference.
    pub resolution: Option<Resolution>,
    /// ISO 639-1 codes in order of preference, e.g. `["en"]`.
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub capabilities: PlayerCapabilities,
    /// Download speed sources have recently delivered, in Mbit/s (learned from playback; it reflects the
    /// servers as much as the connection).
    #[serde(default)]
    pub connection_mbps: Option<f64>,
    /// Runtime of what is being played; with a source's file size it gives the bitrate it needs.
    #[serde(default)]
    pub runtime_minutes: Option<u32>,
    /// Favour this codec when sources offer a choice.
    #[serde(default)]
    pub codec: Option<CodecPreference>,
    #[serde(default)]
    pub hdr: HdrPreference,
    #[serde(default)]
    pub audio_format: AudioFormatPreference,
    /// Rank sources that need more than this (Mbit/s, estimated from file size and runtime) far down.
    #[serde(default)]
    pub max_bitrate_mbps: Option<f64>,
    /// Codecs that have struggled on this device: sources using them rank lower, with the reason shown.
    #[serde(default)]
    pub avoid_codecs: Vec<CodecTrouble>,
    /// Free bytes in the device's torrent cache directory. Torrent sources are checked against
    /// `torrent_cache_budget_bytes` (or Auto bounded ring storage) plus [`TORRENT_DISK_RESERVE_BYTES`].
    #[serde(default)]
    pub free_disk_bytes: Option<u64>,
    /// Optional torrent cache budget in bytes. `None` = Auto (bounded ring buffer when tight),
    /// `Some(0)` = Full file required, `Some(b)` = bounded ring buffer of `b` bytes (floored at 512 MiB).
    #[serde(default)]
    pub torrent_cache_budget_bytes: Option<u64>,
    /// Hardware audio sink capabilities reported by the platform shell. Used when `audio_format` is `Any`.
    #[serde(default)]
    pub audio_capabilities: Option<AudioChainCapabilities>,
    /// Provider IDs belonging to personal or local-network media servers (`ProviderTrust::Personal` / `Local`).
    #[serde(default)]
    pub personal_provider_ids: Vec<String>,
    /// Score boost given to streams from `personal_provider_ids` (defaults to `+30`).
    #[serde(default = "default_personal_server_boost")]
    pub personal_server_boost: i32,
}

/// Average bitrate in Mbit/s of a file of `size_bytes` that plays for `runtime_minutes`.
pub fn estimated_mbps(size_bytes: u64, runtime_minutes: u32) -> f64 {
    size_bytes as f64 * 8.0 / (f64::from(runtime_minutes.max(1)) * 60.0) / 1_000_000.0
}

fn torrent_fits_disk(file_size: u64, free: u64, budget: Option<u64>) -> bool {
    let reserve = TORRENT_DISK_RESERVE_BYTES;
    match budget {
        // Explicitly disabled ring storage: full file must fit with 1 GiB reserve.
        Some(0) => file_size.saturating_add(reserve) <= free,
        // Explicit ring budget: effective footprint is min(file_size, budget) + 1 GiB reserve.
        Some(b) => file_size.min(b.max(TORRENT_MIN_CACHE_BUDGET_BYTES)).saturating_add(reserve) <= free,
        // Auto: playable when either the full file fits or the minimum ring buffer fits with 1 GiB spare.
        None => file_size.saturating_add(reserve) <= free || free >= TORRENT_MIN_CACHE_BUDGET_BYTES.saturating_add(reserve),
    }
}

impl Default for RankingPreferences {
    fn default() -> Self {
        Self {
            resolution: Some(Resolution::FullHd),
            audio_languages: vec!["en".into()],
            subtitle_languages: vec![],
            capabilities: PlayerCapabilities::default(),
            connection_mbps: None,
            runtime_minutes: None,
            codec: None,
            hdr: HdrPreference::Any,
            audio_format: AudioFormatPreference::Any,
            max_bitrate_mbps: None,
            avoid_codecs: Vec::new(),
            free_disk_bytes: None,
            torrent_cache_budget_bytes: None,
            audio_capabilities: None,
            personal_provider_ids: Vec::new(),
            personal_server_boost: DEFAULT_PERSONAL_SERVER_BOOST,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RankedStream {
    /// Stable id derived from provider and source; the UI refers to streams by
    /// this id, never by URL.
    pub id: String,
    pub stream: StreamDescriptor,
    pub playable: bool,
    pub unsupported_reason: Option<String>,
    pub quality: QualityInfo,
    pub score: i32,
    pub reasons: Vec<String>,
}

// ───────────────────────────── parsing ─────────────────────────────

macro_rules! re {
    ($name:ident, $pat:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pat).expect("static regex"));
    };
}

re!(RE_2160, r"(?i)\b(2160p|4k|uhd)\b");
re!(RE_1080, r"(?i)\b(1080p|1080i|fhd)\b");
re!(RE_720, r"(?i)\b(720p|hd ?rip)\b");
re!(RE_480, r"(?i)\b(480p|576p|360p|sd)\b");
re!(RE_HDR, r"(?i)\b(hdr10\+?|hdr)\b");
re!(RE_DV, r"(?i)\b(dv|dovi|dolby[ ._]?vision)\b");
re!(RE_HEVC, r"(?i)\b(x265|h\.?265|hevc)\b");
re!(RE_AVC, r"(?i)\b(x264|h\.?264|avc)\b");
re!(RE_AV1, r"(?i)\bav1\b");
re!(RE_CAM, r"(?i)\b(cam|camrip|hdcam|ts|telesync|hdts|tc|telecine)\b");
re!(RE_REMUX, r"(?i)\bremux\b");
// The `.ts` of an MPEG transport stream file, which isn't the `TS` (telesync) of a cinema recording.
re!(RE_TS_FILE, r"(?i)\.(?:m2)?ts(\s|$)");
re!(RE_BLURAY, r"(?i)\b(blu[- ]?ray|bdrip|brrip|bd)\b");
re!(RE_WEB, r"(?i)\b(web[- ]?dl|web[- ]?rip|web)\b");
re!(RE_ATMOS, r"(?i)\batmos\b");
re!(RE_TRUEHD, r"(?i)\btrue[ ._-]?hd\b");
re!(RE_DTS_HD, r"(?i)\bdts[ ._:-]?(?:hd|x)\b");
re!(RE_EAC3, r"(?i)(?:\be[ ._-]?ac[ ._-]?3|\bddp|\bdd\+)");
re!(RE_AC3, r"(?i)(?:\bac[ ._-]?3|\bdd(?:[^a-z+]|$))");
re!(RE_AAC, r"(?i)\b(?:aac|opus|mp3)\b");
// The channel count often follows the codec with nothing between them (`DDP5.1`, `AAC2.0`).
re!(RE_71, r"(?i)(?:\b|[a-z])7\.1\b");
re!(RE_51, r"(?i)(?:\b|[a-z])5\.1\b");
re!(RE_STEREO, r"(?i)\bstereo\b|\b(?:aac|ddp?|e-?ac-?3|ac-?3|dts|flac|opus|l?pcm)[ .]?2\.0\b");
re!(RE_SIZE, r"(?i)\b(\d{1,4}(?:[.,]\d{1,2})?)\s?(GB|GiB|MB|MiB)\b");
re!(RE_MULTI, r"(?i)\b(multi|dual[ ._-]?audio)\b");
re!(RE_UNCACHED, r"(?i)\[\s*(?:rd|ad|pm|tb|dl|ed|oc|pk|st)\s*(?:download|uncached)\s*\]|\[\s*(?:uncached|download(?:\s+to\s+\w+)?)\s*\]|⏳");
re!(RE_CACHED, r"(?i)\[\s*(?:rd|ad|pm|tb|dl|ed|oc|pk|st)\s*\+\s*\]|\[\s*(?:cached|instant)\s*\]|\binstant(?:ly)?\s+cached\b|⚡");
re!(RE_SEEDERS_EMOJI, r"(?:👤|👥|🌱)\s*(\d{1,6}(?:,\d{3})*)");
re!(RE_SEEDERS_WORD, r"(?i)\b(?:seeders?|seeds)\s*[:=-]?\s*(\d{1,6}(?:,\d{3})*)");
re!(RE_SEEDERS_COMPACT, r"(?i)(?:\[\s*|\b)s\s*:\s*(\d{1,6}(?:,\d{3})*)\s*(?:[/|·,-]?\s*(?:l|p|leech(?:ers?)?)\s*:\s*\d+|\])");

fn parse_seeders(text: &str) -> Option<u32> {
    [&*RE_SEEDERS_EMOJI, &*RE_SEEDERS_WORD, &*RE_SEEDERS_COMPACT]
        .into_iter()
        .find_map(|re| re.captures(text).and_then(|c| c[1].replace(',', "").parse::<u32>().ok()))
}

/// Language words and flags → ISO 639-1.
const LANGUAGES: &[(&str, &[&str])] = &[
    ("en", &["eng", "english", "🇬🇧", "🇺🇸"]),
    ("es", &["spa", "spanish", "esp", "español", "🇪🇸", "🇲🇽"]),
    ("fr", &["fre", "fra", "french", "vf", "vff", "🇫🇷"]),
    ("de", &["ger", "deu", "german", "🇩🇪"]),
    ("it", &["ita", "italian", "🇮🇹"]),
    ("pt", &["por", "portuguese", "🇵🇹", "🇧🇷"]),
    ("ru", &["rus", "russian", "🇷🇺"]),
    ("ja", &["jpn", "japanese", "🇯🇵"]),
    ("ko", &["kor", "korean", "🇰🇷"]),
    ("hi", &["hin", "hindi", "🇮🇳"]),
];

/// Normalize a language tag or name (`"pt-BR"`, `"POR"`, `"Portuguese"`, `"en_US"`) to its lowercase ISO 639-1 code.
/// Anything not in [`LANGUAGES`] keeps its lowercase base subtag.
fn normalize_iso1(code: &str) -> String {
    let lower = code.trim().to_ascii_lowercase();
    let base = lower.split(['-', '_']).next().unwrap_or("");
    match LANGUAGES.iter().find(|(c, words)| *c == base || words.contains(&base) || words.contains(&lower.as_str())) {
        Some((iso1, _)) => (*iso1).to_owned(),
        None => base.to_owned(),
    }
}

/// A codec as `parse_quality` labels it (`AV1`, `HEVC`, `H.264`), from any common spelling (`x265`, `h264`, `hevc`).
fn normalize_codec_label(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "av1" => Some("AV1"),
        "hevc" | "h265" | "h.265" | "x265" => Some("HEVC"),
        "h264" | "h.264" | "avc" | "x264" => Some("H.264"),
        _ => None,
    }
}

fn detect_languages(text: &str) -> Vec<String> {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let mut out = Vec::new();
    for (code, needles) in LANGUAGES {
        let hit = needles.iter().any(|n| if n.is_ascii() { words.contains(n) } else { text.contains(n) });
        if hit {
            out.push((*code).to_owned());
        }
    }
    out
}

pub fn parse_quality(s: &StreamDescriptor) -> QualityInfo {
    // Release names often use `_` as a separator (`WEB_DL`, `Movie_1080p_WEB`), but `_` is a word character to `\b`,
    // so none of the patterns below would see a boundary there.
    let text = [s.name.as_deref(), s.description.as_deref(), s.filename.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('_', " ");
    let resolution = if RE_2160.is_match(&text) {
        Some(Resolution::Uhd)
    } else if RE_1080.is_match(&text) {
        Some(Resolution::FullHd)
    } else if RE_720.is_match(&text) {
        Some(Resolution::Hd)
    } else if RE_480.is_match(&text) {
        Some(Resolution::Sd)
    } else {
        None
    };
    let codec = if RE_AV1.is_match(&text) {
        Some("AV1")
    } else if RE_HEVC.is_match(&text) {
        Some("HEVC")
    } else if RE_AVC.is_match(&text) {
        Some("H.264")
    } else {
        None
    };
    let source = if RE_CAM.is_match(&RE_TS_FILE.replace_all(&text, "$1")) {
        Some(SourceKind::Cam)
    } else if RE_REMUX.is_match(&text) {
        Some(SourceKind::Remux)
    } else if RE_BLURAY.is_match(&text) {
        Some(SourceKind::BluRay)
    } else if RE_WEB.is_match(&text) {
        Some(SourceKind::Web)
    } else {
        None
    };
    // Without the file size: `5.1 GB` is not a channel count.
    let sound = RE_SIZE.replace_all(&text, " ");
    let audio = if RE_ATMOS.is_match(&sound) {
        Some("Atmos")
    } else if RE_71.is_match(&sound) {
        Some("7.1")
    } else if RE_51.is_match(&sound) {
        Some("5.1")
    } else if RE_STEREO.is_match(&sound) {
        Some("Stereo")
    } else {
        None
    };
    // A provider that doesn't know the size often sends 0; that means "unknown", so fall back to the label.
    let size_bytes = s.size_bytes.filter(|&b| b > 0).or_else(|| {
        let c = RE_SIZE.captures(&text)?;
        let n: f64 = c[1].replace(',', ".").parse().ok()?;
        let mul = if c[2].to_ascii_uppercase().starts_with('G') { 1_073_741_824.0 } else { 1_048_576.0 };
        let bytes = (n * mul) as u64;
        (bytes > 0).then_some(bytes)
    });
    let raw_text = [s.name.as_deref(), s.description.as_deref(), s.filename.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ");
    let cache_status = if matches!(s.source, StreamSource::Url { .. }) {
        // Check uncached markers before cached ones so an addon's branding `⚡` never masks `[RD download]` / `⏳`.
        if RE_UNCACHED.is_match(&raw_text) {
            Some(CacheStatus::Uncached)
        } else if RE_CACHED.is_match(&raw_text) {
            Some(CacheStatus::Cached)
        } else {
            None
        }
    } else {
        None
    };
    let seeders = parse_seeders(&raw_text);
    QualityInfo {
        resolution,
        hdr: RE_HDR.is_match(&text),
        dolby_vision: RE_DV.is_match(&text),
        codec: codec.map(str::to_owned),
        source,
        audio: audio.map(str::to_owned),
        size_bytes,
        languages: detect_languages(&text),
        multi_audio: RE_MULTI.is_match(&text),
        seeders,
        cache_status,
    }
}

// ───────────────────────────── ranking ─────────────────────────────

/// FNV-1a; stable across runs and platforms, unlike `DefaultHasher`.
fn fnv1a(parts: &[&str]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for p in parts {
        for b in p.bytes().chain(std::iter::once(0xff)) {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    h
}

pub fn stream_id(s: &StreamDescriptor) -> String {
    let src = match &s.source {
        StreamSource::Url { url } => format!("u:{url}"),
        StreamSource::Torrent { info_hash, file_idx, .. } => {
            // Hex case varies between providers; the same torrent must get the same id.
            format!("t:{}:{}", info_hash.trim().to_ascii_lowercase(), file_idx.map(|i| i.to_string()).unwrap_or_default())
        }
        StreamSource::YouTube { id } => format!("y:{id}"),
        StreamSource::External { url } => format!("e:{url}"),
    };
    format!("{:016x}", fnv1a(&[&s.provider_id, &src]))
}

fn unsupported_reason(s: &StreamDescriptor, caps: &PlayerCapabilities) -> Option<String> {
    match &s.source {
        StreamSource::Url { .. } if caps.http => None,
        StreamSource::Url { .. } => Some("This player can't open HTTP streams".into()),
        StreamSource::Torrent { .. } if caps.torrent => None,
        StreamSource::Torrent { .. } => Some("Torrent streams aren't supported".into()),
        StreamSource::YouTube { .. } if caps.youtube => None,
        StreamSource::YouTube { .. } => Some("YouTube streams aren't supported".into()),
        StreamSource::External { .. } => Some("Opens in your browser".into()),
    }
}

fn resolution_score(q: Option<Resolution>, pref: Option<Resolution>, reasons: &mut Vec<String>) -> i32 {
    match (q, pref) {
        (None, _) => {
            reasons.push("Resolution unknown".into());
            15
        }
        (Some(r), None) => match r {
            Resolution::Uhd => 40,
            Resolution::FullHd => 36,
            Resolution::Hd => 25,
            Resolution::Sd => 10,
        },
        (Some(r), Some(p)) => {
            let d = r.rank() - p.rank();
            match d {
                0 => {
                    reasons.push(format!("Matches your preferred {}", p.label()));
                    50
                }
                1 => {
                    reasons.push(format!("{} is above your preferred {} (larger download)", r.label(), p.label()));
                    34
                }
                -1 => {
                    reasons.push(format!("{} is below your preferred {}", r.label(), p.label()));
                    30
                }
                d if d > 1 => {
                    reasons.push(format!("{} is well above your preferred {} (much larger download)", r.label(), p.label()));
                    20
                }
                _ => {
                    reasons.push(format!("{} is well below your preferred {}", r.label(), p.label()));
                    8
                }
            }
        }
    }
}

/// `have` is the label `parse_quality` gives. Many sources don't say, and those are left where they are.
fn audio_format_score(have: Option<&str>, want: AudioFormatPreference, reasons: &mut Vec<String>) -> i32 {
    let Some(have) = have else { return 0 };
    let surround = have != "Stereo";
    match want {
        AudioFormatPreference::Any => 0,
        AudioFormatPreference::Atmos if have == "Atmos" => {
            reasons.push("Atmos sound, as you prefer".into());
            12
        }
        // The next best thing for someone who asked for Atmos.
        AudioFormatPreference::Atmos if surround => {
            reasons.push(format!("{have} surround, but not Atmos"));
            4
        }
        AudioFormatPreference::Surround if surround => {
            reasons.push(format!("Surround sound ({have}), as you prefer"));
            12
        }
        AudioFormatPreference::Atmos | AudioFormatPreference::Surround => {
            reasons.push("Stereo, but you prefer surround sound".into());
            -6
        }
        AudioFormatPreference::Stereo if surround => {
            reasons.push(format!("{have} sound, but you prefer stereo"));
            -6
        }
        AudioFormatPreference::Stereo => {
            reasons.push("Stereo sound, as you prefer".into());
            12
        }
    }
}

/// Detailed audio codec classification extracted from a stream's labels for sink-aware ranking.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct AudioCodecDetail {
    truehd: bool,
    dts_hd: bool,
    atmos: bool,
    eac3: bool,
    ac3: bool,
    aac_or_opus: bool,
}

fn parse_audio_detail(s: &StreamDescriptor) -> AudioCodecDetail {
    let text = [s.name.as_deref(), s.description.as_deref(), s.filename.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('_', " ");
    let sound = RE_SIZE.replace_all(&text, " ");
    AudioCodecDetail {
        truehd: RE_TRUEHD.is_match(&sound),
        dts_hd: RE_DTS_HD.is_match(&sound),
        atmos: RE_ATMOS.is_match(&sound),
        eac3: RE_EAC3.is_match(&sound),
        ac3: RE_AC3.is_match(&sound),
        aac_or_opus: RE_AAC.is_match(&sound),
    }
}

/// Score a stream against the connected audio sink's reported capabilities when `audio_format` is `Any`.
fn sink_audio_score(
    have: Option<&str>,
    detail: AudioCodecDetail,
    caps: AudioChainCapabilities,
    reasons: &mut Vec<String>,
) -> i32 {
    let caps = caps.clamped();
    let stereo_only = caps.max_channels <= 2 && !caps.supports_hd_bitstream();
    if detail.truehd {
        if caps.supports_truehd {
            if detail.atmos {
                reasons.push("TrueHD Atmos matches your audio receiver".into());
                return 14;
            }
            reasons.push("TrueHD lossless audio matches your audio receiver".into());
            return 12;
        }
        if stereo_only {
            reasons.push("TrueHD requires downmixing on your stereo output".into());
            return -16;
        }
        reasons.push("TrueHD isn't natively supported by your audio output".into());
        return -6;
    }
    if detail.dts_hd {
        if caps.supports_dts_hd {
            reasons.push("DTS-HD lossless audio matches your audio receiver".into());
            return 12;
        }
        if stereo_only {
            reasons.push("DTS-HD requires downmixing on your stereo output".into());
            return -16;
        }
        reasons.push("DTS-HD isn't natively supported by your audio output".into());
        return -6;
    }
    if detail.atmos {
        if caps.supports_eac3_atmos {
            reasons.push("Dolby Atmos (E-AC-3) matches your audio receiver".into());
            return 12;
        }
        if stereo_only {
            reasons.push("Dolby Atmos requires downmixing on your stereo output".into());
            return -8;
        }
        return 0;
    }
    if stereo_only {
        if have == Some("Stereo") {
            reasons.push("Stereo audio matches your 2-channel output".into());
            return 6;
        }
        if detail.aac_or_opus || detail.ac3 || detail.eac3 {
            reasons.push("Compatible audio (AC3/AAC) plays cleanly on your output".into());
            return 4;
        }
        if matches!(have, Some("7.1") | Some("5.1")) {
            reasons.push("Surround audio requires downmixing on your stereo output".into());
            return -4;
        }
        return 0;
    }
    match have {
        Some("7.1") if caps.max_channels >= 8 => {
            reasons.push("7.1 surround matches your audio receiver".into());
            6
        }
        Some("5.1") if caps.max_channels >= 6 => {
            reasons.push("5.1 surround matches your audio receiver".into());
            4
        }
        _ => 0,
    }
}

pub fn rank_streams(streams: Vec<StreamDescriptor>, prefs: &RankingPreferences) -> Vec<RankedStream> {
    // Preferences may arrive as `pt-BR`, `EN`, `por`, `Portuguese`; detected languages are lowercase ISO 639-1.
    let pref_audio: Vec<String> = prefs.audio_languages.iter().map(|l| normalize_iso1(l)).filter(|l| !l.is_empty()).collect();
    let pref_subs: Vec<String> = prefs.subtitle_languages.iter().map(|l| normalize_iso1(l)).filter(|l| !l.is_empty()).collect();
    let mut seen = std::collections::HashSet::new();
    let mut ranked: Vec<(usize, RankedStream)> = Vec::new();
    for (idx, s) in streams.into_iter().enumerate() {
        let id = stream_id(&s);
        if !seen.insert(id.clone()) {
            continue; // same source from the same provider listed twice
        }
        let quality = parse_quality(&s);
        let mut unsupported = unsupported_reason(&s, &prefs.capabilities);
        if unsupported.is_none()
            && matches!(s.source, StreamSource::Torrent { .. })
            && let (Some(size), Some(free)) = (quality.size_bytes, prefs.free_disk_bytes)
            && !torrent_fits_disk(size, free, prefs.torrent_cache_budget_bytes)
        {
            let gib = |b: u64| b as f64 / TORRENT_DISK_RESERVE_BYTES as f64;
            let needed = match prefs.torrent_cache_budget_bytes {
                Some(0) => size,
                Some(b) => size.min(b.max(TORRENT_MIN_CACHE_BUDGET_BYTES)),
                None => TORRENT_MIN_CACHE_BUDGET_BYTES,
            };
            unsupported = Some(format!(
                "There isn't enough free space for this torrent: it needs {:.1} GB, and {:.1} GB is free (Nimbus leaves 1.0 GB unused)",
                gib(needed),
                gib(free),
            ));
        }
        let mut reasons = Vec::new();
        let mut score = resolution_score(quality.resolution, prefs.resolution, &mut reasons);

        match quality.cache_status {
            Some(CacheStatus::Cached) => {
                score += 22;
                reasons.push("Cached by provider for instant playback".into());
            }
            Some(CacheStatus::Uncached) => {
                score -= 45;
                reasons.push("Not cached yet (triggers a remote download first)".into());
            }
            None => {}
        }
        if matches!(s.source, StreamSource::Torrent { .. }) {
            match quality.seeders {
                Some(0) => {
                    score -= 50;
                    reasons.push("No seeders reported (likely dead swarm)".into());
                }
                Some(n @ 1..=2) => {
                    score -= 30;
                    reasons.push(format!("Very few seeders ({n}): likely to stall"));
                }
                Some(n @ 3..=9) => {
                    score -= 12;
                    reasons.push(format!("Low seeder count ({n})"));
                }
                Some(n @ 10..=49) => {
                    score += 6;
                    reasons.push(format!("Healthy swarm ({n} seeders)"));
                }
                Some(n) => {
                    score += 14;
                    reasons.push(format!("Strong swarm ({n} seeders)"));
                }
                None => {}
            }
        } else if quality.cache_status == Some(CacheStatus::Uncached) && quality.seeders == Some(0) {
            score -= 20;
            reasons.push("No seeders reported for remote download".into());
        }

        match quality.source {
            Some(SourceKind::Cam) => {
                score -= 60;
                reasons.push("Cinema recording (CAM/TS): poor picture and sound".into());
            }
            Some(SourceKind::Remux) | Some(SourceKind::BluRay) => score += 5,
            Some(SourceKind::Web) => score += 3,
            None => {}
        }

        if let Some(pref) = pref_audio.iter().find(|l| quality.languages.contains(l)) {
            score += 20;
            reasons.push(format!("Audio in a preferred language ({pref})"));
        } else if quality.multi_audio {
            score += 10;
            reasons.push("Multiple audio tracks".into());
        } else if !quality.languages.is_empty() && !pref_audio.is_empty() {
            score -= 35;
            reasons.push(format!("Labeled for another language ({}), with none of yours", quality.languages.join(", ")));
        }

        if !pref_subs.is_empty() && s.subtitles.iter().any(|sub| pref_subs.iter().any(|l| lang_matches(&sub.lang, l))) {
            score += 5;
            reasons.push("Includes subtitles in a preferred language".into());
        }
        match (prefs.codec, quality.codec.as_deref()) {
            (Some(want), Some(have)) if have == want.label() => {
                score += 12;
                reasons.push(format!("Uses your preferred codec ({have})"));
            }
            (Some(want), Some(have)) => {
                score -= 6;
                reasons.push(format!("{have}, not your preferred {}", want.label()));
            }
            _ => {}
        }
        if let Some(bad) = quality
            .codec
            .as_deref()
            .and_then(|c| prefs.avoid_codecs.iter().find(|t| normalize_codec_label(&t.codec).unwrap_or(t.codec.trim()) == c))
        {
            score -= 25;
            reasons.push(format!("{} has run poorly on this device before ({})", bad.codec, bad.reason));
        }
        let is_hdr = quality.hdr || quality.dolby_vision;
        match prefs.hdr {
            HdrPreference::Any => {}
            HdrPreference::Hdr if is_hdr => {
                score += 15;
                reasons.push("HDR, as you prefer".into());
            }
            HdrPreference::Hdr => {
                score -= 8;
                reasons.push("Not labeled HDR".into());
            }
            HdrPreference::Sdr if is_hdr => {
                score -= 25;
                reasons.push("HDR, but you prefer SDR (HDR on a screen that can't show it looks washed out)".into());
            }
            HdrPreference::Sdr => {}
        }
        if prefs.audio_format == AudioFormatPreference::Any
            && let Some(caps) = prefs.audio_capabilities
        {
            score += sink_audio_score(quality.audio.as_deref(), parse_audio_detail(&s), caps, &mut reasons);
        } else {
            score += audio_format_score(quality.audio.as_deref(), prefs.audio_format, &mut reasons);
        }
        // A limit or speed that is zero, negative or NaN means "not measured", not "nothing is fast enough".
        let max_bitrate = prefs.max_bitrate_mbps.filter(|v| v.is_finite() && *v > 0.0);
        let connection = prefs.connection_mbps.filter(|v| v.is_finite() && *v > 0.0);
        if let (Some(limit), Some(mins), Some(size)) = (max_bitrate, prefs.runtime_minutes, quality.size_bytes) {
            let needed = estimated_mbps(size, mins);
            if needed > limit {
                score -= 50;
                reasons.push(format!("Needs about {needed:.0} Mbit/s, above your limit of {limit:.0}"));
            }
        }
        // A web source whose bitrate is above what this connection has managed will stall.
        if let (Some(mbps), Some(mins), Some(size), StreamSource::Url { .. }) =
            (connection, prefs.runtime_minutes, quality.size_bytes, &s.source)
        {
            let needed = estimated_mbps(size, mins);
            if needed > mbps * 1.5 {
                score -= 40;
                reasons
                    .push(format!("Needs about {needed:.0} Mbit/s, but downloads have recently run at about {mbps:.0}: likely to buffer"));
            } else if needed > mbps * 0.85 {
                score -= 20;
                reasons.push(format!("Needs about {needed:.0} Mbit/s, close to the roughly {mbps:.0} downloads have recently run at"));
            }
        }
        if prefs.personal_server_boost != 0 && prefs.personal_provider_ids.iter().any(|id| id == &s.provider_id) {
            score += prefs.personal_server_boost;
            reasons.push("On your personal media server (direct play)".into());
        }
        if s.expires {
            reasons.push("Link expires; it is fetched fresh each time and never saved".into());
        }
        if !s.headers.is_empty() {
            reasons.push("Provider requires extra request headers".into());
        }

        ranked.push((
            idx,
            RankedStream { id, playable: unsupported.is_none(), unsupported_reason: unsupported, quality, score, reasons, stream: s },
        ));
    }
    // Playable first, then score, then the order providers returned them.
    ranked.sort_by(|(ia, a), (ib, b)| b.playable.cmp(&a.playable).then(b.score.cmp(&a.score)).then(ia.cmp(ib)));
    ranked.into_iter().map(|(_, r)| r).collect()
}

/// `eng`/`en`/`English`/`en-US`/`en_US` all match `en`, `EN` or `en-US`.
pub fn lang_matches(provider_lang: &str, iso1: &str) -> bool {
    let target = normalize_iso1(iso1);
    if target.is_empty() {
        return false;
    }
    let p = provider_lang.trim().to_ascii_lowercase();
    let p_base = p.split(['-', '_']).next().unwrap_or("");
    if p_base == target {
        return true;
    }
    LANGUAGES.iter().find(|(c, _)| *c == target).is_some_and(|(_, words)| words.contains(&p.as_str()) || words.contains(&p_base))
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::SubtitleDescriptor;

    fn s(provider: &str, url: &str, name: &str, desc: &str) -> StreamDescriptor {
        StreamDescriptor {
            provider_id: provider.into(),
            provider_name: provider.into(),
            source: StreamSource::Url { url: url.into() },
            name: Some(name.into()),
            description: Some(desc.into()),
            filename: None,
            size_bytes: None,
            binge_group: None,
            headers: vec![],
            expires: false,
            subtitles: vec![],
        }
    }

    #[test]
    fn a_transport_stream_file_is_not_a_cinema_recording() {
        for file in ["Show.S01E01.1080p.ts", "Film.2024.m2ts"] {
            assert_eq!(parse_quality(&s("p", "https://a", "x", file)).source, None, "{file}");
        }
        for release in ["Film.2024.TS.x264", "Film 2024 TS", "Film.2024.HDTS.mkv"] {
            assert_eq!(parse_quality(&s("p", "https://a", "x", release)).source, Some(SourceKind::Cam), "{release}");
        }
    }

    #[test]
    fn quality_parsing() {
        let q = parse_quality(&s("p", "https://a", "P\n2160p", "Movie.2160p.WEB-DL.DV.HDR10.HEVC.Atmos.MULTI 14.2 GB 🇮🇹"));
        assert_eq!(q.resolution, Some(Resolution::Uhd));
        assert!(q.hdr && q.dolby_vision && q.multi_audio);
        assert_eq!(q.codec.as_deref(), Some("HEVC"));
        assert_eq!(q.source, Some(SourceKind::Web));
        assert_eq!(q.audio.as_deref(), Some("Atmos"));
        assert_eq!(q.size_bytes, Some((14.2 * 1_073_741_824.0) as u64));
        assert_eq!(q.languages, vec!["it"]);
        let cam = parse_quality(&s("p", "https://a", "x", "Film.2024.HDCAM.x264"));
        assert_eq!(cam.source, Some(SourceKind::Cam));
        assert_eq!(cam.codec.as_deref(), Some("H.264"));
        // "ts" inside a word must not trigger CAM
        assert_eq!(parse_quality(&s("p", "https://a", "x", "Shorts.1080p")).source, None);
    }

    #[test]
    fn preferred_resolution_beats_higher_resolution() {
        let streams = vec![
            s("p", "https://a/4k", "4K", "2160p"),
            s("p", "https://a/1080", "1080p", "1080p"),
            s("p", "https://a/720", "720p", "720p"),
        ];
        let r = rank_streams(streams, &RankingPreferences::default());
        let order: Vec<_> = r.iter().map(|x| x.quality.resolution.unwrap()).collect();
        assert_eq!(order, vec![Resolution::FullHd, Resolution::Uhd, Resolution::Hd]);
        assert!(r[0].reasons.iter().any(|x| x.contains("preferred 1080p")));
    }

    #[test]
    fn codec_hdr_and_bitrate_preferences_reorder_sources() {
        let hevc_hdr = s("a", "https://a/1", "A\n2160p", "Movie.2160p.WEB-DL.HDR10.HEVC 20 GB");
        let h264_sdr = s("b", "https://b/2", "B\n2160p", "Movie.2160p.WEB-DL.x264 20 GB");
        let first =
            |prefs: &RankingPreferences| rank_streams(vec![hevc_hdr.clone(), h264_sdr.clone()], prefs)[0].stream.provider_id.clone();
        let base = RankingPreferences { resolution: Some(Resolution::Uhd), ..Default::default() };
        assert_eq!(first(&base), "a", "equal scores keep the provider order");
        assert_eq!(first(&RankingPreferences { codec: Some(CodecPreference::H264), ..base.clone() }), "b");
        assert_eq!(first(&RankingPreferences { hdr: HdrPreference::Sdr, ..base.clone() }), "b");
        assert_eq!(first(&RankingPreferences { codec: Some(CodecPreference::Hevc), hdr: HdrPreference::Hdr, ..base.clone() }), "a");
        // A 20 GB film of 100 minutes is about 27 Mbit/s; a 10 Mbit/s limit pushes both down, together.
        let limited = RankingPreferences { runtime_minutes: Some(100), max_bitrate_mbps: Some(10.0), ..base.clone() };
        let small = s("c", "https://c/3", "C\n1080p", "Movie.1080p.WEB-DL.x264 4 GB");
        let r = rank_streams(vec![hevc_hdr.clone(), small], &limited);
        assert_eq!(r[0].stream.provider_id, "c");
        assert!(r[1].reasons.iter().any(|x| x.contains("above your limit")), "{:?}", r[1].reasons);
        // Without a runtime the limit can't be applied, and nothing breaks.
        let r = rank_streams(vec![hevc_hdr.clone()], &RankingPreferences { max_bitrate_mbps: Some(1.0), ..base });
        assert!(r[0].reasons.iter().all(|x| !x.contains("limit")));
    }

    #[test]
    fn sound_labels_are_read_but_file_sizes_are_not() {
        let audio = |text: &str| parse_quality(&s("p", "https://a", "x", text)).audio;
        assert_eq!(audio("Movie.1080p.WEB-DL.DDP5.1.x264").as_deref(), Some("5.1"));
        assert_eq!(audio("Movie.1080p.TrueHD.7.1.Atmos").as_deref(), Some("Atmos"));
        assert_eq!(audio("Movie.1080p.DTS-HD.MA7.1").as_deref(), Some("7.1"));
        assert_eq!(audio("Movie.1080p.WEB-DL.AAC2.0.x264").as_deref(), Some("Stereo"));
        assert_eq!(audio("Movie.1080p.x264 5.1 GB"), None);
        assert_eq!(audio("Movie.1080p.x264 2.0 GB"), None);
    }

    #[test]
    fn the_audio_format_preference_reorders_sources() {
        let atmos = s("atmos", "https://a/1", "A\n1080p", "Movie.1080p.DDP5.1.Atmos.x264");
        let surround = s("surround", "https://b/2", "B\n1080p", "Movie.1080p.DD5.1.x264");
        let stereo = s("stereo", "https://c/3", "C\n1080p", "Movie.1080p.AAC2.0.x264");
        let silent = s("silent", "https://d/4", "D\n1080p", "Movie.1080p.x264");
        let order = |audio_format| {
            let prefs = RankingPreferences { audio_format, ..Default::default() };
            rank_streams(vec![silent.clone(), stereo.clone(), surround.clone(), atmos.clone()], &prefs)
                .into_iter()
                .map(|r| r.stream.provider_id)
                .collect::<Vec<_>>()
        };
        assert_eq!(order(AudioFormatPreference::Any), ["silent", "stereo", "surround", "atmos"], "no preference, no change");
        assert_eq!(order(AudioFormatPreference::Atmos), ["atmos", "surround", "silent", "stereo"]);
        assert_eq!(order(AudioFormatPreference::Surround), ["surround", "atmos", "silent", "stereo"]);
        assert_eq!(order(AudioFormatPreference::Stereo), ["stereo", "silent", "surround", "atmos"]);
    }

    #[test]
    fn a_codec_that_struggled_on_this_device_ranks_lower_with_the_reason_shown() {
        let hevc = s("a", "https://a/1", "A\n1080p", "Movie.1080p.WEB-DL.x265 5 GB");
        let h264 = s("b", "https://b/2", "B\n1080p", "Movie.1080p.WEB-DL.x264 5 GB");
        let prefs = RankingPreferences {
            avoid_codecs: vec![CodecTrouble { codec: "HEVC".into(), reason: "played in software".into() }],
            ..Default::default()
        };
        let r = rank_streams(vec![hevc.clone(), h264.clone()], &prefs);
        assert_eq!(r[0].stream.provider_id, "b");
        assert!(r[1].reasons.iter().any(|x| x.contains("HEVC has run poorly") && x.contains("played in software")), "{:?}", r[1].reasons);
        // Without the note, provider order decides, as before.
        assert_eq!(rank_streams(vec![hevc, h264], &RankingPreferences::default())[0].stream.provider_id, "a");
    }

    #[test]
    fn bitrate_estimate() {
        // 30 GB over 2 hours is about 33 Mbit/s; 2 GB over 100 minutes about 2.7.
        assert!((estimated_mbps(30 * 1_073_741_824, 120) - 35.8).abs() < 0.5);
        assert!(estimated_mbps(2 * 1_073_741_824, 100) < 3.0);
    }

    #[test]
    fn unsupported_sink_and_cam_is_penalised() {
        let mut t = s("p", "", "1080p", "1080p");
        t.source = StreamSource::Torrent { info_hash: "a".repeat(40), file_idx: None, trackers: vec![] };
        let streams = vec![t, s("p", "https://a/cam", "1080p", "HDCAM 1080p"), s("p", "https://a/720", "720p", "720p")];
        let r = rank_streams(streams, &RankingPreferences::default());
        assert!(r[0].stream.source == StreamSource::Url { url: "https://a/720".into() });
        assert!(r[1].reasons.iter().any(|x| x.contains("CAM")));
        assert!(!r[2].playable);
        assert_eq!(r[2].unsupported_reason.as_deref(), Some("Torrent streams aren't supported"));
    }

    #[test]
    fn deterministic_ties_and_dedup() {
        let a = s("p1", "https://a/1", "1080p", "");
        let b = s("p2", "https://a/2", "1080p", "");
        let r1 = rank_streams(vec![a.clone(), b.clone(), a.clone()], &RankingPreferences::default());
        assert_eq!(r1.len(), 2, "duplicate removed");
        assert_eq!(r1[0].stream.provider_id, "p1");
        let r2 = rank_streams(vec![a, b], &RankingPreferences::default());
        assert_eq!(r1.iter().map(|x| &x.id).collect::<Vec<_>>(), r2.iter().map(|x| &x.id).collect::<Vec<_>>());
        assert_eq!(r1[0].id, stream_id(&r1[0].stream));
        assert_eq!(r1[0].id.len(), 16);
    }

    #[test]
    fn language_preferences() {
        let prefs = RankingPreferences { subtitle_languages: vec!["en".into()], ..Default::default() };
        let mut with_subs = s("p", "https://a/1", "1080p", "ITA");
        with_subs.subtitles.push(SubtitleDescriptor {
            id: "1".into(),
            url: "https://s".into(),
            lang: "eng".into(),
            label: None,
            provider_id: "p".into(),
        });
        let eng = s("p", "https://a/2", "1080p", "English");
        let r = rank_streams(vec![with_subs, eng], &prefs);
        assert_eq!(r[0].stream.source, StreamSource::Url { url: "https://a/2".into() });
        assert!(r[1].reasons.iter().any(|x| x.contains("subtitles")));
        assert!(lang_matches("eng", "en") && lang_matches("en-US", "en") && !lang_matches("fra", "en"));
    }

    #[test]
    fn regional_and_three_letter_preferences_match() {
        let prefs =
            RankingPreferences { audio_languages: vec!["pt-BR".into()], subtitle_languages: vec!["EN-US".into()], ..Default::default() };
        let mut pt = s("p", "https://a/1", "1080p", "Movie.1080p.WEB_DL.Portuguese");
        pt.subtitles.push(SubtitleDescriptor {
            id: "1".into(),
            url: "https://s".into(),
            lang: "en_US".into(),
            label: None,
            provider_id: "p".into(),
        });
        let r = rank_streams(vec![pt], &prefs);
        assert_eq!(r[0].quality.source, Some(SourceKind::Web));
        assert!(r[0].reasons.iter().any(|x| x.contains("preferred language (pt)")), "{:?}", r[0].reasons);
        assert!(r[0].reasons.iter().all(|x| !x.contains("Labeled for another language")), "{:?}", r[0].reasons);
        assert!(r[0].reasons.iter().any(|x| x.contains("subtitles")));
        assert!(lang_matches("eng", "en-US") && lang_matches("en_US", "EN") && lang_matches("English", "eng") && !lang_matches("fra", ""));
        assert_eq!(normalize_iso1("POR"), "pt");
        assert_eq!(normalize_iso1("xx_YY"), "xx");
    }

    #[test]
    fn underscore_separated_release_tags_are_understood() {
        for (text, source) in [
            ("Movie.WEB_DL.1080p", SourceKind::Web),
            ("Movie_Blu_Ray_1080p", SourceKind::BluRay),
            ("Movie.BluRay.x264", SourceKind::BluRay),
        ] {
            assert_eq!(parse_quality(&s("p", "https://a", "x", text)).source, Some(source), "{text}");
        }
        let q = parse_quality(&s("p", "https://a", "x", "Movie_2160p_HEVC_HDR10+_5.1"));
        assert_eq!((q.resolution, q.codec.as_deref(), q.hdr, q.audio.as_deref()), (Some(Resolution::Uhd), Some("HEVC"), true, Some("5.1")));
        assert!(parse_quality(&s("p", "https://a", "x", "Movie.1080p.HDR10+ x265")).hdr);
    }

    #[test]
    fn torrent_hash_case_deduplication_and_zero_size_fallback() {
        let mut t1 = s("p", "", "1080p", "Movie.1080p.HDR10+.x265 4.5 GB");
        t1.size_bytes = Some(0);
        t1.source =
            StreamSource::Torrent { info_hash: "ABCDEF0123456789ABCDEF0123456789ABCDEF01".into(), file_idx: Some(0), trackers: vec![] };
        let mut t2 = t1.clone();
        t2.source =
            StreamSource::Torrent { info_hash: "abcdef0123456789abcdef0123456789abcdef01".into(), file_idx: Some(0), trackers: vec![] };
        let prefs =
            RankingPreferences { capabilities: PlayerCapabilities { http: true, torrent: true, youtube: false }, ..Default::default() };
        let r = rank_streams(vec![t1, t2], &prefs);
        assert_eq!(r.len(), 1);
        assert!(r[0].quality.hdr);
        assert_eq!(r[0].quality.size_bytes, Some((4.5 * 1_073_741_824.0) as u64));
    }

    #[test]
    fn unmeasured_bitrate_limits_do_not_penalise_everything() {
        let streams = vec![s("a", "https://a/1", "A\n1080p", "Movie.1080p.WEB-DL.x264 20 GB")];
        for bad in [0.0, -5.0, f64::NAN, f64::INFINITY] {
            let prefs = RankingPreferences {
                runtime_minutes: Some(100),
                max_bitrate_mbps: Some(bad),
                connection_mbps: Some(bad),
                ..Default::default()
            };
            let r = rank_streams(streams.clone(), &prefs);
            assert!(r[0].reasons.iter().all(|x| !x.contains("Mbit/s")), "{bad}: {:?}", r[0].reasons);
        }
    }

    #[test]
    fn avoid_codecs_accepts_any_spelling_and_far_resolutions_explain_themselves() {
        let hevc = s("a", "https://a/1", "A\n1080p", "Movie.1080p.WEB-DL.x265 5 GB");
        let prefs = RankingPreferences {
            avoid_codecs: vec![CodecTrouble { codec: "x265".into(), reason: "software".into() }],
            ..Default::default()
        };
        let r = rank_streams(vec![hevc], &prefs);
        assert!(r[0].reasons.iter().any(|x| x.contains("has run poorly")), "{:?}", r[0].reasons);

        let prefs = RankingPreferences { resolution: Some(Resolution::Hd), ..Default::default() };
        let r = rank_streams(vec![s("a", "https://a/1", "A", "2160p")], &prefs);
        assert!(r[0].reasons.iter().any(|x| x.contains("well above")), "{:?}", r[0].reasons);
        let prefs = RankingPreferences { resolution: Some(Resolution::FullHd), ..Default::default() };
        let r = rank_streams(vec![s("a", "https://a/1", "A", "480p")], &prefs);
        assert!(r[0].reasons.iter().any(|x| x.contains("well below")), "{:?}", r[0].reasons);
    }

    #[test]
    fn parses_seeder_counts_without_matching_episode_numbers_or_sizes() {
        for (name, desc, expected) in [
            ("Torrentio\n1080p", "Movie.1080p.WEB-DL 👤 142 💾 4.2 GB", Some(142)),
            ("Addon\n1080p", "Movie.1080p 👥 1,250", Some(1250)),
            ("Addon\n1080p", "Movie.1080p 🌱 7", Some(7)),
            ("Addon\n1080p", "Movie.1080p Seeds: 85 / Peers: 12", Some(85)),
            ("Addon\n1080p", "Movie.1080p Seeder=19", Some(19)),
            ("Addon\n1080p", "Movie.1080p [S:45 L:3]", Some(45)),
            ("Addon\n1080p", "Movie.1080p S: 0 / L: 2", Some(0)),
            ("Addon\n1080p", "Show.S01E02.1080p.WEB-DL 💾 5.1 GB", None),
            ("Addon\n1080p", "Show S1:E1 1080p", None),
            ("Addon\n1080p", "Movie.1080p 5.1 GB", None),
        ] {
            let mut st = s("p", "https://a/1", name, desc);
            st.source = StreamSource::Torrent { info_hash: "a".repeat(40), file_idx: None, trackers: vec![] };
            assert_eq!(parse_quality(&st).seeders, expected, "{name} | {desc}");
        }
    }

    #[test]
    fn parses_debrid_cache_markers_and_uncached_wins_over_branding_bolt() {
        for (name, desc, expected) in [
            ("[RD+] Torrentio\n1080p", "Movie.1080p.WEB-DL 👤 0", Some(CacheStatus::Cached)),
            ("[TB+] Comet\n1080p", "Movie.1080p.WEB-DL", Some(CacheStatus::Cached)),
            ("⚡ Instant\n1080p", "Movie.1080p.WEB-DL", Some(CacheStatus::Cached)),
            ("[RD download]\n1080p", "Movie.1080p.WEB-DL 👤 5", Some(CacheStatus::Uncached)),
            ("⚡ AIOStreams [RD download]\n1080p", "Movie.1080p.WEB-DL", Some(CacheStatus::Uncached)),
            ("⏳ Addon\n1080p", "Movie.1080p.WEB-DL", Some(CacheStatus::Uncached)),
            ("Addon\n1080p", "Movie.1080p.WEB-DL", None),
        ] {
            assert_eq!(parse_quality(&s("p", "https://a/1", name, desc)).cache_status, expected, "{name} | {desc}");
        }
        // Torrent sources never receive a debrid HTTP cache status.
        let mut t = s("p", "", "[RD+] 1080p", "⚡ Movie.1080p 👤 20");
        t.source = StreamSource::Torrent { info_hash: "a".repeat(40), file_idx: None, trackers: vec![] };
        assert_eq!(parse_quality(&t).cache_status, None);
    }

    #[test]
    fn cached_and_healthy_swarms_outrank_weak_and_uncached_sources() {
        let torrent = |id: &str, name: &str, desc: &str| {
            let mut st = s(id, "", name, desc);
            st.source = StreamSource::Torrent { info_hash: format!("{:0>40}", id.len()), file_idx: Some(id.len() as u32), trackers: vec![] };
            st
        };
        let cached_zero_seeds = s("cached", "https://cdn/c", "[RD+]\n1080p", "Movie.1080p.WEB-DL 👤 0");
        let strong_1080 = torrent("strong1080", "T\n1080p", "Movie.1080p.WEB-DL 👤 150");
        let healthy_720 = torrent("healthy720", "T\n720p", "Movie.720p.WEB-DL 👤 120");
        let weak_1080 = torrent("weak1080", "T\n1080p", "Movie.1080p.WEB-DL 👤 2");
        let uncached_http = s("uncached", "https://cdn/u", "[RD download]\n1080p", "Movie.1080p.WEB-DL 👤 50");
        let dead_1080 = torrent("dead1080", "T\n1080p", "Movie.1080p.WEB-DL 👤 0");

        let prefs = RankingPreferences {
            capabilities: PlayerCapabilities { http: true, torrent: true, youtube: false },
            ..Default::default()
        };
        let r = rank_streams(
            vec![dead_1080, uncached_http, weak_1080, healthy_720, strong_1080, cached_zero_seeds],
            &prefs,
        );
        let order: Vec<_> = r.iter().map(|x| x.stream.provider_id.as_str()).collect();
        assert_eq!(order, vec!["cached", "strong1080", "healthy720", "weak1080", "uncached", "dead1080"]);
        assert!(r[0].reasons.iter().any(|x| x.contains("Cached by provider")));
        assert!(r[0].reasons.iter().all(|x| !x.contains("seeders")), "cached HTTP stream must not be penalised for 0 seeders");
        assert!(r[1].reasons.iter().any(|x| x.contains("Strong swarm")));
        assert!(r[4].reasons.iter().any(|x| x.contains("Not cached yet")));
        assert!(r[5].reasons.iter().any(|x| x.contains("No seeders")));
    }

    #[test]
    fn sink_aware_ranking_boosts_lossless_on_avr_and_demotes_on_stereo() {
        let truehd_atmos = s("truehd_atmos", "https://a/1", "A\n1080p", "Movie.1080p.BluRay.TrueHD.7.1.Atmos.x264");
        let dts_hd = s("dts_hd", "https://a/2", "B\n1080p", "Movie.1080p.BluRay.DTS-HD.MA.7.1.x264");
        let eac3_atmos = s("eac3_atmos", "https://a/3", "C\n1080p", "Movie.1080p.WEB-DL.DDP5.1.Atmos.x264");
        let ac3 = s("ac3", "https://a/4", "D\n1080p", "Movie.1080p.WEB-DL.AC3.5.1.x264");
        let stereo = s("stereo", "https://a/5", "E\n1080p", "Movie.1080p.WEB-DL.AAC2.0.x264");
        let streams = vec![stereo.clone(), ac3.clone(), eac3_atmos.clone(), dts_hd.clone(), truehd_atmos.clone()];

        let avr = AudioChainCapabilities { max_channels: 8, supports_eac3_atmos: true, supports_truehd: true, supports_dts_hd: true };
        let r_avr = rank_streams(streams.clone(), &RankingPreferences { audio_capabilities: Some(avr), ..Default::default() });
        assert_eq!(r_avr[0].stream.provider_id, "truehd_atmos");
        assert!(r_avr[0].reasons.iter().any(|x| x.contains("TrueHD Atmos matches your audio receiver")));
        assert!(r_avr.iter().find(|x| x.stream.provider_id == "dts_hd").unwrap().reasons.iter().any(|x| x.contains("DTS-HD")));
        assert!(
            r_avr.iter().find(|x| x.stream.provider_id == "eac3_atmos").unwrap().reasons.iter().any(|x| x.contains("Dolby Atmos (E-AC-3)"))
        );

        let tv = AudioChainCapabilities::default();
        let r_tv = rank_streams(streams.clone(), &RankingPreferences { audio_capabilities: Some(tv), ..Default::default() });
        assert_eq!(r_tv[0].stream.provider_id, "stereo");
        assert_eq!(r_tv[1].stream.provider_id, "ac3");
        assert!(r_tv.iter().find(|x| x.stream.provider_id == "truehd_atmos").unwrap().reasons.iter().any(|x| x.contains("downmixing")));
        assert!(r_tv.iter().find(|x| x.stream.provider_id == "dts_hd").unwrap().reasons.iter().any(|x| x.contains("downmixing")));

        // An explicit user preference overrides sink-aware ranking.
        let r_override = rank_streams(
            vec![truehd_atmos, stereo],
            &RankingPreferences {
                audio_format: AudioFormatPreference::Stereo,
                audio_capabilities: Some(avr),
                ..Default::default()
            },
        );
        assert_eq!(r_override[0].stream.provider_id, "stereo");
    }

    #[test]
    fn oversized_torrents_respect_cache_budget_and_full_file_disk_checks() {
        let mut big = s("big", "", "1080p", "Movie.1080p.WEB-DL 12.0 GB 👤 80");
        big.source = StreamSource::Torrent { info_hash: "a".repeat(40), file_idx: None, trackers: vec![] };
        let mut small = s("small", "", "1080p", "Movie.1080p.WEB-DL 2.0 GB 👤 40");
        small.source = StreamSource::Torrent { info_hash: "b".repeat(40), file_idx: None, trackers: vec![] };

        // Full file mode (Some(0)) rejects 12 GB on 4 GiB free space.
        let full_prefs = RankingPreferences {
            capabilities: PlayerCapabilities { http: true, torrent: true, youtube: false },
            free_disk_bytes: Some(4 * TORRENT_DISK_RESERVE_BYTES),
            torrent_cache_budget_bytes: Some(0),
            ..Default::default()
        };
        let r = rank_streams(vec![big.clone(), small.clone()], &full_prefs);
        assert_eq!(r[0].stream.provider_id, "small");
        assert!(r[0].playable);
        assert_eq!(r[1].stream.provider_id, "big");
        assert!(!r[1].playable);
        let reason = r[1].unsupported_reason.as_deref().unwrap();
        assert!(reason.contains("12.0 GB") && reason.contains("4.0 GB"), "{reason}");

        // Auto mode (None) keeps 12 GB playable on 4 GiB free space via bounded ring storage.
        let auto_prefs = RankingPreferences {
            capabilities: PlayerCapabilities { http: true, torrent: true, youtube: false },
            free_disk_bytes: Some(4 * TORRENT_DISK_RESERVE_BYTES),
            torrent_cache_budget_bytes: None,
            ..Default::default()
        };
        let r_auto = rank_streams(vec![big.clone(), small.clone()], &auto_prefs);
        assert!(r_auto.iter().all(|x| x.playable), "auto ring storage keeps 12 GB playable on 4 GiB free");

        // Explicit 2 GiB budget keeps 12 GB playable on 3 GiB free, but rejects on 2.5 GiB free.
        let fits_budget = RankingPreferences {
            capabilities: PlayerCapabilities { http: true, torrent: true, youtube: false },
            free_disk_bytes: Some(3 * TORRENT_DISK_RESERVE_BYTES),
            torrent_cache_budget_bytes: Some(2 * TORRENT_DISK_RESERVE_BYTES),
            ..Default::default()
        };
        assert!(rank_streams(vec![big.clone()], &fits_budget)[0].playable);

        let tight_budget = RankingPreferences {
            free_disk_bytes: Some(2 * TORRENT_DISK_RESERVE_BYTES + 512 * 1024 * 1024),
            ..fits_budget
        };
        assert!(!rank_streams(vec![big.clone()], &tight_budget)[0].playable);

        // Below minimum ring floor + 1 GiB reserve (< 1.5 GiB free) is still rejected in Auto mode.
        let tiny_disk = RankingPreferences {
            capabilities: PlayerCapabilities { http: true, torrent: true, youtube: false },
            free_disk_bytes: Some(TORRENT_DISK_RESERVE_BYTES),
            torrent_cache_budget_bytes: None,
            ..Default::default()
        };
        assert!(!rank_streams(vec![big], &tiny_disk)[0].playable);
    }

    #[test]
    fn personal_server_streams_receive_configurable_boost_and_reason() {
        let remote = s("remote", "https://cdn.example/1", "Remote\n1080p", "Movie.1080p.WEB-DL.x264 4.0 GB");
        let local = s("jellyfin.srv1", "http://192.168.1.50:8096/Videos/1/stream?static=true", "HomeNAS\n1080p", "Direct Play · MKV · 1080p");

        let prefs = RankingPreferences {
            personal_provider_ids: vec!["jellyfin.srv1".into()],
            ..Default::default()
        };
        assert_eq!(prefs.personal_server_boost, DEFAULT_PERSONAL_SERVER_BOOST);
        let r = rank_streams(vec![remote.clone(), local.clone()], &prefs);
        assert_eq!(r[0].stream.provider_id, "jellyfin.srv1");
        assert!(r[0].reasons.iter().any(|x| x.contains("personal media server (direct play)")), "{:?}", r[0].reasons);
        assert_eq!(r[0].score, r[1].score + DEFAULT_PERSONAL_SERVER_BOOST - 3); // remote has WEB +3

        // Custom boost (or 0 to disable) is respected.
        let custom = RankingPreferences {
            personal_provider_ids: vec!["jellyfin.srv1".into()],
            personal_server_boost: 0,
            ..Default::default()
        };
        let r_disabled = rank_streams(vec![remote, local], &custom);
        assert_eq!(r_disabled[0].stream.provider_id, "remote");
        assert!(r_disabled[1].reasons.iter().all(|x| !x.contains("personal media server")));
    }
}
