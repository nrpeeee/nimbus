use crate::{AppCore, AppError, AppResult};
use nimbus_local_store::Store;
use nimbus_playback::{AudioPassthrough, AudioProcessing, AudioTuning, BufferTuning, PlayerTuning, SubtitleStyle, VideoTuning};
use nimbus_security::NetworkPolicy;
use nimbus_stream_resolver::{AudioFormatPreference, CodecPreference, HdrPreference, RankingPreferences, Resolution};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::sync::atomic::Ordering;

pub(crate) const SETTINGS_KEY: &str = "settings";
/// Local-only: approved hosts are about this machine's network, so they never sync.
pub(crate) const NETWORK_KEY: &str = "network";
/// Local-only, device-wide: VPN/network adapter pinning for torrent traffic. Never synced across devices.
pub(crate) const TORRENT_BIND_KEY: &str = "torrent_bind";
/// Environment variable that overrides the saved torrent network adapter binding when non-empty.
pub const TORRENT_BIND_ENV_VAR: &str = "NIMBUS_TORRENT_BIND";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
    System,
}

/// How hard torrent streaming pulls: more peers and a higher download cap start
/// faster and hold higher bitrates, but use more of your connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum TorrentProfile {
    /// Gentle: for slow or shared connections.
    Soft,
    #[default]
    Standard,
    Fast,
    UltraFast,
}

impl TorrentProfile {
    /// Most peers connected at once for the torrent being watched.
    pub fn peer_limit(self) -> usize {
        match self {
            Self::Soft => 30,
            Self::Standard => 80,
            Self::Fast => 200,
            Self::UltraFast => 500,
        }
    }

    /// Download cap in bytes per second; `None` is unlimited.
    pub fn download_bytes_per_sec(self) -> Option<u32> {
        match self {
            Self::Soft => Some(3 * 1024 * 1024),
            Self::Standard => Some(12 * 1024 * 1024),
            Self::Fast | Self::UltraFast => None,
        }
    }
}

/// User preferences that follow the account across devices.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub preferred_resolution: Option<Resolution>,
    /// ISO 639-1 codes, most preferred first.
    pub audio_languages: Vec<String>,
    pub subtitle_languages: Vec<String>,
    pub hardware_decoding: bool,
    pub theme: Theme,
    /// Stronger text, borders and focus marks. Per device.
    pub high_contrast: bool,
    /// Start playing the top-ranked source straight away from "Play".
    pub quick_play: bool,
    /// Offer the next episode near the end of one and play it automatically.
    pub autoplay_next: bool,
    /// Play torrent sources (when this build has the torrent engine). Per device.
    pub torrent_enabled: bool,
    /// Per device.
    pub torrent_profile: TorrentProfile,
    /// Optional max torrent ring-buffer cache budget in MiB. `None` = Auto (platform default),
    /// `Some(0)` = Full file (disable bounded ring storage), `Some(n)` = bounded ring budget (min 512 MiB).
    /// Per device; never synced.
    pub torrent_cache_budget_mb: Option<u64>,
    /// Move to another source when this one won't start or keeps stalling. Per device.
    pub auto_switch_source: bool,
    /// Favour this codec when sources offer a choice. `None` has no preference.
    pub preferred_codec: Option<CodecPreference>,
    pub hdr_preference: HdrPreference,
    /// Favour Atmos, surround or stereo sources.
    pub audio_format: AudioFormatPreference,
    /// Rank sources that need more than this many Mbit/s far down (needs a known runtime and file size).
    pub max_bitrate_mbps: Option<u32>,
    // Buffering (per device: it depends on the connection this machine has).
    /// Most media kept buffered ahead, in MiB.
    pub buffer_cache_mib: u32,
    /// After running dry, seconds of video to gather before resuming.
    pub buffer_resume_secs: u32,
    /// Seconds without data before a read gives up.
    pub network_timeout_secs: u32,
    // Subtitle appearance (per device: a TV and a laptop want different sizes).
    pub subtitle_size_percent: u32,
    pub subtitle_position: u32,
    pub subtitle_outline: u32,
    pub subtitle_shadow: u32,
    pub subtitle_background: bool,
    /// Font family for text subtitles; empty is the player's default.
    pub subtitle_font: String,
    /// `#RRGGBB`.
    pub subtitle_color: String,
    /// Keep the subtitle delay you set for each language and apply it next time that language is shown (per device).
    pub remember_subtitle_delay: bool,
    // Audio (per device: speakers, headphones and TVs differ)
    /// Mix surround down to stereo.
    pub audio_downmix: bool,
    pub audio_processing: AudioProcessing,
    /// HDMI / S/PDIF bitstream passthrough mode. Per device.
    pub audio_passthrough: AudioPassthrough,
    /// Output device name from the player's list; empty is the system default.
    pub audio_device: String,
    /// Match display refresh rate to content frame rate in fullscreen. Per device.
    pub match_frame_rate: bool,
    /// Phones: carry on with the sound when Nimbus leaves the screen. Per device.
    pub background_audio: bool,
    // Video (per device, expert): see `VideoTuning` for the allowed values.
    pub video_decoder: String,
    pub video_renderer: String,
    pub video_graphics_api: String,
    pub video_tone_mapping: String,
    pub video_deinterlace: bool,
    pub video_hdr_output: bool,
    pub video_quality: String,
    /// Per profile, this device: the home rows in the order wanted, as `provider/type/catalog`. Rows not listed
    /// (new ones) follow in their usual order.
    pub home_row_order: Vec<String>,
    /// Per profile, this device: home rows the user hid, same keys.
    pub home_rows_hidden: Vec<String>,
    /// Show the large featured banner at the top of Home.
    pub home_show_featured: bool,
    /// Show the Continue watching row on Home.
    pub home_show_continue: bool,
    /// Share of a title that has to play before it counts as watched, 50 to 100 (100: only the very end).
    pub watched_percent: u32,
    /// Offer the subtitles that add-ons supply. Subtitles inside the video file are always available.
    pub addon_subtitles: bool,
    /// Show what is playing on the user's Discord profile (desktop builds with Discord running).
    pub discord_rich_presence: bool,
}

