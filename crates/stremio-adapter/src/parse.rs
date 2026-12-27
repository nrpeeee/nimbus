//! Lenient-but-bounded conversion of Stremio JSON into domain types.

use nimbus_domain::limits::{self, clean_text};
use nimbus_domain::{
    MediaDetails, MediaId, MediaSummary, MediaType, PosterShape, ProgramSlot, StreamDescriptor, StreamSource, SubtitleDescriptor, Video,
};
use nimbus_provider_api::{
    CatalogDef, ProviderError, ProviderManifest, ProviderProtocol, Resource, ResourceDef, clean_headers, sanitize_http_url,
    sanitize_image_url,
};
use serde_json::Value;

const MAX_CATALOGS: usize = 100;

fn str_of<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v.get(key)?.as_str()
}

fn text(v: &Value, key: &str, max: usize) -> Option<String> {
    let s = clean_text(str_of(v, key)?, max);
    (!s.is_empty()).then_some(s)
}

/// A string, or a number rendered as a string (`releaseInfo: 1999`).
fn loose_text(v: &Value, key: &str, max: usize) -> Option<String> {
    match v.get(key)? {
        Value::String(s) => Some(clean_text(s, max)).filter(|s| !s.is_empty()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn string_list(v: &Value, key: &str, max_items: usize, max_len: usize) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).map(|s| clean_text(s, max_len)).filter(|s| !s.is_empty()).take(max_items).collect())
        .unwrap_or_default()
}

fn media_type(v: &Value) -> Option<MediaType> {
    str_of(v, "type")?.parse().ok()
}

fn rating(v: &Value) -> Option<f32> {
    let r = match v.get("imdbRating")? {
        Value::String(s) => s.trim().parse::<f32>().ok()?,
        Value::Number(n) => n.as_f64()? as f32,
        _ => return None,
    };
    (0.0..=10.0).contains(&r).then_some(r)
}

fn small_u32(v: &Value, key: &str) -> Option<u32> {
    match v.get(key)? {
        Value::Number(n) => n.as_u64().filter(|n| *n <= 100_000).map(|n| n as u32),
        Value::String(s) => s.trim().parse().ok().filter(|n| *n <= 100_000),
        _ => None,
    }
}

fn valid_provider_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// A stream, subtitle or page address: the scheme is checked here, where it leads by the network policy.
fn http_url(raw: Option<&str>) -> Option<String> {
    sanitize_http_url(raw)
}

/// Artwork the UI will load: also refuses cloud-metadata hosts and credentials.
fn art_url(raw: Option<&str>) -> Option<String> {
    sanitize_image_url(raw)
}

// ───────────────────────────── manifest ─────────────────────────────

