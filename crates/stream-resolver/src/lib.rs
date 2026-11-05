//! Turns the streams every provider returned into one ranked list.
//!
//! Ranking is deterministic and explainable: each stream carries the reasons
//! behind its score so the UI can show them. A higher resolution label is not
//! treated as automatically better; distance from the user's preferred
//! resolution is what counts.

use nimbus_domain::{StreamDescriptor, StreamSource};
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
    /// Rank sources that need more than this (Mbit/s, estimated from file size and runtime) far down.
    #[serde(default)]
    pub max_bitrate_mbps: Option<f64>,
    /// Codecs that have struggled on this device: sources using them rank lower, with the reason shown.
    #[serde(default)]
    pub avoid_codecs: Vec<CodecTrouble>,
}

/// Average bitrate in Mbit/s of a file of `size_bytes` that plays for `runtime_minutes`.
pub fn estimated_mbps(size_bytes: u64, runtime_minutes: u32) -> f64 {
    size_bytes as f64 * 8.0 / (f64::from(runtime_minutes.max(1)) * 60.0) / 1_000_000.0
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
            max_bitrate_mbps: None,
            avoid_codecs: Vec::new(),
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
re!(RE_BLURAY, r"(?i)\b(blu-?ray|bdrip|brrip|bd)\b");
re!(RE_WEB, r"(?i)\b(web-?dl|web-?rip|web)\b");
re!(RE_ATMOS, r"(?i)\batmos\b");
re!(RE_71, r"\b7\.1\b");
re!(RE_51, r"\b5\.1\b");
re!(RE_SIZE, r"(?i)\b(\d{1,4}(?:[.,]\d{1,2})?)\s?(GB|GiB|MB|MiB)\b");
re!(RE_MULTI, r"(?i)\b(multi|dual[ ._-]?audio)\b");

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
    let text = [s.name.as_deref(), s.description.as_deref(), s.filename.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" ");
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
    let source = if RE_CAM.is_match(&text) {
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
    let audio = if RE_ATMOS.is_match(&text) {
        Some("Atmos")
    } else if RE_71.is_match(&text) {
        Some("7.1")
    } else if RE_51.is_match(&text) {
        Some("5.1")
    } else {
        None
    };
    let size_bytes = s.size_bytes.or_else(|| {
        let c = RE_SIZE.captures(&text)?;
        let n: f64 = c[1].replace(',', ".").parse().ok()?;
        let mul = if c[2].to_ascii_uppercase().starts_with('G') { 1_073_741_824.0 } else { 1_048_576.0 };
        Some((n * mul) as u64)
    });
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
            format!("t:{info_hash}:{}", file_idx.map(|i| i.to_string()).unwrap_or_default())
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
                d if d > 1 => 20,
                _ => 8,
            }
        }
    }
}

pub fn rank_streams(streams: Vec<StreamDescriptor>, prefs: &RankingPreferences) -> Vec<RankedStream> {
    let mut seen = std::collections::HashSet::new();
    let mut ranked: Vec<(usize, RankedStream)> = Vec::new();
    for (idx, s) in streams.into_iter().enumerate() {
        let id = stream_id(&s);
        if !seen.insert(id.clone()) {
            continue; // same source from the same provider listed twice
        }
        let quality = parse_quality(&s);
        let unsupported = unsupported_reason(&s, &prefs.capabilities);
        let mut reasons = Vec::new();
        let mut score = resolution_score(quality.resolution, prefs.resolution, &mut reasons);

        match quality.source {
            Some(SourceKind::Cam) => {
                score -= 60;
                reasons.push("Cinema recording (CAM/TS): poor picture and sound".into());
            }
            Some(SourceKind::Remux) | Some(SourceKind::BluRay) => score += 5,
            Some(SourceKind::Web) => score += 3,
            None => {}
        }

        if let Some(pref) = prefs.audio_languages.iter().find(|l| quality.languages.contains(l)) {
            score += 20;
            reasons.push(format!("Audio in a preferred language ({pref})"));
        } else if quality.multi_audio {
            score += 10;
            reasons.push("Multiple audio tracks".into());
        } else if !quality.languages.is_empty() && !prefs.audio_languages.is_empty() {
            score -= 35;
            reasons.push(format!("Labelled for another language ({}), with none of yours", quality.languages.join(", ")));
        }

        if !prefs.subtitle_languages.is_empty()
            && s.subtitles.iter().any(|sub| prefs.subtitle_languages.iter().any(|l| lang_matches(&sub.lang, l)))
        {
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
        if let Some(bad) = quality.codec.as_deref().and_then(|c| prefs.avoid_codecs.iter().find(|t| t.codec == c)) {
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
                reasons.push("Not labelled HDR".into());
            }
            HdrPreference::Sdr if is_hdr => {
                score -= 25;
                reasons.push("HDR, but you prefer SDR (HDR on a screen that can't show it looks washed out)".into());
            }
            HdrPreference::Sdr => {}
        }
        if let (Some(limit), Some(mins), Some(size)) = (prefs.max_bitrate_mbps, prefs.runtime_minutes, quality.size_bytes) {
            let needed = estimated_mbps(size, mins);
            if needed > limit {
                score -= 50;
                reasons.push(format!("Needs about {needed:.0} Mbit/s, above your limit of {limit:.0}"));
            }
        }
        // A web source whose bitrate is above what this connection has managed will stall.
        if let (Some(mbps), Some(mins), Some(size), StreamSource::Url { .. }) =
            (prefs.connection_mbps, prefs.runtime_minutes, quality.size_bytes, &s.source)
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

/// `eng`/`en`/`English` all match `en`.
pub fn lang_matches(provider_lang: &str, iso1: &str) -> bool {
    let p = provider_lang.to_ascii_lowercase();
    if p == iso1 || p.starts_with(&format!("{iso1}-")) {
        return true;
    }
    LANGUAGES.iter().find(|(c, _)| *c == iso1).is_some_and(|(_, words)| words.contains(&p.as_str()))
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
}