impl Default for Settings {
    fn default() -> Self {
        let (buffer, subs, video) = (BufferTuning::default(), SubtitleStyle::default(), VideoTuning::default());
        Self {
            preferred_resolution: Some(Resolution::FullHd),
            audio_languages: vec!["en".into()],
            subtitle_languages: vec![],
            hardware_decoding: true,
            theme: Theme::Dark,
            high_contrast: false,
            quick_play: true,
            autoplay_next: true,
            torrent_enabled: true,
            torrent_profile: TorrentProfile::Standard,
            torrent_cache_budget_mb: None,
            auto_switch_source: true,
            preferred_codec: None,
            hdr_preference: HdrPreference::Any,
            audio_format: AudioFormatPreference::Any,
            max_bitrate_mbps: None,
            buffer_cache_mib: buffer.cache_mib,
            buffer_resume_secs: buffer.resume_after_secs,
            network_timeout_secs: buffer.network_timeout_secs,
            subtitle_size_percent: subs.size_percent,
            subtitle_position: subs.position,
            subtitle_outline: subs.outline,
            subtitle_shadow: subs.shadow,
            subtitle_background: subs.background,
            subtitle_font: subs.font.clone(),
            subtitle_color: subs.color.clone(),
            remember_subtitle_delay: false,
            audio_downmix: false,
            audio_processing: AudioProcessing::Off,
            audio_passthrough: AudioPassthrough::Off,
            audio_device: String::new(),
            match_frame_rate: false,
            background_audio: false,
            video_decoder: video.decoder,
            video_renderer: video.renderer,
            video_graphics_api: video.graphics_api,
            video_tone_mapping: video.tone_mapping,
            video_deinterlace: video.deinterlace,
            video_hdr_output: video.hdr_output,
            video_quality: video.quality,
            home_row_order: vec![],
            home_rows_hidden: vec![],
            home_show_featured: true,
            home_show_continue: true,
            watched_percent: nimbus_domain::DEFAULT_WATCHED_PERCENT,
            addon_subtitles: true,
            discord_rich_presence: false,
        }
    }
}

impl Settings {
    pub fn ranking(&self) -> RankingPreferences {
        RankingPreferences {
            resolution: self.preferred_resolution,
            audio_languages: self.audio_languages.clone(),
            subtitle_languages: self.subtitle_languages.clone(),
            capabilities: Default::default(), // callers (`sources`, `play_direct`) fill `capabilities.torrent` from `AppCore`
            connection_mbps: None,
            runtime_minutes: None,
            codec: self.preferred_codec,
            hdr: self.hdr_preference,
            audio_format: self.audio_format,
            max_bitrate_mbps: self.max_bitrate_mbps.map(f64::from),
            avoid_codecs: Vec::new(), // filled in from what this device has struggled with (see `compat`)
            free_disk_bytes: None,
            torrent_cache_budget_bytes: self.torrent_cache_budget_bytes(),
            audio_capabilities: None,          // filled in from the platform shell's reported audio sink
            personal_provider_ids: Vec::new(), // filled in from ProviderTrust::Personal / Local
            personal_server_boost: nimbus_stream_resolver::DEFAULT_PERSONAL_SERVER_BOOST,
        }
    }

    /// Configured torrent cache budget in bytes (`None` = Auto, `Some(0)` = Full file, `Some(b)` = ring budget).
    pub fn torrent_cache_budget_bytes(&self) -> Option<u64> {
        self.torrent_cache_budget_mb.map(|mb| if mb == 0 { 0 } else { mb.clamp(512, 65_536).saturating_mul(1024 * 1024) })
    }

    /// Buffering and subtitle look for the player, forced into safe ranges.
    pub fn tuning(&self) -> PlayerTuning {
        PlayerTuning {
            buffer: BufferTuning {
                cache_mib: self.buffer_cache_mib,
                resume_after_secs: self.buffer_resume_secs,
                network_timeout_secs: self.network_timeout_secs,
            }
            .clamped(),
            subtitles: self.subtitle_style(),
            audio: self.audio_tuning(),
            video: self.video_tuning(),
            match_frame_rate: self.match_frame_rate,
        }
    }

    pub fn video_tuning(&self) -> VideoTuning {
        VideoTuning {
            decoder: self.video_decoder.clone(),
            renderer: self.video_renderer.clone(),
            graphics_api: self.video_graphics_api.clone(),
            tone_mapping: self.video_tone_mapping.clone(),
            deinterlace: self.video_deinterlace,
            hdr_output: self.video_hdr_output,
            quality: self.video_quality.clone(),
        }
        .clamped()
    }

    pub fn audio_tuning(&self) -> AudioTuning {
        AudioTuning {
            downmix: self.audio_downmix,
            processing: self.audio_processing,
            passthrough: self.audio_passthrough,
            device: self.audio_device.clone(),
        }
        .clamped()
    }

    pub fn subtitle_style(&self) -> SubtitleStyle {
        SubtitleStyle {
            size_percent: self.subtitle_size_percent,
            position: self.subtitle_position,
            outline: self.subtitle_outline,
            shadow: self.subtitle_shadow,
            background: self.subtitle_background,
            font: self.subtitle_font.clone(),
            color: self.subtitle_color.clone(),
        }
        .clamped()
    }

    /// Settings as stored, which may include ones another device synced from a newer version of the app. A value this
    /// version doesn't know (a theme added later, say) falls back to its default; it must not take the rest with it.
    pub fn from_value(stored: serde_json::Value) -> Self {
        if let Ok(s) = serde_json::from_value(stored.clone()) {
            return s;
        }
        let serde_json::Value::Object(mut fields) = stored else { return Self::default() };
        fields.retain(|k, v| {
            let one = serde_json::Map::from_iter([(k.clone(), v.clone())]);
            let known = serde_json::from_value::<Self>(serde_json::Value::Object(one)).is_ok();
            if !known {
                tracing::warn!("the setting {k} has a value this version doesn't know; using the default");
            }
            known
        });
        serde_json::from_value(serde_json::Value::Object(fields)).unwrap_or_default()
    }

    /// `None` if nothing was ever saved.
    pub(crate) fn load(s: &Store) -> nimbus_local_store::Result<Option<Self>> {
        Ok(s.get_pref(SETTINGS_KEY)?.map(Self::from_value))
    }