pub fn parse_manifest(v: &Value) -> Result<ProviderManifest, ProviderError> {
    if !v.is_object() {
        return Err(ProviderError::NotAManifest("expected a JSON object".into()));
    }
    let id = str_of(v, "id").ok_or_else(|| ProviderError::NotAManifest("missing id".into()))?;
    if !valid_provider_id(id) {
        return Err(ProviderError::NotAManifest("id must be 1–128 characters of letters, digits, '.', '_' or '-'".into()));
    }
    let name = text(v, "name", 100).ok_or_else(|| ProviderError::NotAManifest("missing name".into()))?;
    let version = loose_text(v, "version", 32).ok_or_else(|| ProviderError::NotAManifest("missing version".into()))?;

    let types: Vec<MediaType> = string_list(v, "types", 16, 32).iter().filter_map(|t| t.parse().ok()).collect();
    let top_prefixes = v.get("idPrefixes").and_then(Value::as_array).map(|_| string_list(v, "idPrefixes", 64, 64));

    let mut resources = Vec::new();
    for r in v.get("resources").and_then(Value::as_array).into_iter().flatten().take(16) {
        let (name, rtypes, prefixes) = match r {
            Value::String(s) => (s.as_str(), types.clone(), top_prefixes.clone()),
            Value::Object(_) => {
                let Some(n) = str_of(r, "name") else { continue };
                // No `types` (or an empty list) inherits the manifest's. A list naming only types Nimbus doesn't
                // handle (`["podcast"]`) must not be widened to everything the manifest declares: skip the resource.
                let declared = string_list(r, "types", 16, 32);
                let rt: Vec<MediaType> = declared.iter().filter_map(|t| t.parse().ok()).collect();
                if rt.is_empty() && !declared.is_empty() {
                    continue;
                }
                let p = r
                    .get("idPrefixes")
                    .and_then(Value::as_array)
                    .map(|_| string_list(r, "idPrefixes", 64, 64))
                    .or_else(|| top_prefixes.clone());
                (n, if rt.is_empty() { types.clone() } else { rt }, p)
            }
            _ => continue,
        };
        let resource = match name {
            "catalog" => Resource::Catalog,
            "meta" => Resource::Meta,
            "stream" => Resource::Stream,
            "subtitles" => Resource::Subtitles,
            _ => continue, // addon_catalog etc. are not supported
        };
        resources.push(ResourceDef { resource, types: rtypes, id_prefixes: prefixes });
    }

    let mut catalogs: Vec<CatalogDef> = Vec::new();
    for c in v.get("catalogs").and_then(Value::as_array).into_iter().flatten().take(MAX_CATALOGS) {
        // The same (type, id) twice would be one request URL; the first entry wins.
        if let Some(def) = parse_catalog_def(c)
            && !catalogs.iter().any(|existing| existing.media_type == def.media_type && existing.id == def.id)
        {
            catalogs.push(def);
        }
    }
    if !catalogs.is_empty() && !resources.iter().any(|r| r.resource == Resource::Catalog) {
        resources.push(ResourceDef { resource: Resource::Catalog, types: types.clone(), id_prefixes: None });
    }
    if resources.is_empty() {
        return Err(ProviderError::NotAManifest("declares no supported resources".into()));
    }

    let hints = v.get("behaviorHints");
    let requires_auth = hints.and_then(|h| h.get("configurationRequired")).and_then(Value::as_bool).unwrap_or(false);

    Ok(ProviderManifest {
        id: id.to_owned(),
        version,
        name,
        description: text(v, "description", 1_000),
        logo: art_url(str_of(v, "logo")),
        protocol: ProviderProtocol::Stremio,
        types,
        resources,
        catalogs,
        expiring_urls: false,
        requires_auth,
    })
}

fn parse_catalog_def(c: &Value) -> Option<CatalogDef> {
    let id = text(c, "id", 128)?;
    let media_type = media_type(c)?;
    let name = text(c, "name", 100).unwrap_or_else(|| id.clone());

    let mut supported: Vec<String> = string_list(c, "extraSupported", 16, 32);
    let mut required: Vec<String> = string_list(c, "extraRequired", 16, 32);
    let mut genres = string_list(c, "genres", 200, 64);
    for e in c.get("extra").and_then(Value::as_array).into_iter().flatten().take(16) {
        let Some(n) = str_of(e, "name") else { continue };
        supported.push(n.to_owned());
        if e.get("isRequired").and_then(Value::as_bool).unwrap_or(false) {
            required.push(n.to_owned());
        }
        if n == "genre" {
            // A bare `{"name": "genre"}` must not wipe out the catalog's top-level `genres`.
            let opts = string_list(e, "options", 200, 64);
            if !opts.is_empty() {
                genres = opts;
            }
        }
    }
    let has = |l: &[String], n: &str| l.iter().any(|x| x == n);
    // Something an add-on requires is also something it supports, even when only `extraRequired` names it.
    let supports = |n: &str| has(&supported, n) || has(&required, n);
    Some(CatalogDef {
        id,
        media_type,
        name,
        supports_search: supports("search"),
        search_only: has(&required, "search"),
        supports_skip: supports("skip"),
        genre_required: has(&required, "genre"),
        genres,
    })
}

// ───────────────────────────── metas ─────────────────────────────

fn push_alt_id(out: &mut Vec<MediaId>, primary: &MediaId, id: MediaId) {
    if &id != primary && !out.contains(&id) && out.len() < 8 {
        out.push(id);
    }
}

