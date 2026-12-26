//! Client for the Nimbus custom provider API, version 1.
//!
//! The protocol is declarative and versioned (see `docs/PROVIDER_PROTOCOL.md`
//! and `schemas/custom-provider-v1.json`):
//!
//! ```text
//! GET /v1/manifest
//! GET /v1/catalogs/{catalog_id}/items?type=&skip=&search=&genre=
//! GET /v1/media/{media_id}?type=
//! GET /v1/media/{media_id}/streams?type=&video=
//! GET /v1/media/{media_id}/subtitles?type=&video=
//! ```
//!
//! `media_id` is the canonical `namespace:value` form (`imdb:tt0111161`).

use nimbus_domain::limits::{self, clean_text};
use nimbus_domain::{
    MediaDetails, MediaId, MediaSummary, MediaType, PlayableRef, PosterShape, ProgramSlot, StreamDescriptor, StreamSource,
    SubtitleDescriptor, Video,
};
use nimbus_provider_api::{
    CatalogDef, CatalogPage, CatalogRequest, MediaProvider, ProviderError, ProviderManifest, ProviderProtocol, Resource, ResourceDef,
    clean_headers, encode_component, sanitize_http_url, sanitize_image_url,
};
use nimbus_security::SafeHttpClient;
use serde::Deserialize;
use std::collections::BTreeMap;
use url::Url;

pub const PROTOCOL_TAG: &str = "nimbus-provider/1";

const MANIFEST_LIMIT: usize = 256 * 1024;
const LIST_LIMIT: usize = 4 * 1024 * 1024;
const MEDIA_LIMIT: usize = 8 * 1024 * 1024;

// ───────────────────────────── wire format ─────────────────────────────

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireManifest {
    protocol: String,
    id: String,
    name: String,
    version: String,
    description: Option<String>,
    logo: Option<String>,
    #[serde(default)]
    types: Vec<String>,
    #[serde(default)]
    resources: Vec<String>,
    id_namespaces: Option<Vec<String>>,
    #[serde(default)]
    catalogs: Vec<WireCatalog>,
    #[serde(default)]
    auth: WireAuth,
    #[serde(default)]
    streams: WireStreamCaps,
}