    fn validate(&mut self) -> AppResult<()> {
        for list in [&mut self.audio_languages, &mut self.subtitle_languages] {
            list.retain(|l| !l.trim().is_empty());
            list.iter_mut().for_each(|l| *l = l.trim().to_ascii_lowercase());
            let mut seen = std::collections::HashSet::new();
            list.retain(|l| seen.insert(l.clone()));
            if list.len() > 8 || list.iter().any(|l| l.len() > 8 || !l.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')) {
                return Err(AppError::invalid("languages must be short codes such as 'en' or 'pt-br'"));
            }
        }
        // Row keys are only ever compared with the ones the home screen builds, so they just need bounding.
        for list in [&mut self.home_row_order, &mut self.home_rows_hidden] {
            list.retain(|k| !k.trim().is_empty() && k.len() <= 300);
            let mut seen = std::collections::HashSet::new();
            list.retain(|k| seen.insert(k.clone()));
            list.truncate(200);
        }
        // Out-of-range numbers are corrected rather than refused: a slider dragged too far shouldn't be an error.
        self.watched_percent = self.watched_percent.clamp(50, 100);
        let t = self.tuning();
        self.buffer_cache_mib = t.buffer.cache_mib;
        self.buffer_resume_secs = t.buffer.resume_after_secs;
        self.network_timeout_secs = t.buffer.network_timeout_secs;
        self.subtitle_size_percent = t.subtitles.size_percent;
        self.subtitle_position = t.subtitles.position;
        self.subtitle_outline = t.subtitles.outline;
        self.subtitle_shadow = t.subtitles.shadow;
        self.subtitle_font = t.subtitles.font;
        self.subtitle_color = t.subtitles.color;
        self.audio_device = t.audio.device;
        self.video_decoder = t.video.decoder;
        self.video_renderer = t.video.renderer;
        self.video_graphics_api = t.video.graphics_api;
        self.video_tone_mapping = t.video.tone_mapping;
        self.video_quality = t.video.quality;
        self.max_bitrate_mbps = self.max_bitrate_mbps.filter(|n| *n > 0).map(|n| n.min(1000));
        self.torrent_cache_budget_mb = self.torrent_cache_budget_mb.map(|mb| if mb == 0 { 0 } else { mb.clamp(512, 65_536) });
        Ok(())
    }
}

/// ISO 639-1 codes and the three-letter form providers and players use for them.
const LANGUAGE_MAP: &[(&str, &str)] = &[
    ("en", "eng"),
    ("es", "spa"),
    ("fr", "fre"),
    ("de", "ger"),
    ("it", "ita"),
    ("pt", "por"),
    ("ru", "rus"),
    ("ja", "jpn"),
    ("ko", "kor"),
    ("zh", "chi"),
    ("hi", "hin"),
    ("ar", "ara"),
    ("nl", "dut"),
    ("sv", "swe"),
    ("pl", "pol"),
    ("tr", "tur"),
];

/// The two-letter code for any common spelling of a language (`eng`, `fra`, `pt-BR` all map to their ISO 639-1 form).
pub(crate) fn iso1_for(code: &str) -> Option<&'static str> {
    let c = code.trim().to_ascii_lowercase();
    let base = c.split(['-', '_']).next().unwrap_or(&c);
    let base = match base {
        "fra" => "fre",
        "deu" => "ger",
        "zho" => "chi",
        other => other,
    };
    LANGUAGE_MAP.iter().find(|(two, three)| *two == base || *three == base).map(|(two, _)| *two)
}

/// Map an ISO 639-1 code to the forms players and providers use (`en` → `en`, `eng`). A regional tag keeps its own
/// spelling and also gets its base language's forms (`pt-br` → `pt-br`, `pt`, `por`).
pub(crate) fn expand_language(code: &str) -> Vec<String> {
    let mut out = vec![code.to_owned()];
    let base = code.split(['-', '_']).next().unwrap_or(code);
    if !base.is_empty() && base != code {
        out.push(base.to_owned());
    }
    if let Some((_, three)) = LANGUAGE_MAP.iter().find(|(two, _)| *two == base) {
        out.push((*three).to_owned());
        if *three == "fre" {
            out.push("fra".into());
        }
        if *three == "ger" {
            out.push("deu".into());
        }
        if *three == "chi" {
            out.push("zho".into());
        }
    }
    out
}

/// Settings that describe this machine rather than the user; never synced.
pub(crate) const LOCAL_ONLY_FIELDS: &[&str] = &[
    "hardwareDecoding",
    "highContrast",
    "torrentEnabled",
    "torrentProfile",
    "torrentCacheBudgetMb",
    "autoSwitchSource",
    "bufferCacheMib",
    "bufferResumeSecs",
    "networkTimeoutSecs",
    "subtitleSizePercent",
    "subtitlePosition",
    "subtitleOutline",
    "subtitleShadow",
    "subtitleBackground",
    "subtitleFont",
    "subtitleColor",
    "rememberSubtitleDelay",
    "audioDownmix",
    "audioProcessing",
    "audioPassthrough",
    "audioDevice",
    "matchFrameRate",
    "backgroundAudio",
    "videoDecoder",
    "videoRenderer",
    "videoGraphicsApi",
    "videoToneMapping",
    "videoDeinterlace",
    "videoHdrOutput",
    "videoQuality",
    "homeRowOrder",
    "homeRowsHidden",
    "homeShowFeatured",
    "homeShowContinue",
];

/// The settings fields that follow the account, as `(field, value)`.
pub(crate) fn sync_fields(s: &Settings) -> Vec<(String, serde_json::Value)> {
    all_fields(s).into_iter().filter(|(k, _)| syncs(k)).collect()
}

fn syncs(field: &str) -> bool {
    !LOCAL_ONLY_FIELDS.contains(&field)
}