fn parse_external_id(v: &Value, key: &str, namespace: &str) -> Option<MediaId> {
    let raw = loose_text(v, key, 64)?;
    let trimmed = raw.trim();
    if namespace == "imdb" {
        return MediaId::imdb(trimmed).ok();
    }
    // Accept either a bare id (`603`) or a prefixed one (`tmdb:603`).
    let val = trimmed.strip_prefix(&format!("{namespace}:")).unwrap_or(trimmed);
    MediaId::new(namespace, val).ok()
}

fn parse_alternate_ids(v: &Value, primary: &MediaId) -> Vec<MediaId> {
    let mut out = Vec::new();
    for (key, ns) in [
        ("imdb_id", "imdb"),
        ("imdbId", "imdb"),
        ("tmdb_id", "tmdb"),
        ("tmdbId", "tmdb"),
        ("tvdb_id", "tvdb"),
        ("tvdbId", "tvdb"),
        ("kitsu_id", "kitsu"),
        ("kitsuId", "kitsu"),
    ] {
        if let Some(id) = parse_external_id(v, key, ns) {
            push_alt_id(&mut out, primary, id);
        }
    }
    if let Some(hints) = v.get("behaviorHints")
        && let Some(id) = parse_external_id(hints, "imdbId", "imdb")
    {
        push_alt_id(&mut out, primary, id);
    }
    out
}

fn parse_program_slot(v: &Value, keys: &[&str]) -> Option<ProgramSlot> {
    let slot = keys.iter().find_map(|k| v.get(*k)).and_then(Value::as_object)?;
    let title = clean_text(slot.get("title")?.as_str()?, 200);
    if title.is_empty() {
        return None;
    }
    let pick =
        |ks: &[&str]| ks.iter().find_map(|k| slot.get(*k).and_then(Value::as_str)).map(|s| clean_text(s, 64)).filter(|s| !s.is_empty());
    Some(ProgramSlot { title, start_utc: pick(&["startUtc", "start_utc"]), end_utc: pick(&["endUtc", "end_utc"]) })
}

fn parse_summary(v: &Value, provider_id: &str) -> Option<MediaSummary> {
    let id = MediaId::from_stremio(str_of(v, "id")?).ok()?;
    let alternate_ids = parse_alternate_ids(v, &id);
    let mut genres = string_list(v, "genres", limits::MAX_GENRES, 40);
    if genres.is_empty() {
        genres = string_list(v, "genre", limits::MAX_GENRES, 40);
    }
    Some(MediaSummary {
        id,
        media_type: media_type(v)?,
        name: text(v, "name", limits::MAX_NAME_LEN)?,
        poster: art_url(str_of(v, "poster")),
        poster_shape: str_of(v, "posterShape").and_then(PosterShape::parse).unwrap_or_default(),
        release_info: loose_text(v, "releaseInfo", 32).or_else(|| loose_text(v, "year", 16)),
        rating: rating(v),
        genres,
        description: text(v, "description", 600),
        provider_id: provider_id.to_owned(),
        alternate_ids,
        epg_now: parse_program_slot(v, &["epgNow", "epg_now"]),
        epg_next: parse_program_slot(v, &["epgNext", "epg_next"]),
    })
}

pub fn parse_metas(v: &Value, provider_id: &str) -> Result<Vec<MediaSummary>, ProviderError> {
    let arr = v.get("metas").and_then(Value::as_array).ok_or_else(|| ProviderError::malformed("catalog response has no 'metas' array"))?;
    Ok(arr.iter().take(limits::MAX_CATALOG_ITEMS).filter_map(|m| parse_summary(m, provider_id)).collect())
}