#[derive(Deserialize, Default)]
struct WireAuth {
    #[serde(default)]
    required: bool,
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct WireStreamCaps {
    #[serde(default)]
    expiring_urls: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCatalog {
    id: String,
    #[serde(rename = "type")]
    media_type: String,
    name: Option<String>,
    #[serde(default)]
    search: bool,
    #[serde(default)]
    search_only: bool,
    #[serde(default)]
    genres: Vec<String>,
    #[serde(default)]
    genre_required: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireSummary {
    id: String,
    #[serde(rename = "type")]
    media_type: String,
    name: String,
    poster: Option<String>,
    poster_shape: Option<String>,
    release_info: Option<String>,
    rating: Option<f32>,
    #[serde(default)]
    genres: Vec<String>,
    description: Option<String>,
    #[serde(default, alias = "epg_now", deserialize_with = "lenient_slot")]
    epg_now: Option<ProgramSlot>,
    #[serde(default, alias = "epg_next", deserialize_with = "lenient_slot")]
    epg_next: Option<ProgramSlot>,
}

#[derive(Deserialize)]
struct WireProgramSlot {
    title: String,
    #[serde(default, alias = "startUtc")]
    start_utc: Option<String>,
    #[serde(default, alias = "endUtc")]
    end_utc: Option<String>,
}

/// Leniently parse optional EPG metadata so a malformed program slot never drops a channel summary.
fn lenient_slot<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ProgramSlot>, D::Error> {
    let val = serde_json::Value::deserialize(d)?;
    let Ok(raw) = WireProgramSlot::deserialize(val) else {
        return Ok(None);
    };
    let title = clean_text(&raw.title, 200);
    if title.is_empty() {
        return Ok(None);
    }
    Ok(Some(ProgramSlot { title, start_utc: opt_text(raw.start_utc, 64), end_utc: opt_text(raw.end_utc, 64) }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireDetails {
    #[serde(flatten)]
    summary: WireSummary,
    background: Option<String>,
    logo: Option<String>,
    runtime: Option<String>,
    #[serde(default)]
    cast: Vec<String>,
    #[serde(default)]
    directors: Vec<String>,
    #[serde(default, deserialize_with = "good_ones")]
    videos: Vec<WireVideo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireVideo {
    id: String,
    title: Option<String>,
    season: Option<u32>,
    episode: Option<u32>,
    released: Option<String>,
    thumbnail: Option<String>,
    overview: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireStream {
    url: String,
    name: Option<String>,
    description: Option<String>,
    filename: Option<String>,
    size_bytes: Option<u64>,
    binge_group: Option<String>,
    #[serde(default)]
    headers: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "good_ones")]
    subtitles: Vec<WireSubtitle>,
}

#[derive(Deserialize)]
struct WireSubtitle {
    id: Option<String>,
    url: String,
    lang: Option<String>,
    label: Option<String>,
}

/// A list inside an item, parsed the same way: a bad episode or subtitle is left out, not the title or stream.
fn good_ones<'de, D: serde::Deserializer<'de>, T: serde::de::DeserializeOwned>(d: D) -> Result<Vec<T>, D::Error> {
    Ok(Vec::<serde_json::Value>::deserialize(d)?.into_iter().filter_map(|v| T::deserialize(v).ok()).collect())
}

/// Parse list items one by one so a single malformed entry is skipped instead
/// of failing the whole response.
fn each<T: for<'de> Deserialize<'de>>(v: &serde_json::Value, key: &str, max: usize) -> Result<Vec<T>, ProviderError> {
    let arr = v.get(key).and_then(|a| a.as_array()).ok_or_else(|| ProviderError::malformed(format!("missing '{key}' array")))?;
    Ok(arr.iter().take(max).filter_map(|x| T::deserialize(x).ok()).collect())
}

fn opt_text(s: Option<String>, max: usize) -> Option<String> {
    s.map(|s| clean_text(&s, max)).filter(|s| !s.is_empty())
}

fn list(v: Vec<String>, max_items: usize, max_len: usize) -> Vec<String> {
    v.into_iter().map(|s| clean_text(&s, max_len)).filter(|s| !s.is_empty()).take(max_items).collect()
}

// ───────────────────────────── conversion ─────────────────────────────

pub fn parse_manifest(v: &serde_json::Value) -> Result<ProviderManifest, ProviderError> {
    let w: WireManifest = WireManifest::deserialize(v).map_err(|e| ProviderError::NotAManifest(e.to_string()))?;
    if w.protocol != PROTOCOL_TAG {
        return Err(ProviderError::NotAManifest(format!(
            "unsupported protocol '{}', expected '{PROTOCOL_TAG}'",
            limits::clip(&w.protocol, 40)
        )));
    }
    if w.id.is_empty() || w.id.len() > 128 || !w.id.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-')) {
        return Err(ProviderError::NotAManifest("invalid id".into()));
    }
    let name = clean_text(&w.name, 100);
    if name.is_empty() {
        return Err(ProviderError::NotAManifest("missing name".into()));
    }
    let mut types: Vec<MediaType> = Vec::new();
    for raw_type in &w.types {
        if let Ok(mt) = raw_type.parse()
            && !types.contains(&mt)
        {
            types.push(mt);
        }
    }
    // `opaque` and `opaque:` both mean the namespace `opaque`; blank entries are dropped.
    let prefixes = w.id_namespaces.map(|ns| {
        ns.into_iter()
            .filter_map(|n| {
                let cleaned = clean_text(n.trim().trim_end_matches(':'), 64);
                (!cleaned.is_empty()).then(|| format!("{cleaned}:"))
            })
            .take(32)
            .collect::<Vec<_>>()
    });
    let resources: Vec<ResourceDef> = w
        .resources
        .iter()
        .filter_map(|r| match r.as_str() {
            "catalog" => Some(Resource::Catalog),
            "meta" => Some(Resource::Meta),
            "stream" => Some(Resource::Stream),
            "subtitles" => Some(Resource::Subtitles),
            _ => None,
        })
        .map(|resource| ResourceDef { resource, types: types.clone(), id_prefixes: prefixes.clone() })
        .collect();
    if resources.is_empty() {
        return Err(ProviderError::NotAManifest("declares no supported resources".into()));
    }
    let mut seen_catalogs = std::collections::HashSet::new();
    let catalogs = w
        .catalogs
        .into_iter()
        .take(100)
        .filter_map(|c| {
            let media_type: MediaType = c.media_type.parse().ok()?;
            let id = clean_text(&c.id, 128);
            // A catalog without an id can't be asked for, and a repeated one would show twice.
            if id.is_empty() || !seen_catalogs.insert((media_type, id.clone())) {
                return None;
            }
            Some(CatalogDef {
                media_type,
                name: opt_text(c.name, 100).unwrap_or_else(|| id.clone()),
                id,
                supports_search: c.search || c.search_only,
                search_only: c.search_only,
                supports_skip: true,
                genres: list(c.genres, 200, 64),
                genre_required: c.genre_required,
            })
        })
        .collect();
    Ok(ProviderManifest {
        id: w.id,
        version: clean_text(&w.version, 32),
        name,
        description: opt_text(w.description, 1_000),
        logo: sanitize_image_url(w.logo.as_deref()),
        protocol: ProviderProtocol::NimbusV1,
        types,
        resources,
        catalogs,
        expiring_urls: w.streams.expiring_urls,
        requires_auth: w.auth.required,
    })
}

fn summary(w: WireSummary, provider_id: &str) -> Option<MediaSummary> {
    let name = clean_text(&w.name, limits::MAX_NAME_LEN);
    if name.is_empty() {
        return None;
    }
    Some(MediaSummary {
        id: w.id.parse::<MediaId>().ok()?,
        media_type: w.media_type.parse().ok()?,
        name,
        poster: sanitize_image_url(w.poster.as_deref()),
        poster_shape: w.poster_shape.as_deref().and_then(PosterShape::parse).unwrap_or_default(),
        release_info: opt_text(w.release_info, 32),
        rating: w.rating.filter(|r| (0.0..=10.0).contains(r)),
        genres: list(w.genres, limits::MAX_GENRES, 40),
        description: opt_text(w.description, 600),
        provider_id: provider_id.to_owned(),
        alternate_ids: vec![],
        epg_now: w.epg_now,
        epg_next: w.epg_next,
    })
}

fn details(w: WireDetails, provider_id: &str) -> Option<MediaDetails> {
    let description = opt_text(w.summary.description.clone(), limits::MAX_DESCRIPTION_LEN);
    let s = summary(w.summary, provider_id)?;
    let mut videos: Vec<Video> = w
        .videos
        .into_iter()
        .take(limits::MAX_VIDEOS)
        .filter(|v| !v.id.is_empty() && v.id.len() <= limits::MAX_ID_LEN && !v.id.chars().any(char::is_control))
        .map(|v| Video {
            title: opt_text(v.title, limits::MAX_NAME_LEN).unwrap_or_else(|| v.id.clone()),
            id: v.id,
            season: v.season,
            episode: v.episode,
            released: opt_text(v.released, 40),
            thumbnail: sanitize_image_url(v.thumbnail.as_deref()),
            overview: opt_text(v.overview, 2_000),
        })
        .collect();
    videos.sort_by_key(|v| (v.season.unwrap_or(u32::MAX), v.episode.unwrap_or(u32::MAX)));
    Some(MediaDetails {
        id: s.id,
        media_type: s.media_type,
        name: s.name,
        poster: s.poster,
        poster_shape: s.poster_shape,
        background: sanitize_image_url(w.background.as_deref()),
        logo: sanitize_image_url(w.logo.as_deref()),
        description,
        release_info: s.release_info,
        runtime: opt_text(w.runtime, 32),
        rating: s.rating,
        genres: s.genres,
        cast: list(w.cast, limits::MAX_CAST, 80),
        directors: list(w.directors, 10, 80),
        videos,
        provider_id: provider_id.to_owned(),
        alternate_ids: vec![],
    })
}

fn subtitle(w: WireSubtitle, idx: usize, provider_id: &str) -> Option<SubtitleDescriptor> {
    Some(SubtitleDescriptor {
        url: sanitize_http_url(Some(&w.url))?,
        id: opt_text(w.id, 128).unwrap_or_else(|| format!("{provider_id}-{idx}")),
        lang: opt_text(w.lang, 16).map(|l| l.to_ascii_lowercase()).unwrap_or_else(|| "und".into()),
        label: opt_text(w.label, 80),
        provider_id: provider_id.to_owned(),
        headers: Vec::new(),
    })
}

fn stream(w: WireStream, m: &ProviderManifest) -> Option<StreamDescriptor> {
    let url = sanitize_http_url(Some(&w.url))?;
    Some(StreamDescriptor {
        provider_id: m.id.clone(),
        provider_name: m.name.clone(),
        source: StreamSource::Url { url },
        name: opt_text(w.name, 200),
        description: opt_text(w.description, 1_000),
        filename: opt_text(w.filename, 300),
        size_bytes: w.size_bytes.filter(|&n| n > 0),
        binge_group: opt_text(w.binge_group, 200),
        headers: clean_headers(w.headers.iter().map(|(k, v)| (k.as_str(), v.as_str()))),
        expires: m.expiring_urls,
        subtitles: w.subtitles.into_iter().take(limits::MAX_SUBTITLES).enumerate().filter_map(|(i, s)| subtitle(s, i, &m.id)).collect(),
    })
}

// ───────────────────────────── client ─────────────────────────────

pub struct CustomProvider {
    client: SafeHttpClient,
    base: Url,
    manifest: ProviderManifest,
}

/// Accept either the base URL or the full `/v1/manifest` URL.
pub fn base_url(raw: &Url) -> Url {
    let mut u = raw.clone();
    u.set_query(None);
    u.set_fragment(None);
    let trimmed = u.path().trim_end_matches('/');
    let p = trimmed.strip_suffix("/v1/manifest").unwrap_or(trimmed).trim_end_matches('/').to_owned();
    u.set_path(&p);
    u
}

impl CustomProvider {
    pub async fn load(client: SafeHttpClient, url: &str) -> Result<Self, ProviderError> {
        let base = base_url(&client.check_url(url)?);
        let manifest_url = join(&base, "/v1/manifest", &[]);
        let (_, json): (_, serde_json::Value) = client.get_json(manifest_url.as_str(), MANIFEST_LIMIT).await?;
        Ok(Self { manifest: parse_manifest(&json)?, client, base })
    }

    pub fn from_cached(client: SafeHttpClient, url: &str, manifest: ProviderManifest) -> Result<Self, ProviderError> {
        let base = base_url(&client.check_url(url)?);
        Ok(Self { client, base, manifest })
    }

    pub fn manifest_url(&self) -> Url {
        join(&self.base, "/v1/manifest", &[])
    }

    async fn get(&self, path: &str, query: &[(&str, String)], limit: usize) -> Result<serde_json::Value, ProviderError> {
        let url = join(&self.base, path, query);
        Ok(self.client.get_json(url.as_str(), limit).await?.1)
    }
}

fn join(base: &Url, path: &str, query: &[(&str, String)]) -> Url {
    let mut u = base.clone();
    u.set_path(&format!("{}{}", base.path().trim_end_matches('/'), path));
    if !query.is_empty() {
        u.query_pairs_mut().extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
    }
    u
}

fn playable_query(t: &PlayableRef) -> Vec<(&'static str, String)> {
    let mut q = vec![("type", t.media_type.as_str().to_owned())];
    if let Some(v) = &t.video_id {
        q.push(("video", v.clone()));
    }
    q
}

#[async_trait::async_trait]
impl MediaProvider for CustomProvider {
    fn manifest(&self) -> &ProviderManifest {
        &self.manifest
    }

    async fn get_catalog(&self, req: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
        if !self.manifest.supports(Resource::Catalog, req.media_type, None) {
            return Ok(CatalogPage { items: vec![], has_more: false });
        }
        let mut q = vec![("type", req.media_type.as_str().to_owned()), ("skip", req.skip.to_string())];
        if let Some(s) = req.search.as_deref().filter(|s| !s.trim().is_empty()) {
            q.push(("search", s.trim().chars().take(200).collect()));
        }
        if let Some(g) = req.genre.as_deref().filter(|g| !g.trim().is_empty()) {
            q.push(("genre", g.trim().chars().take(64).collect()));
        }
        let path = format!("/v1/catalogs/{}/items", encode_component(&req.catalog_id));
        let v = self.get(&path, &q, LIST_LIMIT).await?;
        let items = each::<WireSummary>(&v, "items", limits::MAX_CATALOG_ITEMS)?
            .into_iter()
            .filter_map(|w| summary(w, &self.manifest.id))
            .collect();
        Ok(CatalogPage { items, has_more: v.get("hasMore").and_then(|b| b.as_bool()).unwrap_or(false) })
    }

    async fn get_metadata(&self, media_type: MediaType, id: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
        if !self.manifest.supports(Resource::Meta, media_type, Some(&id.to_string())) {
            return Ok(None);
        }
        let path = format!("/v1/media/{}", encode_component(&id.to_string()));
        let v = self.get(&path, &[("type", media_type.as_str().to_owned())], MEDIA_LIMIT).await?;
        match v.get("media") {
            None => Err(ProviderError::malformed("missing 'media'")),
            Some(serde_json::Value::Null) => Ok(None),
            Some(m) => {
                let w: WireDetails = WireDetails::deserialize(m).map_err(ProviderError::malformed)?;
                details(w, &self.manifest.id).map(Some).ok_or_else(|| ProviderError::malformed("media failed validation"))
            }
        }
    }

    async fn get_streams(&self, t: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
        if !self.manifest.supports(Resource::Stream, t.media_type, Some(&t.id.to_string())) {
            return Ok(vec![]);
        }
        let path = format!("/v1/media/{}/streams", encode_component(&t.id.to_string()));
        let v = self.get(&path, &playable_query(t), LIST_LIMIT).await?;
        Ok(each::<WireStream>(&v, "streams", limits::MAX_STREAMS_PER_PROVIDER)?
            .into_iter()
            .filter_map(|w| stream(w, &self.manifest))
            .collect())
    }

    async fn get_subtitles(&self, t: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
        if !self.manifest.supports(Resource::Subtitles, t.media_type, Some(&t.id.to_string())) {
            return Ok(vec![]);
        }
        let path = format!("/v1/media/{}/subtitles", encode_component(&t.id.to_string()));
        let v = self.get(&path, &playable_query(t), LIST_LIMIT).await?;
        Ok(each::<WireSubtitle>(&v, "subtitles", limits::MAX_SUBTITLES)?
            .into_iter()
            .enumerate()
            .filter_map(|(i, s)| subtitle(s, i, &self.manifest.id))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;
    use serde_json::json;

    #[test]
    fn manifest() {
        let m = parse_manifest(&json!({
            "protocol": "nimbus-provider/1", "id": "dev.test", "name": "Test", "version": "1.0.0",
            "types": ["movie", "series"], "resources": ["catalog", "meta", "stream", "bogus"],
            "idNamespaces": ["opaque"],
            "catalogs": [{"id": "new", "type": "movie", "search": true, "genres": ["A"]}],
            "streams": {"expiringUrls": true}
        }))
        .unwrap();
        assert_eq!(m.protocol, ProviderProtocol::NimbusV1);
        assert_eq!(m.resources.len(), 3);
        assert!(m.expiring_urls);
        assert!(m.supports(Resource::Stream, MediaType::Movie, Some("opaque:x")));
        assert!(!m.supports(Resource::Stream, MediaType::Movie, Some("imdb:tt1")));
        assert!(
            parse_manifest(&json!({"protocol": "nimbus-provider/2", "id": "a", "name": "a", "version": "1", "resources": ["meta"]}))
                .is_err()
        );
    }

    #[test]
    fn manifest_names_types_namespaces_and_catalogs_are_cleaned() {
        let m = parse_manifest(&json!({
            "protocol": "nimbus-provider/1", "id": "dev.test", "name": " Test ", "version": "1",
            "types": ["movie", "movie", "series"], "resources": ["catalog"],
            "idNamespaces": ["opaque:", " ", "imdb"],
            "catalogs": [
                {"id": "new", "type": "movie"}, {"id": "new", "type": "movie"}, {"id": "  ", "type": "movie"},
                {"id": "new", "type": "series"}
            ]
        }))
        .unwrap();
        assert_eq!(m.name, "Test");
        assert_eq!(m.types, vec![MediaType::Movie, MediaType::Series]);
        assert_eq!(m.resources[0].id_prefixes.as_deref(), Some(&["opaque:".to_owned(), "imdb:".to_owned()][..]));
        assert_eq!(m.catalogs.len(), 2, "a repeat and a blank id are dropped; the same id under another type stays");
        assert!(
            parse_manifest(&json!({"protocol": "nimbus-provider/1", "id": "a", "name": "  ", "version": "1", "resources": ["meta"]}))
                .is_err()
        );
    }

    #[test]
    fn urls() {
        assert_eq!(base_url(&Url::parse("https://h/p/v1/manifest/").unwrap()).as_str(), "https://h/p");
        assert_eq!(base_url(&Url::parse("https://h/p/").unwrap()).as_str(), "https://h/p");
        let b = base_url(&Url::parse("https://h/p/v1/manifest?x=1").unwrap());
        assert_eq!(b.as_str(), "https://h/p");
        let u = join(&b, &format!("/v1/media/{}", encode_component("imdb:tt1")), &[("type", "movie".into()), ("video", "a&b".into())]);
        assert_eq!(u.as_str(), "https://h/p/v1/media/imdb%3Att1?type=movie&video=a%26b");
    }

    #[test]
    fn lenient_lists() {
        let v = json!({"items": [
            {"id": "imdb:tt1", "type": "movie", "name": "Ok", "rating": 11.0},
            {"id": "bad", "type": "movie", "name": "no namespace"},
            {"id": "imdb:tt2", "type": "movie"}
        ]});
        let items: Vec<_> = each::<WireSummary>(&v, "items", 10).unwrap().into_iter().filter_map(|w| summary(w, "p")).collect();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].rating, None);
    }

    #[test]
    fn a_bad_episode_or_subtitle_is_skipped_alone() {
        let w: WireDetails = serde_json::from_value(json!({
            "id": "imdb:tt1", "type": "series", "name": "Show",
            "videos": [{ "id": "a" }, { "title": "no id" }, { "id": "b", "season": "one" }, { "id": "c" }]
        }))
        .unwrap();
        assert_eq!(w.videos.iter().map(|v| v.id.as_str()).collect::<Vec<_>>(), ["a", "c"]);
        let s: WireStream = serde_json::from_value(json!({
            "url": "https://cdn.example/a.mp4",
            "subtitles": [{ "lang": "eng" }, { "url": "https://cdn.example/en.vtt" }]
        }))
        .unwrap();
        assert_eq!(s.subtitles.len(), 1);
    }

    #[test]
    fn the_schema_accepts_what_the_documentation_shows() {
        let schema: Value = serde_json::from_str(include_str!("../../../schemas/custom-provider-v1.json")).unwrap();
        let validator = jsonschema::validator_for(&schema).unwrap();
        let docs = include_str!("../../../docs/PROVIDER_PROTOCOL.md").replace("\r\n", "\n");
        let mut checked = 0;
        for block in docs.split("```json\n").skip(1) {
            let block = block.split("```").next().unwrap();
            let json: String = block.lines().filter(|l| !l.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
            for example in serde_json::Deserializer::from_str(&json).into_iter::<Value>() {
                let example = example.unwrap();
                let errors: Vec<String> = validator.iter_errors(&example).map(|e| e.to_string()).collect();
                assert!(errors.is_empty(), "{example}: {errors:?}");
                checked += 1;
            }
        }
        assert_eq!(checked, 4, "the manifest and three responses");
        // Live TV with optional EPG now/next.
        assert!(validator.is_valid(&json!({ "items": [{ "id": "tv:one", "type": "tv", "name": "One" }] })));
        assert!(validator.is_valid(&json!({ "items": [{
            "id": "tv:two", "type": "tv", "name": "Two",
            "epgNow": { "title": "Evening News", "startUtc": "2026-01-01T18:00:00Z", "endUtc": "2026-01-01T19:00:00Z" },
            "epg_next": { "title": "Weather", "start_utc": "2026-01-01T19:00:00Z" }
        }] })));
    }

    #[test]
    fn lenient_epg_parsing_accepts_both_casings_and_skips_bad_slots() {
        let v = json!({"items": [
            {
                "id": "tv:one", "type": "tv", "name": "News 1",
                "epg_now": {"title": "  Live\x07 News ", "start_utc": "2026-01-01T10:00:00Z", "end_utc": "2026-01-01T11:00:00Z"},
                "epgNext": {"title": "Documentary", "startUtc": "2026-01-01T11:00:00Z"}
            },
            {
                "id": "tv:two", "type": "tv", "name": "News 2",
                "epgNow": {"title": "   "},
                "epg_next": "not-an-object"
            }
        ]});
        let items: Vec<_> = each::<WireSummary>(&v, "items", 10).unwrap().into_iter().filter_map(|w| summary(w, "p")).collect();
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].epg_now.as_ref().map(|s| s.title.as_str()), Some("Live News"));
        assert_eq!(items[0].epg_now.as_ref().and_then(|s| s.start_utc.as_deref()), Some("2026-01-01T10:00:00Z"));
        assert_eq!(items[0].epg_next.as_ref().map(|s| s.title.as_str()), Some("Documentary"));
        assert_eq!(items[1].epg_now, None);
        assert_eq!(items[1].epg_next, None);
    }
}
