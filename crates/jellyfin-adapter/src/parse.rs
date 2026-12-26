//! Wire format parsing and domain mapping for Jellyfin API responses.

use nimbus_domain::limits::{self, clean_text};
use nimbus_domain::{
    HttpHeader, MediaDetails, MediaId, MediaSummary, MediaType, PosterShape, StreamDescriptor, StreamSource, SubtitleDescriptor, Video,
};
use nimbus_provider_api::{
    CatalogDef, ProviderManifest, ProviderProtocol, Resource, ResourceDef, encode_component, sanitize_http_url, sanitize_image_url,
};
use serde::Deserialize;
use std::collections::BTreeMap;
use url::Url;

const TICKS_PER_MINUTE: u64 = 600_000_000;

// ───────────────────────────── wire models ─────────────────────────────

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WireSystemInfo {
    pub id: Option<String>,
    pub server_name: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WireUser {
    pub id: String,
    pub name: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WireAuthResponse {
    pub user: WireUser,
    pub access_token: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WireItemsResponse {
    #[serde(default)]
    pub items: Vec<WireBaseItem>,
    pub total_record_count: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WireBaseItem {
    pub id: String,
    pub name: Option<String>,
    #[serde(rename = "Type")]
    pub item_type: Option<String>,
    pub collection_type: Option<String>,
    pub overview: Option<String>,
    pub production_year: Option<u16>,
    pub premiere_date: Option<String>,
    pub community_rating: Option<f32>,
    #[serde(default)]
    pub genres: Vec<String>,
    pub run_time_ticks: Option<u64>,
    #[serde(default)]
    pub provider_ids: BTreeMap<String, String>,
    #[serde(default)]
    pub people: Vec<WirePerson>,
    pub parent_index_number: Option<u32>,
    pub index_number: Option<u32>,
    pub series_name: Option<String>,
    #[serde(default)]
    pub media_sources: Vec<WireMediaSource>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WirePerson {
    pub name: Option<String>,
    #[serde(rename = "Type")]
    pub person_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WireMediaSource {
    pub id: Option<String>,
    pub name: Option<String>,
    pub path: Option<String>,
    pub container: Option<String>,
    pub size: Option<u64>,
    pub bitrate: Option<u64>,
    pub supports_direct_play: Option<bool>,
    #[serde(default)]
    pub media_streams: Vec<WireMediaStream>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct WireMediaStream {
    pub index: Option<u32>,
    #[serde(rename = "Type")]
    pub stream_type: Option<String>,
    pub codec: Option<String>,
    pub display_title: Option<String>,
    pub title: Option<String>,
    pub language: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_range: Option<String>,
    pub video_range_type: Option<String>,
    pub profile: Option<String>,
    pub channels: Option<u32>,
    pub channel_layout: Option<String>,
    pub is_external: Option<bool>,
    pub is_text_subtitle_stream: Option<bool>,
    pub delivery_url: Option<String>,
}

// ───────────────────────────── helpers ─────────────────────────────

/// Build a stable, safe provider ID for a Jellyfin server.
pub fn provider_id_for_server(server_id: &str) -> String {
    let cleaned: String = server_id.trim().to_ascii_lowercase().chars().filter(|c| c.is_ascii_alphanumeric()).take(48).collect();
    if cleaned.is_empty() { "jellyfin.server".to_owned() } else { format!("jellyfin.{cleaned}") }
}

/// Extract canonical alternate IDs from Jellyfin's `ProviderIds` map (`Imdb`, `Tmdb`, `Tvdb`).
pub fn extract_alternate_ids(provider_ids: &BTreeMap<String, String>) -> Vec<MediaId> {
    let mut out = Vec::new();
    for (k, raw) in provider_ids {
        let val = raw.trim();
        if val.is_empty() {
            continue;
        }
        let id = match k.to_ascii_lowercase().as_str() {
            "imdb" => MediaId::imdb(val).ok(),
            "tmdb" => MediaId::new("tmdb", val).ok(),
            "tvdb" => MediaId::new("tvdb", val).ok(),
            _ => None,
        };
        if let Some(id) = id
            && !out.contains(&id)
        {
            out.push(id);
        }
    }
    out
}

/// Build a Jellyfin image URL (primary poster or backdrop). Does not embed the API key so artwork stays secret-free.
fn image_url(base: &Url, item_id: &str, kind: &str, query: &str) -> Option<String> {
    let base_str = base.as_str().trim_end_matches('/');
    let raw = format!("{base_str}/Items/{}/Images/{kind}?{query}", encode_component(item_id));
    sanitize_image_url(Some(&raw))
}

fn release_year(item: &WireBaseItem) -> Option<String> {
    if let Some(y) = item.production_year.filter(|&y| (1880..=2100).contains(&y)) {
        return Some(y.to_string());
    }
    let d = item.premiere_date.as_deref()?;
    let year = d.get(..4)?;
    (year.len() == 4 && year.bytes().all(|b| b.is_ascii_digit())).then(|| year.to_owned())
}

fn opt_text(raw: Option<&str>, max: usize) -> Option<String> {
    let s = clean_text(raw?, max);
    (!s.is_empty()).then_some(s)
}

fn runtime_string(ticks: Option<u64>) -> Option<String> {
    let mins = ticks? / TICKS_PER_MINUTE;
    (mins > 0).then(|| format!("{mins} min"))
}

fn media_type_of_item(item: &WireBaseItem) -> Option<MediaType> {
    match item.item_type.as_deref()?.to_ascii_lowercase().as_str() {
        "movie" => Some(MediaType::Movie),
        "series" => Some(MediaType::Series),
        "episode" => Some(MediaType::Episode),
        _ => None,
    }
}

fn file_basename(path: &str) -> Option<String> {
    let name = path.rsplit(['/', '\\']).next()?.trim();
    (!name.is_empty()).then(|| clean_text(name, 300))
}

// ───────────────────────────── manifest / catalog ─────────────────────────────

pub fn build_manifest(server_id: &str, server_name: &str, version: &str, views: &[WireBaseItem]) -> ProviderManifest {
    let id = provider_id_for_server(server_id);
    let name = opt_text(Some(server_name), 100).unwrap_or_else(|| "Jellyfin".to_owned());
    let version = opt_text(Some(version), 32).unwrap_or_else(|| "1.0.0".to_owned());

    let mut types = Vec::new();
    let mut catalogs = Vec::new();
    for view in views.iter().take(50) {
        let media_type = match view.collection_type.as_deref().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("movies") => MediaType::Movie,
            Some("tvshows") => MediaType::Series,
            _ => continue,
        };
        if !types.contains(&media_type) {
            types.push(media_type);
        }
        let cat_name = opt_text(view.name.as_deref(), 100).unwrap_or_else(|| match media_type {
            MediaType::Movie => "Movies".to_owned(),
            _ => "TV Shows".to_owned(),
        });
        catalogs.push(CatalogDef {
            id: clean_text(&view.id, 128),
            media_type,
            name: cat_name,
            supports_search: true,
            search_only: false,
            supports_skip: true,
            genres: vec![],
            genre_required: false,
        });
    }

    if types.is_empty() {
        types = vec![MediaType::Movie, MediaType::Series];
    }

    let resources = vec![
        ResourceDef { resource: Resource::Catalog, types: types.clone(), id_prefixes: None },
        ResourceDef { resource: Resource::Meta, types: types.clone(), id_prefixes: None },
        ResourceDef {
            resource: Resource::Stream,
            types: types.iter().copied().chain(std::iter::once(MediaType::Episode)).collect::<Vec<_>>(),
            id_prefixes: None,
        },
        ResourceDef {
            resource: Resource::Subtitles,
            types: types.iter().copied().chain(std::iter::once(MediaType::Episode)).collect::<Vec<_>>(),
            id_prefixes: None,
        },
    ];

    ProviderManifest {
        id,
        version,
        name,
        description: Some("Personal Jellyfin media server (direct play)".to_owned()),
        logo: None,
        protocol: ProviderProtocol::Jellyfin,
        types,
        resources,
        catalogs,
        expiring_urls: false,
        requires_auth: true,
    }
}

// ───────────────────────────── items / details ─────────────────────────────

pub fn parse_summary(base: &Url, provider_id: &str, item: &WireBaseItem) -> Option<MediaSummary> {
    let media_type = media_type_of_item(item)?;
    let name = opt_text(item.name.as_deref(), limits::MAX_NAME_LEN)?;
    let id = MediaId::new("jellyfin", item.id.trim()).ok()?;
    let genres = item.genres.iter().map(|g| clean_text(g, 40)).filter(|g| !g.is_empty()).take(limits::MAX_GENRES).collect();
    Some(MediaSummary {
        id,
        media_type,
        name,
        poster: image_url(base, &item.id, "Primary", "maxHeight=600"),
        poster_shape: if media_type == MediaType::Episode { PosterShape::Landscape } else { PosterShape::Poster },
        release_info: release_year(item),
        rating: item.community_rating.filter(|r| (0.0..=10.0).contains(r)),
        genres,
        description: opt_text(item.overview.as_deref(), 600),
        provider_id: provider_id.to_owned(),
        alternate_ids: extract_alternate_ids(&item.provider_ids),
        epg_now: None,
        epg_next: None,
    })
}

pub fn parse_video(base: &Url, item: &WireBaseItem) -> Option<Video> {
    let id = item.id.trim();
    if id.is_empty() || id.len() > limits::MAX_ID_LEN || id.chars().any(char::is_control) {
        return None;
    }
    let title = opt_text(item.name.as_deref(), limits::MAX_NAME_LEN).unwrap_or_else(|| id.to_owned());
    Some(Video {
        id: id.to_owned(),
        title,
        season: item.parent_index_number,
        episode: item.index_number,
        released: opt_text(item.premiere_date.as_deref(), 40),
        thumbnail: image_url(base, id, "Primary", "maxWidth=640"),
        overview: opt_text(item.overview.as_deref(), 2_000),
    })
}

pub fn parse_details(base: &Url, provider_id: &str, item: &WireBaseItem, episodes: &[WireBaseItem]) -> Option<MediaDetails> {
    let s = parse_summary(base, provider_id, item)?;
    let mut cast = Vec::new();
    let mut directors = Vec::new();
    for p in &item.people {
        let Some(name) = opt_text(p.name.as_deref(), 80) else { continue };
        match p.person_type.as_deref().map(|t| t.to_ascii_lowercase()).as_deref() {
            Some("director") if directors.len() < 10 && !directors.contains(&name) => directors.push(name),
            Some("actor") if cast.len() < limits::MAX_CAST && !cast.contains(&name) => cast.push(name),
            _ => {}
        }
    }
    let mut videos: Vec<Video> = episodes.iter().take(limits::MAX_VIDEOS).filter_map(|ep| parse_video(base, ep)).collect();
    videos.sort_by_key(|v| (v.season.unwrap_or(u32::MAX), v.episode.unwrap_or(u32::MAX)));
    Some(MediaDetails {
        id: s.id,
        media_type: s.media_type,
        name: s.name,
        poster: s.poster,
        poster_shape: s.poster_shape,
        background: image_url(base, &item.id, "Backdrop", "maxWidth=1920"),
        logo: image_url(base, &item.id, "Logo", "maxWidth=800"),
        description: opt_text(item.overview.as_deref(), limits::MAX_DESCRIPTION_LEN),
        release_info: s.release_info,
        runtime: runtime_string(item.run_time_ticks),
        rating: s.rating,
        genres: s.genres,
        cast,
        directors,
        videos,
        provider_id: provider_id.to_owned(),
        alternate_ids: s.alternate_ids,
    })
}

// ───────────────────────────── streams & subtitles ─────────────────────────────

fn resolution_label_from_video(v: &WireMediaStream) -> Option<&'static str> {
    let h = v.height.unwrap_or(0);
    let w = v.width.unwrap_or(0);
    if w >= 3200 || h >= 1800 {
        Some("2160p")
    } else if w >= 1800 || h >= 900 {
        Some("1080p")
    } else if w >= 1200 || h >= 600 {
        Some("720p")
    } else if h > 0 {
        Some("480p")
    } else {
        None
    }
}

fn codec_label(raw: Option<&str>) -> Option<&'static str> {
    match raw?.trim().to_ascii_lowercase().as_str() {
        "hevc" | "h265" | "h.265" => Some("HEVC"),
        "h264" | "h.264" | "avc" => Some("H.264"),
        "av1" => Some("AV1"),
        _ => None,
    }
}

fn audio_label(a: &WireMediaStream) -> Option<String> {
    let mut parts = Vec::new();
    let display = a.display_title.as_deref().unwrap_or("").to_ascii_lowercase();
    let codec = a.codec.as_deref().unwrap_or("").to_ascii_lowercase();
    match codec.as_str() {
        "truehd" => parts.push("TrueHD"),
        "dts" if display.contains("dts-hd") || a.profile.as_deref().is_some_and(|p| p.to_ascii_lowercase().contains("hd")) => {
            parts.push("DTS-HD")
        }
        "dts" => parts.push("DTS"),
        "eac3" | "ec-3" => parts.push("DDP"),
        "ac3" => parts.push("AC3"),
        "aac" => parts.push("AAC"),
        "opus" => parts.push("Opus"),
        "flac" => parts.push("FLAC"),
        _ => {}
    }
    match a.channels {
        Some(8..) => parts.push("7.1"),
        Some(6..=7) => parts.push("5.1"),
        Some(2) => parts.push("2.0"),
        _ => {}
    }
    if display.contains("atmos") {
        parts.push("Atmos");
    }
    if parts.is_empty() {
        return opt_text(a.display_title.as_deref(), 60);
    }
    Some(parts.join(" "))
}

fn format_size(bytes: u64) -> String {
    if bytes >= 1_073_741_824 {
        format!("{:.1} GB", bytes as f64 / 1_073_741_824.0)
    } else {
        format!("{:.0} MB", bytes as f64 / 1_048_576.0)
    }
}

fn subtitle_ext(codec: Option<&str>) -> &'static str {
    match codec.unwrap_or("").trim().to_ascii_lowercase().as_str() {
        "ass" => "ass",
        "ssa" => "ssa",
        "webvtt" | "vtt" => "vtt",
        "sub" | "srt" | "subrip" => "srt",
        _ => "srt",
    }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str().map(str::to_ascii_lowercase) == b.host_str().map(str::to_ascii_lowercase)
        && a.port_or_known_default() == b.port_or_known_default()
}

pub fn parse_subtitles(
    base: &Url,
    api_key: &str,
    device_id: &str,
    provider_id: &str,
    item_id: &str,
    media_source_id: &str,
    streams: &[WireMediaStream],
) -> Vec<SubtitleDescriptor> {
    let base_str = base.as_str().trim_end_matches('/');
    let auth_hdr = HttpHeader { name: "Authorization".to_owned(), value: crate::media_browser_auth_value(device_id, Some(api_key)) };
    let mut out = Vec::new();
    for (pos, ms) in streams.iter().enumerate() {
        if !ms.stream_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("subtitle")) {
            continue;
        }
        let external = ms.is_external.unwrap_or(false);
        let text_sub = ms.is_text_subtitle_stream.unwrap_or(true);
        let url_raw = if let Some(delivery) = ms.delivery_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if delivery.starts_with("http://") || delivery.starts_with("https://") {
                delivery.to_owned()
            } else if delivery.starts_with("//") {
                match base.join(delivery) {
                    Ok(u) => u.to_string(),
                    Err(_) => continue,
                }
            } else {
                let sep = if delivery.starts_with('/') { "" } else { "/" };
                format!("{base_str}{sep}{delivery}")
            }
        } else if external || text_sub {
            let idx = ms.index.unwrap_or(pos as u32);
            let ext = subtitle_ext(ms.codec.as_deref());
            format!("{base_str}/Videos/{}/{}/Subtitles/{idx}/0/Stream.{ext}", encode_component(item_id), encode_component(media_source_id),)
        } else {
            continue;
        };
        let Some(url) = sanitize_http_url(Some(&url_raw)) else { continue };
        let Ok(parsed) = Url::parse(&url) else { continue };
        // Only send Jellyfin credentials to the configured Jellyfin server origin; never leak auth to third-party URLs.
        let headers = if same_origin(base, &parsed) { vec![auth_hdr.clone()] } else { Vec::new() };
        let lang = opt_text(ms.language.as_deref(), 16).map(|l| l.to_ascii_lowercase()).unwrap_or_else(|| "und".to_owned());
        let label = opt_text(ms.display_title.as_deref(), 80).or_else(|| opt_text(ms.title.as_deref(), 80));
        let idx = ms.index.unwrap_or(pos as u32);
        out.push(SubtitleDescriptor {
            id: format!("{provider_id}-{item_id}-{media_source_id}-{idx}"),
            url,
            lang,
            label,
            provider_id: provider_id.to_owned(),
            headers,
        });
        if out.len() >= limits::MAX_SUBTITLES {
            break;
        }
    }
    out
}

pub fn parse_direct_play_streams(
    base: &Url,
    api_key: &str,
    device_id: &str,
    provider_id: &str,
    provider_name: &str,
    item: &WireBaseItem,
) -> Vec<StreamDescriptor> {
    let base_str = base.as_str().trim_end_matches('/');
    let auth_hdr = HttpHeader { name: "Authorization".to_owned(), value: crate::media_browser_auth_value(device_id, Some(api_key)) };
    let mut out = Vec::new();
    for source in &item.media_sources {
        let ms_id = source.id.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(item.id.trim());
        let url_raw =
            format!("{base_str}/Videos/{}/stream?static=true&MediaSourceId={}", encode_component(item.id.trim()), encode_component(ms_id),);
        let Some(url) = sanitize_http_url(Some(&url_raw)) else { continue };

        let video = source.media_streams.iter().find(|s| s.stream_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("video")));
        let res = video.and_then(resolution_label_from_video);

        let mut name_lines = vec![provider_name.to_owned()];
        if let Some(r) = res {
            name_lines.push(r.to_owned());
        } else {
            name_lines.push("Direct Play".to_owned());
        }

        let mut desc_parts = vec!["Direct Play".to_owned()];
        if let Some(container) = source.container.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            desc_parts.push(container.to_ascii_uppercase());
        }
        if let Some(r) = res {
            desc_parts.push(r.to_owned());
        }
        if let Some(v) = video {
            if let Some(c) = codec_label(v.codec.as_deref()) {
                desc_parts.push(c.to_owned());
            }
            let vr = v.video_range.as_deref().unwrap_or("").to_ascii_uppercase();
            let vrt = v.video_range_type.as_deref().unwrap_or("").to_ascii_uppercase();
            if vrt.contains("DOVI") || vrt.contains("DOLBY") {
                desc_parts.push("DV".to_owned());
            }
            if vrt.contains("HDR10+") || vrt.contains("HDR10PLUS") {
                desc_parts.push("HDR10+".to_owned());
            } else if vrt.contains("HDR") || vr == "HDR" {
                desc_parts.push("HDR10".to_owned());
            }
        }
        let audio_streams: Vec<&WireMediaStream> =
            source.media_streams.iter().filter(|s| s.stream_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("audio"))).collect();
        if let Some(primary_audio) = audio_streams.first() {
            if let Some(al) = audio_label(primary_audio) {
                desc_parts.push(al);
            }
            if let Some(lang) = opt_text(primary_audio.language.as_deref(), 16) {
                desc_parts.push(lang.to_ascii_uppercase());
            }
        }
        if audio_streams.len() > 1 {
            desc_parts.push("MULTI".to_owned());
        }
        let size_bytes = source.size.filter(|&n| n > 0);
        if let Some(bytes) = size_bytes {
            desc_parts.push(format_size(bytes));
        }

        let filename = source.path.as_deref().and_then(file_basename).or_else(|| opt_text(source.name.as_deref(), 300));
        let subtitles = parse_subtitles(base, api_key, device_id, provider_id, item.id.trim(), ms_id, &source.media_streams);

        out.push(StreamDescriptor {
            provider_id: provider_id.to_owned(),
            provider_name: provider_name.to_owned(),
            source: StreamSource::Url { url },
            name: Some(name_lines.join("\n")),
            description: Some(desc_parts.join(" · ")),
            filename,
            size_bytes,
            binge_group: Some(format!("{provider_id}-direct")),
            headers: vec![auth_hdr.clone()],
            expires: false,
            subtitles,
        });
    }
    out
}

/// Extract `(season, episode)` from a Stremio-style episode video id (`tt0903747:1:2`, `tmdb:1396:1:2`, etc.).
pub fn parse_season_episode(video_id: &str) -> Option<(u32, u32)> {
    let mut parts = video_id.trim().rsplit(':');
    let ep: u32 = parts.next()?.parse().ok()?;
    let season: u32 = parts.next()?.parse().ok()?;
    Some((season, ep))
}

/// Format a `MediaId` as Jellyfin's `AnyProviderIdEquals` value (`Imdb.tt0133093`, `Tmdb.603`, `Tvdb.81189`).
pub fn to_jellyfin_provider_id(id: &MediaId) -> Option<String> {
    let prefix = match id.namespace() {
        "imdb" => "Imdb",
        "tmdb" => "Tmdb",
        "tvdb" => "Tvdb",
        _ => return None,
    };
    Some(format!("{prefix}.{}", id.value()))
}