fn all_fields(s: &Settings) -> serde_json::Map<String, serde_json::Value> {
    match serde_json::to_value(s) {
        Ok(serde_json::Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    }
}

/// [`sync_fields`] of what is stored. A value this version doesn't know goes up as it came, not as the default this
/// version makes of it.
pub(crate) fn stored_sync_fields(s: &Store) -> nimbus_local_store::Result<Vec<(String, serde_json::Value)>> {
    let Some(stored) = s.get_pref::<serde_json::Value>(SETTINGS_KEY)? else { return Ok(sync_fields(&Settings::default())) };
    let mut fields = sync_fields(&Settings::from_value(stored.clone()));
    for (k, v) in &mut fields {
        if let Some(raw) = stored.get(k.as_str()) {
            *v = raw.clone();
        }
    }
    Ok(fields)
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TorrentBindConfig {
    /// Whether binding torrents to a specific network adapter is turned on. Off by default.
    pub enabled: bool,
    /// Saved network interface alias/name (e.g., `wgpia0`, `utun4`, `wg0`).
    /// Preserved even if currently disconnected so Nimbus fails closed instead of falling back.
    pub adapter: Option<String>,
}

/// Current torrent adapter binding state returned to Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentBindStatus {
    /// Saved UI toggle (Off by default).
    pub enabled: bool,
    /// Saved adapter name (preserved even when disconnected or toggled off).
    pub saved_adapter: Option<String>,
    /// Active `NIMBUS_TORRENT_BIND` environment variable override, if set and non-empty.
    pub env_override: Option<String>,
    /// Effective network adapter name applied to the torrent engine (`env_override` > saved enabled adapter > `None`).
    pub effective_adapter: Option<String>,
}

/// Read `NIMBUS_TORRENT_BIND` if set and non-empty (trimmed).
pub fn torrent_bind_env_override() -> Option<String> {
    std::env::var(TORRENT_BIND_ENV_VAR).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Resolve the effective torrent bind device from environment override and saved per-device config.
///
/// Precedence:
/// 1. Non-empty `NIMBUS_TORRENT_BIND` environment variable.
/// 2. Saved adapter name when `saved.enabled` is true.
/// 3. `None` (unbound).
pub fn resolve_torrent_bind_device(env_override: Option<&str>, saved: &TorrentBindConfig) -> Option<String> {
    if let Some(env) = env_override.map(str::trim).filter(|s| !s.is_empty()) {
        return Some(env.to_owned());
    }
    if saved.enabled {
        return saved.adapter.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
    }
    None
}

/// Binding is on but names no adapter (older versions could save that). Torrents must not start then: they would use
/// the normal connection while Settings says they are bound.
fn bind_lacks_adapter(env_override: Option<&str>, saved: &TorrentBindConfig) -> bool {
    saved.enabled && resolve_torrent_bind_device(env_override, saved).is_none()
}

fn normalize_bind_adapter(raw: Option<String>) -> AppResult<Option<String>> {
    let Some(raw) = raw else { return Ok(None) };
    if raw.chars().any(|c| c.is_control()) {
        return Err(AppError::invalid("Network adapter name is invalid"));
    }
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    if trimmed.len() > 256 {
        return Err(AppError::invalid("Network adapter name is invalid"));
    }
    Ok(Some(trimmed.to_owned()))
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NetworkSettings {
    /// `host` or `host:port` entries allowed even though they're local/private.
    pub approved_hosts: Vec<String>,
}

impl AppCore {
    pub async fn settings(&self) -> AppResult<Settings> {
        let (active, store) = self.active_profile_store();
        self.settings_in(&active, store).await
    }

    /// The settings of `profile`, whose database is `store`.
    async fn settings_in(&self, profile: &str, store: Arc<Mutex<Store>>) -> AppResult<Settings> {
        if let Some((id, cached)) = self.settings_cache.read().as_ref()
            && *id == profile
        {
            return Ok(cached.clone());
        }
        let version = self.settings_version.load(Ordering::SeqCst);
        let loaded = Self::run_on(store, |s| Settings::load(s)).await?.unwrap_or_default();
        self.cache_settings(profile, &loaded, version);
        Ok(loaded)
    }

    /// Keep what was just read or saved, unless the profile changed or something else wrote settings since `version`.
    fn cache_settings(&self, profile: &str, settings: &Settings, version: u64) {
        let active = self.active_profile_id();
        let mut c = self.settings_cache.write();
        let current = active == profile && self.settings_version.load(Ordering::SeqCst) == version;
        *c = current.then(|| (active, settings.clone()));
    }

    /// Forget the cached copy, so the next read comes from the database (a sync pull changed them).
    pub(crate) fn forget_settings(&self) {
        let mut c = self.settings_cache.write();
        self.settings_version.fetch_add(1, Ordering::SeqCst);
        *c = None;
    }

    pub async fn set_settings(&self, mut settings: Settings) -> AppResult<Settings> {
        settings.validate()?;
        // The profile this save is for: the active one can change while the write is awaited.
        let (profile, store) = self.active_profile_store();
        let old = self.settings_in(&profile, store.clone()).await?;
        let before = all_fields(&old);
        let changed: Vec<(String, serde_json::Value)> =
            all_fields(&settings).into_iter().filter(|(k, v)| before.get(k) != Some(v)).collect();
        let presence_changed = old.discord_rich_presence != settings.discord_rich_presence;
        let version = self.settings_version.load(Ordering::SeqCst);
        // One sync operation per changed field, so two devices changing
        // different settings at the same time both keep their change. Each profile queues in its own database; the
        // sync engine tags an extra profile's changes with its id.
        let saved = Self::run_on(store, move |s| s.set_pref_fields(SETTINGS_KEY, before, &changed, syncs)).await?;
        let settings = Settings::from_value(saved);
        self.cache_settings(&profile, &settings, version);
        self.clear_streams_view(); // ranking and language preferences feed the source order
        // Subtitle look applies to what is playing right now, not only to the next playback.
        // These go into the player's engine, which can be busy; keep that off the async worker.
        let player = self.player.clone();
        let (style, audio, video) = (settings.subtitle_style(), settings.audio_tuning(), settings.video_tuning());
        let _ = tokio::task::spawn_blocking(move || {
            let _ = player.set_subtitle_style(style);
            let _ = player.set_audio_tuning(audio);
            let _ = player.set_video_tuning(video);
        })
        .await;
        self.remember_sub_delay.store(settings.remember_subtitle_delay, std::sync::atomic::Ordering::Relaxed);
        if presence_changed {
            // Off clears the profile at once; On shows what is playing right now (if anything is).
            self.presence_sync(None, true).await;
        }
        self.sync_poke();
        Ok(settings)
    }

    pub async fn network_settings(&self) -> AppResult<NetworkSettings> {
        Ok(self.db(|s| s.get_pref::<NetworkSettings>(NETWORK_KEY)).await?.unwrap_or_default())
    }

    pub async fn set_approved_hosts(&self, hosts: Vec<String>) -> AppResult<NetworkSettings> {
        let (policy, bad) = NetworkPolicy::from_strings(&hosts);
        if let Some(b) = bad.first() {
            return Err(AppError::invalid(format!("'{b}' isn't a host or host:port")));
        }
        let ns = NetworkSettings { approved_hosts: policy.approved().iter().map(|h| h.to_string()).collect() };
        let ns2 = ns.clone();
        self.db(move |s| s.set_pref(NETWORK_KEY, &ns2, false)).await?;
        {
            *self.policy.write().unwrap_or_else(|e| e.into_inner()) = policy;
        }
        self.clear_streams_view(); // newly approved hosts turn blocked sources playable
        // An extension at one of these addresses can load now, or no longer may. The addresses are saved either way.
        if let Err(e) = self.reload_providers_noting_changes().await {
            tracing::warn!("couldn't reload the extensions after the allowed addresses changed: {}", e.message);
        }
        Ok(ns)
    }

    /// Allow one more local host (used by the "allow this local add-on?" prompt).
    pub async fn approve_host(&self, host: &str) -> AppResult<NetworkSettings> {
        let mut ns = self.network_settings().await?;
        if !ns.approved_hosts.iter().any(|h| h == host) {
            ns.approved_hosts.push(host.to_owned());
        }
        self.set_approved_hosts(ns.approved_hosts).await
    }

    /// Resolve the effective torrent network adapter name synchronously (`NIMBUS_TORRENT_BIND` > saved enabled > `None`).
    pub fn effective_torrent_bind_device(&self) -> Option<String> {
        let saved = self.torrent_bind.read().clone();
        resolve_torrent_bind_device(torrent_bind_env_override().as_deref(), &saved)
    }

    /// Why torrents may not start with the binding as it is saved, if they may not.
    pub(crate) fn torrent_bind_block(&self) -> Option<String> {
        bind_lacks_adapter(torrent_bind_env_override().as_deref(), &self.torrent_bind.read())
            .then(|| "Torrents are blocked: choose a network adapter in Settings → Torrents, or turn adapter binding off".to_owned())
    }

    /// Current local per-device torrent adapter binding state (never synced across devices).
    pub async fn torrent_bind_status(&self) -> AppResult<TorrentBindStatus> {
        let saved: TorrentBindConfig = self.db(|s| s.get_pref::<TorrentBindConfig>(TORRENT_BIND_KEY)).await?.unwrap_or_default();
        *self.torrent_bind.write() = saved.clone();
        let env_override = torrent_bind_env_override();
        let effective_adapter = resolve_torrent_bind_device(env_override.as_deref(), &saved);
        Ok(TorrentBindStatus { enabled: saved.enabled, saved_adapter: saved.adapter, env_override, effective_adapter })
    }

    /// Update the local per-device torrent network adapter binding (never synced) and cleanly shut down
    /// any running torrent engine so the next playback lazily starts on the new adapter.
    pub async fn set_torrent_bind(&self, enabled: bool, adapter: Option<String>) -> AppResult<TorrentBindStatus> {
        let env_override = torrent_bind_env_override();
        if env_override.is_some() {
            return Err(AppError::invalid(format!("Torrent adapter binding is locked by the {TORRENT_BIND_ENV_VAR} environment variable")));
        }
        let adapter = normalize_bind_adapter(adapter)?;
        if enabled && adapter.is_none() {
            return Err(AppError::invalid("Choose a network adapter first"));
        }
        let next = TorrentBindConfig { enabled, adapter };
        let prev = self.torrent_bind.read().clone();
        let to_store = next.clone();
        // Local-only (`sync = false`) in the main device database so it never leaves this machine or varies per profile.
        self.db(move |s| s.set_pref(TORRENT_BIND_KEY, &to_store, false)).await?;
        *self.torrent_bind.write() = next.clone();
        if prev != next || self.torrent_start_error().is_some() {
            self.reset_torrent_engine().await;
        }
        let effective_adapter = resolve_torrent_bind_device(None, &next);
        Ok(TorrentBindStatus { enabled: next.enabled, saved_adapter: next.adapter, env_override: None, effective_adapter })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_watched_share_and_addon_subtitles_have_safe_defaults_and_limits() {
        let d = Settings::default();
        assert_eq!(d.watched_percent, 92);
        assert!(d.addon_subtitles);
        let mut s = Settings { watched_percent: 10, ..Settings::default() };
        s.validate().unwrap();
        assert_eq!(s.watched_percent, 50);
        s.watched_percent = 500;
        s.validate().unwrap();
        assert_eq!(s.watched_percent, 100);
        // Both are account-wide, so they must sync (not be listed as local-only).
        assert!(!LOCAL_ONLY_FIELDS.contains(&"watchedPercent") && !LOCAL_ONLY_FIELDS.contains(&"addonSubtitles"));
    }

    #[test]
    fn discord_presence_is_off_by_default_and_follows_the_account() {
        assert!(!Settings::default().discord_rich_presence);
        let keys: Vec<String> = sync_fields(&Settings::default()).into_iter().map(|(k, _)| k).collect();
        assert!(keys.iter().any(|k| k == "discordRichPresence"));
        // Older saved settings without the field read as off.
        let old: Settings = serde_json::from_str("{}").unwrap();
        assert!(!old.discord_rich_presence);
    }

    #[test]
    fn torrent_profiles_get_more_aggressive() {
        use TorrentProfile::*;
        assert!(
            Soft.peer_limit() < Standard.peer_limit()
                && Standard.peer_limit() < Fast.peer_limit()
                && Fast.peer_limit() < UltraFast.peer_limit()
        );
        assert!(Soft.download_bytes_per_sec() < Standard.download_bytes_per_sec());
        assert_eq!(Fast.download_bytes_per_sec(), None);
        assert_eq!(serde_json::to_string(&UltraFast).unwrap(), "\"ultraFast\"");
        // Torrent settings are per device and must not sync.
        let keys: Vec<String> = sync_fields(&Settings::default()).into_iter().map(|(k, _)| k).collect();
        assert!(!keys.iter().any(|k| k.starts_with("torrent")));
    }

    #[test]
    fn torrent_cache_budget_validates_and_never_syncs() {
        let d = Settings::default();
        assert_eq!(d.torrent_cache_budget_mb, None);
        assert_eq!(d.torrent_cache_budget_bytes(), None);
        assert_eq!(d.ranking().torrent_cache_budget_bytes, None);

        let mut s = Settings { torrent_cache_budget_mb: Some(0), ..Default::default() };
        s.validate().unwrap();
        assert_eq!(s.torrent_cache_budget_mb, Some(0));
        assert_eq!(s.torrent_cache_budget_bytes(), Some(0));

        s.torrent_cache_budget_mb = Some(128);
        s.validate().unwrap();
        assert_eq!(s.torrent_cache_budget_mb, Some(512));
        assert_eq!(s.torrent_cache_budget_bytes(), Some(512 * 1024 * 1024));

        s.torrent_cache_budget_mb = Some(2048);
        s.validate().unwrap();
        assert_eq!(s.ranking().torrent_cache_budget_bytes, Some(2048 * 1024 * 1024));

        assert!(LOCAL_ONLY_FIELDS.contains(&"torrentCacheBudgetMb"));
    }

    #[test]
    fn languages() {
        assert_eq!(expand_language("fr"), vec!["fr", "fre", "fra"]);
        assert_eq!(expand_language("xx"), vec!["xx"]);
        assert_eq!(expand_language("pt-br"), vec!["pt-br", "pt", "por"]);
        assert_eq!(expand_language("en_US"), vec!["en_US", "en", "eng"]);
        let mut d = Settings { audio_languages: vec!["en".into(), "pt".into(), "en".into()], ..Default::default() };
        d.validate().unwrap();
        assert_eq!(d.audio_languages, vec!["en", "pt"], "repeats go even when not next to each other");
        let mut s = Settings { audio_languages: vec![" EN ".into(), "".into()], ..Default::default() };
        s.validate().unwrap();
        assert_eq!(s.audio_languages, vec!["en"]);
        s.subtitle_languages = vec!["<script>".into()];
        assert!(s.validate().is_err());
    }

    #[test]
    fn buffering_subtitle_and_audio_choices_never_leave_this_device() {
        let fields: Vec<String> = sync_fields(&Settings::default()).into_iter().map(|(k, _)| k).collect();
        for local in [
            "bufferCacheMib",
            "subtitleFont",
            "subtitleColor",
            "rememberSubtitleDelay",
            "audioDownmix",
            "audioProcessing",
            "audioPassthrough",
            "audioDevice",
            "matchFrameRate",
            "backgroundAudio",
            "highContrast",
            "videoDecoder",
            "videoRenderer",
            "videoGraphicsApi",
            "videoToneMapping",
            "videoDeinterlace",
            "videoHdrOutput",
            "videoQuality",
        ] {
            assert!(!fields.iter().any(|f| f == local), "{local} must not sync");
        }
        // The stream-ranking preferences are the account's.
        for synced in ["preferredCodec", "hdrPreference", "audioFormat", "maxBitrateMbps"] {
            assert!(fields.iter().any(|f| f == synced), "{synced} should sync");
        }
    }

    #[test]
    fn video_choices_are_checked_when_saved() {
        let s = Settings {
            video_decoder: "d3d11va\nvo=null".into(),
            video_renderer: "gpu".into(),
            video_quality: "high".into(),
            ..Default::default()
        };
        let t = s.tuning().video;
        assert_eq!((t.decoder.as_str(), t.renderer.as_str(), t.quality.as_str()), ("auto-safe", "gpu", "high"));
    }

    #[test]
    fn home_layout_is_cleaned_and_stays_on_this_device() {
        let mut s = Settings {
            home_row_order: vec!["a/movie/top".into(), "".into(), "a/movie/top".into(), "b/series/new".into()],
            ..Settings::default()
        };
        s.home_rows_hidden = vec!["x".repeat(400), "b/series/new".into()];
        s.validate().unwrap();
        assert_eq!(s.home_row_order, vec!["a/movie/top", "b/series/new"], "blanks and repeats go");
        assert_eq!(s.home_rows_hidden, vec!["b/series/new"], "absurdly long keys go");
        let keys: Vec<String> = sync_fields(&s).into_iter().map(|(k, _)| k).collect();
        assert!(!keys.iter().any(|k| k.starts_with("home")), "the layout is not synced: {keys:?}");
        assert!(Settings::default().home_show_featured && Settings::default().home_show_continue);
    }

    #[test]
    fn audio_choices_reach_the_player_and_a_bad_device_name_is_dropped() {
        let s = Settings { audio_downmix: true, audio_device: "bad\nname".into(), ..Default::default() };
        let t = s.tuning();
        assert!(t.audio.downmix);
        assert_eq!(t.audio.device, "", "a device name with a line break never goes further");
    }

    /// What an older version finds after a newer one on the same account chose a theme it doesn't have.
    fn from_a_newer_version() -> serde_json::Value {
        serde_json::json!({"theme": "sepia", "autoplayNext": false, "watchedPercent": 80, "holograms": true})
    }

    #[test]
    fn a_value_from_a_newer_version_costs_only_that_one_setting() {
        let s = Settings::from_value(from_a_newer_version());
        assert_eq!(s, Settings { autoplay_next: false, watched_percent: 80, ..Settings::default() });
        assert_eq!(Settings::from_value(serde_json::json!(null)), Settings::default());
        let all = Settings { theme: Theme::Light, max_bitrate_mbps: Some(5), ..Settings::default() };
        assert_eq!(Settings::from_value(serde_json::to_value(&all).unwrap()), all);
    }

    #[tokio::test]
    async fn saving_one_setting_leaves_what_a_pull_just_changed() {
        let core = crate::profiles::tests::core().await;
        let shown = core.settings().await.unwrap(); // what the settings screen has
        let record = |field: &str, value: serde_json::Value| nimbus_sync_protocol::Record::Preference {
            key: format!("{SETTINGS_KEY}.{field}"),
            value,
            at: chrono::Utc::now(),
            revision: 1,
            profile: None,
        };
        let pulled = [record("theme", "light".into()), record("watchedPercent", 75.into()), record("autoplayNext", "sometimes".into())];
        core.store.lock().apply_sync_records(&pulled, SETTINGS_KEY).unwrap();

        let saved = core.set_settings(Settings { watched_percent: 60, audio_downmix: true, ..shown }).await.unwrap();
        assert_eq!((saved.theme, saved.watched_percent, saved.audio_downmix), (Theme::Light, 60, true));
        assert_eq!(core.settings().await.unwrap(), saved);
        let store = core.store.lock();
        let stored: serde_json::Value = store.get_pref(SETTINGS_KEY).unwrap().unwrap();
        assert_eq!(stored["autoplayNext"], "sometimes", "a newer version's value survives too");
        let sent: Vec<String> = store.pending_outbox(10).unwrap().into_iter().map(|e| e.entity_id).collect();
        assert_eq!(sent, ["settings.watchedPercent"], "one operation, for the one synced field the user changed");
    }

    #[tokio::test]
    async fn the_app_starts_and_works_with_settings_from_a_newer_version() {
        let mut store = Store::open_in_memory().unwrap();
        store.set_pref(SETTINGS_KEY, &from_a_newer_version(), false).unwrap();
        let theme = stored_sync_fields(&store).unwrap().into_iter().find(|(k, _)| k == "theme").unwrap();
        assert_eq!(theme.1, "sepia", "uploading everything doesn't turn it into this version's default");
        let core = AppCore::with_store(store, std::env::temp_dir().join(format!("nimbus-test-{}", uuid::Uuid::new_v4())), |_| {
            crate::profiles::tests::silent()
        })
        .await
        .unwrap();
        let s = core.settings().await.unwrap();
        assert!(!s.autoplay_next);
        core.set_settings(Settings { watched_percent: 70, ..s }).await.unwrap();
        assert_eq!(core.settings().await.unwrap().watched_percent, 70);
    }

    #[test]
    fn torrent_bind_precedence_and_validation() {
        let saved_on = TorrentBindConfig { enabled: true, adapter: Some("wgpia0".into()) };
        let saved_off = TorrentBindConfig { enabled: false, adapter: Some("wgpia0".into()) };
        assert_eq!(resolve_torrent_bind_device(Some("wg0"), &saved_on), Some("wg0".into()));
        assert_eq!(resolve_torrent_bind_device(Some("  wg0  "), &saved_off), Some("wg0".into()));
        assert_eq!(resolve_torrent_bind_device(Some("  "), &saved_on), Some("wgpia0".into()));
        assert_eq!(resolve_torrent_bind_device(None, &saved_on), Some("wgpia0".into()));
        assert_eq!(resolve_torrent_bind_device(None, &saved_off), None);
        assert!(normalize_bind_adapter(Some("wgpia0\n".into())).is_err());
        assert!(normalize_bind_adapter(Some("x".repeat(300))).is_err());
        assert_eq!(normalize_bind_adapter(Some("  utun4  ".into())).unwrap(), Some("utun4".into()));
        assert_eq!(normalize_bind_adapter(Some("   ".into())).unwrap(), None);
    }

    #[tokio::test]
    async fn torrent_bind_persists_locally_never_syncs_and_resets_running_engine() {
        use crate::{TorrentBackend, TorrentRequest, TorrentStream};
        use futures::future::BoxFuture;
        use std::sync::atomic::{AtomicUsize, Ordering as AOrd};

        struct CountingBackend {
            shutdowns: Arc<AtomicUsize>,
        }
        impl TorrentBackend for CountingBackend {
            fn open<'a>(&'a self, _: TorrentRequest) -> BoxFuture<'a, Result<TorrentStream, String>> {
                Box::pin(async { Err("unused".into()) })
            }
            fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
                Box::pin(async {})
            }
            fn shutdown<'a>(&'a self) -> BoxFuture<'a, ()> {
                let s = self.shutdowns.clone();
                Box::pin(async move {
                    s.fetch_add(1, AOrd::SeqCst);
                })
            }
        }

        let core = crate::profiles::tests::core().await;
        // Skip assertions that depend on unset env var if test runner has NIMBUS_TORRENT_BIND set.
        if torrent_bind_env_override().is_some() {
            return;
        }
        let shutdowns = Arc::new(AtomicUsize::new(0));
        let seen_adapters: Arc<Mutex<Vec<Option<String>>>> = Arc::new(Mutex::new(Vec::new()));
        let weak_core = Arc::downgrade(&core);
        let s_clone = shutdowns.clone();
        let a_clone = seen_adapters.clone();
        core.set_torrent_factory(Arc::new(move || {
            let bind = weak_core.upgrade().and_then(|c| c.effective_torrent_bind_device());
            a_clone.lock().push(bind.clone());
            let s = s_clone.clone();
            Box::pin(async move {
                if bind.as_deref() == Some("disconnected_vpn0") {
                    return Err("VPN adapter 'disconnected_vpn0' is unavailable or disconnected".into());
                }
                Ok(Arc::new(CountingBackend { shutdowns: s }) as Arc<dyn TorrentBackend>)
            })
        }));

        // Default is Off (unbound).
        let st = core.torrent_bind_status().await.unwrap();
        assert!(!st.enabled);
        assert_eq!(st.saved_adapter, None);
        assert_eq!(st.effective_adapter, None);

        // Start unbound engine lazily.
        core.ensure_torrent().await;
        assert!(core.torrent_backend().is_some());
        assert_eq!(*seen_adapters.lock(), vec![None]);

        // Enabling VPN binding persists locally (zero sync outbox entries) and shuts down the old engine.
        let st = core.set_torrent_bind(true, Some("wgpia0".into())).await.unwrap();
        assert!(st.enabled);
        assert_eq!(st.saved_adapter.as_deref(), Some("wgpia0"));
        assert_eq!(st.effective_adapter.as_deref(), Some("wgpia0"));
        assert_eq!(shutdowns.load(AOrd::SeqCst), 1);
        assert!(core.torrent_backend().is_none());
        assert!(core.store.lock().pending_outbox(10).unwrap().is_empty(), "torrent_bind must never sync");

        // Next lazy start picks up the new adapter.
        core.ensure_torrent().await;
        assert!(core.torrent_backend().is_some());
        assert_eq!(*seen_adapters.lock(), vec![None, Some("wgpia0".into())]);

        // Switching to a disconnected adapter shuts down the old engine and surfaces a fail-closed error.
        core.set_torrent_bind(true, Some("disconnected_vpn0".into())).await.unwrap();
        assert_eq!(shutdowns.load(AOrd::SeqCst), 2);
        core.ensure_torrent().await;
        assert!(core.torrent_backend().is_none());
        assert!(core.torrent_start_error().is_some_and(|e| e.contains("disconnected_vpn0")));

        // Toggling binding off remembers the adapter while unbinding and clearing the start error.
        let st = core.set_torrent_bind(false, Some("disconnected_vpn0".into())).await.unwrap();
        assert!(!st.enabled);
        assert_eq!(st.saved_adapter.as_deref(), Some("disconnected_vpn0"));
        assert_eq!(st.effective_adapter, None);
        assert!(core.torrent_start_error().is_none());
    }

    #[tokio::test]
    async fn torrent_bind_without_an_adapter_is_refused_and_a_saved_one_blocks_torrents() {
        use std::sync::atomic::{AtomicUsize, Ordering as AOrd};

        if torrent_bind_env_override().is_some() {
            return;
        }
        let core = crate::profiles::tests::core().await;
        for none in [None, Some(String::new()), Some("  ".into())] {
            assert!(core.set_torrent_bind(true, none).await.is_err());
        }
        assert!(!core.torrent_bind_status().await.unwrap().enabled, "nothing was saved");

        // As an older version could save it.
        let saved = TorrentBindConfig { enabled: true, adapter: None };
        core.db(move |s| s.set_pref(TORRENT_BIND_KEY, &saved, false)).await.unwrap();
        assert!(core.torrent_bind_status().await.unwrap().enabled);
        let starts = Arc::new(AtomicUsize::new(0));
        let s = starts.clone();
        core.set_torrent_factory(Arc::new(move || {
            s.fetch_add(1, AOrd::SeqCst);
            Box::pin(async { Err("started".into()) })
        }));
        core.ensure_torrent().await;
        assert_eq!(starts.load(AOrd::SeqCst), 0, "the engine must not start unbound");
        assert!(core.torrent_start_error().is_some_and(|e| e.contains("blocked")));

        // Turning it off, or choosing an adapter, lets it start.
        core.set_torrent_bind(false, None).await.unwrap();
        core.ensure_torrent().await;
        assert_eq!(starts.load(AOrd::SeqCst), 1);
        core.set_torrent_bind(true, Some("wgpia0".into())).await.unwrap();
        core.ensure_torrent().await;
        assert_eq!(starts.load(AOrd::SeqCst), 2);
    }

    #[test]
    fn an_environment_adapter_stands_in_for_a_missing_saved_one() {
        let saved = TorrentBindConfig { enabled: true, adapter: Some(" ".into()) };
        assert!(bind_lacks_adapter(None, &saved));
        assert!(!bind_lacks_adapter(Some("wg0"), &saved));
        assert!(!bind_lacks_adapter(None, &TorrentBindConfig::default()));
    }

    #[tokio::test]
    async fn stale_bound_adapter_auto_restarts_fails_closed_and_resets_on_refresh() {
        use crate::{AdapterHealth, TorrentBackend, TorrentRequest, TorrentStream};
        use futures::future::BoxFuture;
        use std::sync::atomic::{AtomicUsize, Ordering as AOrd};

        struct HealthBackend {
            id: usize,
            health: Arc<Mutex<AdapterHealth>>,
            shutdowns: Arc<AtomicUsize>,
        }
        impl TorrentBackend for HealthBackend {
            fn open<'a>(&'a self, _: TorrentRequest) -> BoxFuture<'a, Result<TorrentStream, String>> {
                Box::pin(async { Err("unused".into()) })
            }
            fn check_bound_adapter(&self) -> AdapterHealth {
                self.health.lock().clone()
            }
            fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
                Box::pin(async {})
            }
            fn shutdown<'a>(&'a self) -> BoxFuture<'a, ()> {
                let s = self.shutdowns.clone();
                let _ = self.id;
                Box::pin(async move {
                    s.fetch_add(1, AOrd::SeqCst);
                })
            }
        }

        let core = crate::profiles::tests::core().await;
        let starts = Arc::new(AtomicUsize::new(0));
        let shutdowns = Arc::new(AtomicUsize::new(0));
        let health = Arc::new(Mutex::new(AdapterHealth::Healthy));

        let starts_c = starts.clone();
        let shutdowns_c = shutdowns.clone();
        let health_c = health.clone();
        core.set_torrent_factory(Arc::new(move || {
            let id = starts_c.fetch_add(1, AOrd::SeqCst) + 1;
            let s = shutdowns_c.clone();
            let h = health_c.clone();
            // Fresh engine starts healthy on the new adapter.
            *h.lock() = AdapterHealth::Healthy;
            Box::pin(async move { Ok(Arc::new(HealthBackend { id, health: h, shutdowns: s }) as Arc<dyn TorrentBackend>) })
        }));

        // Initial start.
        core.ensure_torrent().await;
        assert_eq!(starts.load(AOrd::SeqCst), 1);
        assert_eq!(shutdowns.load(AOrd::SeqCst), 0);

        // Healthy adapter: ensure_torrent reuses the engine; Refresh does not reset it.
        core.ensure_torrent().await;
        assert_eq!(starts.load(AOrd::SeqCst), 1);
        assert!(!core.reset_torrent_engine_if_stale().await);
        assert_eq!(shutdowns.load(AOrd::SeqCst), 0);

        // VPN reconnects with a new if_index/IP -> ensure_torrent shuts down stale engine and restarts.
        *health.lock() = AdapterHealth::Changed { adapter: "wgpia0".into() };
        core.ensure_torrent().await;
        assert_eq!(shutdowns.load(AOrd::SeqCst), 1);
        assert_eq!(starts.load(AOrd::SeqCst), 2);
        assert!(core.torrent_backend().is_some());
        assert!(core.torrent_start_error().is_none());

        // VPN disconnects -> ensure_torrent shuts down stale engine and fails closed.
        *health.lock() = AdapterHealth::Disconnected { adapter: "wgpia0".into() };
        core.ensure_torrent().await;
        assert_eq!(shutdowns.load(AOrd::SeqCst), 2);
        assert_eq!(starts.load(AOrd::SeqCst), 2);
        assert!(core.torrent_backend().is_none());
        let err = core.torrent_start_error().expect("expected fail-closed error");
        assert!(err.contains("wgpia0") && err.contains("disconnected"), "unexpected error: {err}");

        // Refresh clears the cached start error and returns true.
        assert!(core.reset_torrent_engine_if_stale().await);
        assert!(core.torrent_start_error().is_none());

        // Start fresh, then simulate adapter change before clicking Refresh -> Refresh resets the stale engine.
        core.ensure_torrent().await;
        assert_eq!(starts.load(AOrd::SeqCst), 3);
        *health.lock() = AdapterHealth::Changed { adapter: "wgpia0".into() };
        assert!(core.reset_torrent_engine_if_stale().await);
        assert_eq!(shutdowns.load(AOrd::SeqCst), 3);
        assert!(core.torrent_backend().is_none());
    }
}