fn link_names(v: &Value, category: &str) -> Vec<String> {
    v.get("links")
        .and_then(Value::as_array)
        .map(|links| {
            links
                .iter()
                .filter(|l| str_of(l, "category").is_some_and(|c| c.eq_ignore_ascii_case(category)))
                .filter_map(|l| text(l, "name", 80))
                .take(limits::MAX_CAST)
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_meta(v: &Value, provider_id: &str) -> Result<Option<MediaDetails>, ProviderError> {
    let Some(m) = v.get("meta") else { return Err(ProviderError::malformed("meta response has no 'meta' field")) };
    if m.is_null() {
        return Ok(None);
    }
    let s = parse_summary(m, provider_id).ok_or_else(|| ProviderError::malformed("meta is missing id, type or name"))?;

    let mut cast = string_list(m, "cast", limits::MAX_CAST, 80);
    if cast.is_empty() {
        cast = link_names(m, "Cast");
    }
    let mut directors = string_list(m, "director", 10, 80);
    if directors.is_empty() {
        directors = link_names(m, "Directors");
    }
    let mut genres = s.genres.clone();
    if genres.is_empty() {
        genres = link_names(m, "Genres");
    }

    let mut seen_videos = std::collections::HashSet::new();
    let mut videos: Vec<Video> = m
        .get("videos")
        .and_then(Value::as_array)
        .map(|a| a.iter().take(limits::MAX_VIDEOS).filter_map(parse_video).filter(|v| seen_videos.insert(v.id.clone())).collect())
        .unwrap_or_default();
    videos.sort_by_key(|v| (v.season.unwrap_or(u32::MAX), v.episode.unwrap_or(u32::MAX)));

    Ok(Some(MediaDetails {
        id: s.id,
        media_type: s.media_type,
        name: s.name,
        poster: s.poster,
        poster_shape: s.poster_shape,
        background: art_url(str_of(m, "background")),
        logo: art_url(str_of(m, "logo")),
        description: text(m, "description", limits::MAX_DESCRIPTION_LEN),
        release_info: s.release_info,
        runtime: text(m, "runtime", 32),
        rating: s.rating,
        genres,
        cast,
        directors,
        videos,
        provider_id: provider_id.to_owned(),
        alternate_ids: vec![],
    }))
}

fn parse_video(v: &Value) -> Option<Video> {
    let id = text(v, "id", limits::MAX_ID_LEN)?;
    let season = small_u32(v, "season");
    let episode = small_u32(v, "episode").or_else(|| small_u32(v, "number"));
    let title = text(v, "title", limits::MAX_NAME_LEN).or_else(|| text(v, "name", limits::MAX_NAME_LEN)).unwrap_or_else(|| {
        match (season, episode) {
            (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
            _ => id.clone(),
        }
    });
    Some(Video {
        id,
        title,
        season,
        episode,
        released: text(v, "released", 40),
        thumbnail: art_url(str_of(v, "thumbnail")),
        overview: text(v, "overview", 2_000).or_else(|| text(v, "description", 2_000)),
    })
}

// ───────────────────────────── streams ─────────────────────────────

/// A v1 info hash in the one form the rest of Nimbus uses: 40 lowercase hex digits. Add-ons send hex, but the
/// 32-character base32 form (as in many magnet links) is the same hash, so it's accepted and converted; that way the
/// same torrent from two add-ons is still recognized as one.
fn info_hash_hex(s: &str) -> Option<String> {
    let s = s.trim();
    match s.len() {
        40 if s.bytes().all(|b| b.is_ascii_hexdigit()) => Some(s.to_ascii_lowercase()),
        32 => {
            // RFC 4648 base32: 32 characters × 5 bits = the hash's 160 bits.
            let mut bits: u64 = 0;
            let mut n = 0;
            let mut out = String::with_capacity(40);
            for b in s.bytes() {
                let v = match b {
                    b'A'..=b'Z' => b - b'A',
                    b'a'..=b'z' => b - b'a',
                    b'2'..=b'7' => b - b'2' + 26,
                    _ => return None,
                };
                bits = (bits << 5) | u64::from(v);
                n += 5;
                if n >= 8 {
                    n -= 8;
                    out.push_str(&format!("{:02x}", (bits >> n) & 0xff));
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// Tracker URLs from a stream's `sources` (`"tracker:udp://..."` entries; the `dht:` ones are ignored).
fn torrent_trackers(v: &Value) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    v.get("sources")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(|s| s.trim())
                .map(|s| s.strip_prefix("tracker:").unwrap_or(s).trim())
                .filter(|u| u.len() <= 300)
                .filter_map(|u| {
                    // Schemes are case-insensitive; hand the engine the lowercase form.
                    let scheme = ["udp://", "http://", "https://"]
                        .into_iter()
                        .find(|s| u.as_bytes().get(..s.len()).is_some_and(|p| p.eq_ignore_ascii_case(s.as_bytes())))?;
                    let rest = &u[scheme.len()..];
                    (!rest.is_empty()).then(|| format!("{scheme}{rest}"))
                })
                .filter(|u| seen.insert(u.clone()))
                .take(30)
                .collect()
        })
        .unwrap_or_default()
}

fn parse_stream(v: &Value, manifest: &ProviderManifest) -> Option<StreamDescriptor> {
    let source = if let Some(url) = http_url(str_of(v, "url")) {
        StreamSource::Url { url }
    } else if let Some(h) = str_of(v, "infoHash").and_then(info_hash_hex) {
        StreamSource::Torrent { info_hash: h, file_idx: small_u32(v, "fileIdx"), trackers: torrent_trackers(v) }
    } else if let Some(y) = str_of(v, "ytId")
        .map(str::trim)
        .filter(|y| !y.is_empty() && y.len() <= 20 && y.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
    {
        StreamSource::YouTube { id: y.to_owned() }
    } else {
        StreamSource::External { url: http_url(str_of(v, "externalUrl"))? }
    };
    let hints = v.get("behaviorHints").unwrap_or(&Value::Null);
    let headers = hints
        .get("proxyHeaders")
        .and_then(|p| p.get("request"))
        .and_then(Value::as_object)
        .map(|o| clean_headers(o.iter().filter_map(|(k, v)| Some((k.as_str(), v.as_str()?)))))
        .unwrap_or_default();
    let subtitles = v
        .get("subtitles")
        .and_then(Value::as_array)
        .map(|a| a.iter().take(limits::MAX_SUBTITLES).enumerate().filter_map(|(i, s)| parse_subtitle(s, i, &manifest.id)).collect())
        .unwrap_or_default();
    Some(StreamDescriptor {
        provider_id: manifest.id.clone(),
        provider_name: manifest.name.clone(),
        source,
        name: text(v, "name", 200),
        description: text(v, "description", 1_000).or_else(|| text(v, "title", 1_000)),
        filename: text(hints, "filename", 300),
        size_bytes: hints.get("videoSize").and_then(Value::as_u64).filter(|&n| n > 0),
        binge_group: text(hints, "bingeGroup", 200),
        headers,
        expires: manifest.expiring_urls,
        subtitles,
    })
}

pub fn parse_streams(v: &Value, manifest: &ProviderManifest) -> Result<Vec<StreamDescriptor>, ProviderError> {
    let arr =
        v.get("streams").and_then(Value::as_array).ok_or_else(|| ProviderError::malformed("stream response has no 'streams' array"))?;
    Ok(arr.iter().take(limits::MAX_STREAMS_PER_PROVIDER).filter_map(|s| parse_stream(s, manifest)).collect())
}

fn parse_subtitle(v: &Value, idx: usize, provider_id: &str) -> Option<SubtitleDescriptor> {
    let url = http_url(str_of(v, "url"))?;
    let lang = text(v, "lang", 16).unwrap_or_else(|| "und".into());
    let label = text(v, "label", 80).or_else(|| text(v, "title", 80)).or_else(|| text(v, "name", 80));
    Some(SubtitleDescriptor {
        id: text(v, "id", 128).unwrap_or_else(|| format!("{provider_id}-{idx}")),
        url,
        label,
        lang,
        provider_id: provider_id.to_owned(),
        headers: Vec::new(),
    })
}

pub fn parse_subtitles(v: &Value, provider_id: &str) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
    let arr = v
        .get("subtitles")
        .and_then(Value::as_array)
        .ok_or_else(|| ProviderError::malformed("subtitles response has no 'subtitles' array"))?;
    Ok(arr.iter().take(limits::MAX_SUBTITLES).enumerate().filter_map(|(i, s)| parse_subtitle(s, i, provider_id)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn cinemeta_like() -> Value {
        json!({
            "id": "com.example.meta", "version": "3.0.12", "name": "Example Meta",
            "description": "Metadata",
            "logo": "javascript:alert(1)",
            "types": ["movie", "series", "other"],
            "idPrefixes": ["tt"],
            "resources": ["catalog", {"name": "meta", "types": ["movie", "series"], "idPrefixes": ["tt"]}, "addon_catalog"],
            "catalogs": [
                {"type": "movie", "id": "top", "name": "Popular", "extra": [
                    {"name": "genre", "options": ["Action", "Drama"]}, {"name": "search"}, {"name": "skip"}]},
                {"type": "series", "id": "search", "extraRequired": ["search"], "extraSupported": ["search"]},
                {"type": "podcast", "id": "x"}
            ]
        })
    }

    #[test]
    fn manifest_parsing() {
        let m = parse_manifest(&cinemeta_like()).unwrap();
        assert_eq!(m.id, "com.example.meta");
        assert_eq!(m.types, vec![MediaType::Movie, MediaType::Series]);
        assert_eq!(m.logo, None, "javascript: logo dropped");
        assert_eq!(m.resources.len(), 2, "addon_catalog skipped");
        assert_eq!(m.catalogs.len(), 2, "unknown catalog type skipped");
        let top = &m.catalogs[0];
        assert!(top.supports_search && top.supports_skip && !top.search_only);
        assert_eq!(top.genres, vec!["Action", "Drama"]);
        assert!(m.catalogs[1].search_only);
        assert!(m.supports(Resource::Meta, MediaType::Movie, Some("tt123")));
        assert!(!m.supports(Resource::Meta, MediaType::Movie, Some("kitsu:1")));
        assert!(!m.has_resource(Resource::Stream));
    }

    #[test]
    fn manifest_rejections() {
        assert!(parse_manifest(&json!([])).is_err());
        assert!(parse_manifest(&json!({"name": "x", "version": "1", "resources": ["stream"]})).is_err());
        assert!(parse_manifest(&json!({"id": "a b", "name": "x", "version": "1", "resources": ["stream"]})).is_err());
        assert!(parse_manifest(&json!({"id": "a", "name": "x", "version": "1", "resources": ["addon_catalog"]})).is_err());
    }

    #[test]
    fn metas_skip_bad_entries() {
        let v = json!({"metas": [
            {"id": "tt1", "type": "movie", "name": "Good", "poster": "https://img/1.jpg", "imdbRating": "7.4", "releaseInfo": 1999},
            {"id": "tt2", "type": "movie"},
            {"type": "movie", "name": "no id"},
            {"id": "tt3", "type": "series", "name": "Rated", "imdbRating": 99, "poster": "file:///etc/passwd"},
            "garbage"
        ]});
        let items = parse_metas(&v, "p").unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].rating, Some(7.4));
        assert_eq!(items[0].release_info.as_deref(), Some("1999"));
        assert_eq!(items[1].rating, None);
        assert_eq!(items[1].poster, None);
        assert!(parse_metas(&json!({"nope": 1}), "p").is_err());
    }

    #[test]
    fn meta_with_videos_and_links() {
        let v = json!({"meta": {
            "id": "tt9", "type": "series", "name": "Show",
            "links": [{"name": "Ann", "category": "Cast", "url": "x"}, {"name": "Drama", "category": "Genres", "url": "y"}],
            "videos": [
                {"id": "tt9:2:1", "season": 2, "episode": 1, "title": "Two-one"},
                {"id": "tt9:1:2", "season": 1, "episode": 2},
                {"id": "tt9:1:1", "season": "1", "number": 1, "name": "Pilot"},
                {"season": 1}
            ]
        }});
        let d = parse_meta(&v, "p").unwrap().unwrap();
        assert_eq!(d.cast, vec!["Ann"]);
        assert_eq!(d.genres, vec!["Drama"]);
        let ids: Vec<_> = d.videos.iter().map(|v| v.id.as_str()).collect();
        assert_eq!(ids, vec!["tt9:1:1", "tt9:1:2", "tt9:2:1"]);
        assert_eq!(d.videos[0].title, "Pilot");
        assert_eq!(d.videos[1].title, "S01E02");
        assert_eq!(parse_meta(&json!({"meta": null}), "p").unwrap(), None);
    }

    #[test]
    fn info_hashes_in_either_form() {
        // The same hash, written in hex and in base32.
        let hex = "e2467cbf021192c241367b892230dc1e05c0580e";
        assert_eq!(info_hash_hex(&hex.to_ascii_uppercase()).as_deref(), Some(hex));
        assert_eq!(info_hash_hex("4JDHZPYCCGJMEQJWPOESEMG4DYC4AWAO").as_deref(), Some(hex));
        assert_eq!(info_hash_hex("4jdhzpyccgjmeqjwpoesemg4dyc4awao").as_deref(), Some(hex), "base32 is case-insensitive");
        for bad in ["", "short", "4JDHZPYCCGJMEQJWPOESEMG4DYC4AWA1", "e2467cbf021192c241367b892230dc1e05c0580g", &format!("{hex}&tr=x")] {
            assert_eq!(info_hash_hex(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn streams() {
        let m = parse_manifest(&json!({"id": "s", "name": "S", "version": "1", "types": ["movie"], "resources": ["stream"]})).unwrap();
        let v = json!({"streams": [
            {"url": "https://cdn/v.mp4", "name": "S\n1080p", "title": "Film.1080p.mkv\n1.4 GB",
             "behaviorHints": {"bingeGroup": "s-1080", "videoSize": 1500000000u64, "filename": "Film.mkv",
               "proxyHeaders": {"request": {"User-Agent": "UA", "Host": "evil", "Referer": "a\nb"}}},
             "subtitles": [{"id": "1", "url": "https://subs/en.srt", "lang": "eng"}, {"url": "ftp://x", "lang": "fr"}]},
            {"infoHash": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA", "fileIdx": 2},
            {"infoHash": "short"},
            {"ytId": "dQw4w9WgXcQ"},
            {"externalUrl": "https://site/watch"},
            {"url": "file:///etc/shadow"},
            {"url": "javascript:alert(1)"}
        ]});
        let s = parse_streams(&v, &m).unwrap();
        assert_eq!(s.len(), 4);
        assert_eq!(s[0].description.as_deref(), Some("Film.1080p.mkv\n1.4 GB"));
        assert_eq!(s[0].headers.len(), 1);
        assert_eq!(s[0].subtitles.len(), 1);
        assert_eq!(s[0].size_bytes, Some(1_500_000_000));
        assert_eq!((s[0].filename.as_deref(), s[0].binge_group.as_deref()), (Some("Film.mkv"), Some("s-1080")));
        assert!(matches!(&s[1].source, StreamSource::Torrent { info_hash, file_idx: Some(2), .. } if info_hash == &"a".repeat(40)));
        assert!(matches!(s[2].source, StreamSource::YouTube { .. }));
        assert!(matches!(s[3].source, StreamSource::External { .. }));
    }

    #[test]
    fn unsupported_resource_types_do_not_widen_and_empty_ytid_is_rejected() {
        let m = parse_manifest(&json!({
            "id": "p", "name": "P", "version": "1",
            "types": ["movie", "series"],
            "resources": [
                {"name": "stream", "types": ["podcast"]},
                {"name": "meta", "types": ["movie"]},
                {"name": "subtitles", "types": []}
            ],
            "catalogs": [
                {"type": "movie", "id": "top", "genres": ["Action"], "extra": [{"name": "genre"}]},
                {"type": "movie", "id": "top", "name": "Duplicate"}
            ]
        }))
        .unwrap();
        assert!(!m.has_resource(Resource::Stream), "podcast-only resource is skipped, not widened");
        assert!(m.supports(Resource::Subtitles, MediaType::Series, None), "an empty list still inherits the manifest's types");
        assert_eq!(m.catalogs.len(), 1);
        assert_eq!(m.catalogs[0].genres, vec!["Action"]);

        let s = parse_streams(&json!({"streams": [{"ytId": ""}, {"ytId": "   "}, {"ytId": " abc123 "}]}), &m).unwrap();
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].source, StreamSource::YouTube { id: "abc123".into() });
    }

    #[test]
    fn required_extras_count_as_supported() {
        let c = parse_catalog_def(&json!({"type": "movie", "id": "q", "extraRequired": ["search", "skip"]})).unwrap();
        assert!(c.supports_search && c.search_only && c.supports_skip);
    }

    #[test]
    fn duplicate_videos_are_dropped() {
        let v = json!({"meta": {"id": "tt9", "type": "series", "name": "Show", "videos": [
            {"id": "tt9:1:1", "season": 1, "episode": 1, "title": "First"},
            {"id": "tt9:1:1", "season": 1, "episode": 1, "title": "Again"}
        ]}});
        let d = parse_meta(&v, "p").unwrap().unwrap();
        assert_eq!(d.videos.len(), 1);
        assert_eq!(d.videos[0].title, "First");
    }

    #[test]
    fn torrent_fields_are_trimmed_and_deduplicated() {
        let hex = "e2467cbf021192c241367b892230dc1e05c0580e";
        assert_eq!(info_hash_hex(&format!("  {hex}\n")).as_deref(), Some(hex));
        let t = torrent_trackers(&json!({"sources": [
            " tracker:UDP://t.example:1337/announce ", "udp://t.example:1337/announce", "tracker:HTTPS://t2.example/a",
            "dht:abc", "tracker:ftp://x", "udp://"
        ]}));
        assert_eq!(t, vec!["udp://t.example:1337/announce", "https://t2.example/a"]);
    }

    #[test]
    fn stream_size_zero_is_unknown_and_subtitle_labels_survive() {
        let m = parse_manifest(&json!({"id": "p", "name": "P", "version": "1", "resources": ["stream"], "types": ["movie"]})).unwrap();
        let s = parse_streams(
            &json!({"streams": [{"url": "https://a/v.mp4", "behaviorHints": {"videoSize": 0},
                "subtitles": [{"url": "https://a/s.vtt", "lang": "eng", "label": "English (SDH)"}, {"url": "https://a/t.vtt", "title": "Forced"}]}]}),
            &m,
        )
        .unwrap();
        assert_eq!(s[0].size_bytes, None);
        assert_eq!(s[0].subtitles[0].label.as_deref(), Some("English (SDH)"));
        assert_eq!(s[0].subtitles[1].label.as_deref(), Some("Forced"));
    }

    #[test]
    fn parses_cross_id_fields_into_alternate_ids() {
        let metas = parse_metas(
            &json!({"metas": [{
                "id": "tmdb:603",
                "imdb_id": "tt0133093",
                "tvdbId": 169,
                "tmdb_id": "tmdb:603",
                "type": "movie",
                "name": "The Matrix",
                "releaseInfo": "1999"
            }]}),
            "tmdb",
        )
        .unwrap();
        assert_eq!(metas.len(), 1);
        assert_eq!(metas[0].id.to_stremio(), "tmdb:603");
        assert_eq!(metas[0].alternate_ids, vec![MediaId::imdb("tt0133093").unwrap(), MediaId::new("tvdb", "169").unwrap()]);
    }

    #[test]
    fn parses_optional_epg_now_and_next_leniently() {
        let metas = parse_metas(
            &json!({"metas": [
                {
                    "id": "ch1", "type": "tv", "name": "Channel One",
                    "epgNow": {"title": "Morning Show", "startUtc": "2026-01-01T08:00:00Z", "endUtc": "2026-01-01T09:00:00Z"},
                    "epg_next": {"title": "Midday News", "start_utc": "2026-01-01T09:00:00Z"}
                },
                {
                    "id": "ch2", "type": "channel", "name": "Channel Two",
                    "epg_now": {"title": "   "},
                    "epgNext": 42
                }
            ]}),
            "iptv",
        )
        .unwrap();
        assert_eq!(metas.len(), 2);
        assert_eq!(metas[0].epg_now.as_ref().map(|p| p.title.as_str()), Some("Morning Show"));
        assert_eq!(metas[0].epg_now.as_ref().and_then(|p| p.end_utc.as_deref()), Some("2026-01-01T09:00:00Z"));
        assert_eq!(metas[0].epg_next.as_ref().map(|p| p.title.as_str()), Some("Midday News"));
        assert_eq!(metas[1].epg_now, None);
        assert_eq!(metas[1].epg_next, None);
    }
}
