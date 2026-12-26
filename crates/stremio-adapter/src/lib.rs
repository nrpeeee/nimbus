//! Stremio add-on protocol adapter.
//!
//! Protocol reference: <https://stremio.github.io/stremio-addon-sdk/protocol.html>
//!
//! Requests are `GET {base}/{resource}/{type}/{id}[/{extra}].json`, where
//! `base` is the manifest URL without `/manifest.json`. Everything the add-on
//! returns is parsed leniently (one bad entry doesn't sink a whole list) but
//! strictly bounded, then converted into domain types.

mod parse;

use nimbus_domain::{MediaDetails, MediaId, MediaType, PlayableRef, StreamDescriptor, SubtitleDescriptor};
use nimbus_provider_api::{
    CatalogDef, CatalogPage, CatalogRequest, MediaProvider, ProviderError, ProviderManifest, Resource, encode_component,
};
use nimbus_security::SafeHttpClient;
use url::Url;

pub use parse::{parse_manifest, parse_meta, parse_metas, parse_streams, parse_subtitles};

const MANIFEST_LIMIT: usize = 512 * 1024;
const CATALOG_LIMIT: usize = 4 * 1024 * 1024;
const META_LIMIT: usize = 8 * 1024 * 1024;
const STREAM_LIMIT: usize = 4 * 1024 * 1024;

/// Typical Stremio page size; a full page suggests there may be more.
const PAGE_SIZE_HINT: usize = 50;

pub struct StremioProvider {
    client: SafeHttpClient,
    base: Url,
    manifest: ProviderManifest,
}

impl StremioProvider {
    /// Fetch and validate a manifest, e.g. `https://v3-cinemeta.strem.io/manifest.json`.
    pub async fn load(client: SafeHttpClient, manifest_url: &str) -> Result<Self, ProviderError> {
        let normalized = normalize_manifest_url(manifest_url)?;
        let url = client.check_url(normalized.as_str())?;
        let (final_url, json): (Url, serde_json::Value) = client.get_json(url.as_str(), MANIFEST_LIMIT).await?;
        let manifest = parse_manifest(&json)?;
        Ok(Self { client, base: base_url(&final_url)?, manifest })
    }

    /// Rebuild from a manifest already validated and stored locally.
    pub fn from_cached(client: SafeHttpClient, manifest_url: &str, manifest: ProviderManifest) -> Result<Self, ProviderError> {
        let normalized = normalize_manifest_url(manifest_url)?;
        let url = client.check_url(normalized.as_str())?;
        Ok(Self { client, base: base_url(&url)?, manifest })
    }

    pub fn base(&self) -> &Url {
        &self.base
    }

    /// Build `{base}/{resource}/{type}/{id}[/{extra}].json`.
    pub fn resource_url(&self, resource: &str, media_type: &str, id: &str, extra: &[(&str, String)]) -> Url {
        build_resource_url(&self.base, resource, media_type, id, extra)
    }

    async fn get(&self, url: Url, limit: usize) -> Result<serde_json::Value, ProviderError> {
        let (_, v) = self.client.get_json(url.as_str(), limit).await?;
        Ok(v)
    }
}

/// Normalize a user-provided Stremio add-on URL into an `http(s)://.../manifest.json` URL:
/// - trims surrounding whitespace
/// - accepts `https://`, `http://`, `stremio://` (case-insensitive), or a bare host/path (defaults to `https://`)
/// - maps `stremio://` to `http://` only for loopback (`localhost`, `127.0.0.1`, `[::1]`) and `https://` otherwise
/// - appends `/manifest.json` when the caller passed a base URL without it, preserving any config path segments and
///   query parameters verbatim without double-encoding percent-escapes or mutating Base64/encrypted config segments
pub fn normalize_manifest_url(raw: &str) -> Result<Url, ProviderError> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(ProviderError::NotAManifest("add-on URL is empty".into()));
    }
    let with_scheme = if s.len() >= 10 && s.is_char_boundary(10) && s[..10].eq_ignore_ascii_case("stremio://") {
        let rest = &s[10..];
        let host = rest.split(['/', '?', ':', '#']).next().unwrap_or("");
        let local = host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || rest.starts_with("[::1]");
        format!("{}://{rest}", if local { "http" } else { "https" })
    } else if s.contains("://") {
        s.to_owned()
    } else {
        format!("https://{s}")
    };

    let mut url = Url::parse(&with_scheme).map_err(|e| ProviderError::NotAManifest(format!("invalid add-on URL: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ProviderError::NotAManifest(format!("unsupported URL scheme '{}'", url.scheme())));
    }
    url.set_fragment(None);
    let path = url.path().trim_end_matches('/').to_owned();
    if !path.ends_with("/manifest.json") {
        let new_path = if path.is_empty() { "/manifest.json".to_owned() } else { format!("{path}/manifest.json") };
        url.set_path(&new_path);
    } else if url.path() != path {
        url.set_path(&path);
    }
    Ok(url)
}

/// Canonical deduplication key for a Stremio manifest URL.
/// Normalizes scheme, host casing, default port, trailing `/manifest.json`, and common delimiter percent-encoding
/// (`%7C`/`%7c` -> `|`, `%3A`/`%3a` -> `:`, `%2C`/`%2c` -> `,`, `%3D`/`%3d` -> `=`, `%3B` -> `;`, `%2B` -> `+`,
/// `%40` -> `@`) purely for duplicate comparison without altering the actual URL sent on the wire.
pub fn canonical_manifest_key(raw: &str) -> Option<String> {
    let url = normalize_manifest_url(raw).ok()?;
    let mut out = format!("{}://{}", url.scheme(), url.host_str()?);
    if let Some(port) = url.port() {
        out.push_str(&format!(":{port}"));
    }
    out.push_str(&unescape_common_delimiters(url.path()));
    if let Some(q) = url.query() {
        out.push('?');
        out.push_str(q);
    }
    Some(out)
}

fn unescape_common_delimiters(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = String::with_capacity(path.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            let ch = (hi << 4) | lo;
            if matches!(ch, b'|' | b':' | b',' | b'=' | b';' | b'+' | b'@') {
                out.push(ch as char);
                i += 3;
                continue;
            }
        }
        let ch = path[i..].chars().next().unwrap_or_default();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// The add-on's base URL: the manifest URL minus a trailing `/manifest.json`.
/// Preserves all preceding config path segments and any query parameters.
pub fn base_url(manifest_url: &Url) -> Result<Url, ProviderError> {
    let mut base = manifest_url.clone();
    base.set_fragment(None);
    let path = base.path().trim_end_matches('/').to_owned();
    let trimmed = path
        .strip_suffix("/manifest.json")
        .ok_or_else(|| ProviderError::NotAManifest("Stremio add-on URLs end in /manifest.json".into()))?;
    base.set_path(trimmed);
    Ok(base)
}

pub fn build_resource_url(base: &Url, resource: &str, media_type: &str, id: &str, extra: &[(&str, String)]) -> Url {
    let mut path = base.path().trim_end_matches('/').to_owned();
    for seg in [resource, media_type] {
        path.push('/');
        path.push_str(&encode_component(seg));
    }
    path.push('/');
    path.push_str(&encode_component(id));
    if !extra.is_empty() {
        let joined: Vec<String> = extra.iter().map(|(k, v)| format!("{}={}", encode_component(k), encode_component(v))).collect();
        path.push('/');
        path.push_str(&joined.join("&"));
    }
    path.push_str(".json");
    let mut url = base.clone();
    url.set_path(&path);
    url
}

/// Stremio has no "episode" type: episodes are `series` with a video id.
fn stremio_type(t: MediaType) -> &'static str {
    match t {
        MediaType::Episode => "series",
        other => other.as_str(),
    }
}

/// The `extra` properties for a catalog request, or `None` when the request can only come back empty (a search-only
/// catalog without a query, a page past the end of a catalog that can't page, a required genre it doesn't list).
/// Extras the add-on never declared are not sent: add-ons answer those with a 404.
fn catalog_extras<'a>(def: &'a CatalogDef, req: &'a CatalogRequest) -> Result<Option<Vec<(&'static str, String)>>, ProviderError> {
    if req.skip > 0 && !def.supports_skip {
        return Ok(None);
    }
    let mut extra: Vec<(&'static str, String)> = Vec::new();
    if let Some(q) = req.search.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
        if !def.supports_search {
            return Err(ProviderError::Unsupported("search".into()));
        }
        extra.push(("search", q.chars().take(200).collect()));
    } else if def.search_only {
        return Ok(None);
    }
    if let Some(g) = req.genre.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
        if def.genres.is_empty() {
            return Err(ProviderError::Unsupported("genre".into()));
        }
        extra.push(("genre", g.to_owned()));
    } else if def.genre_required {
        match def.genres.first() {
            Some(g) => extra.push(("genre", g.clone())),
            None => return Ok(None),
        }
    }
    if req.skip > 0 {
        extra.push(("skip", req.skip.to_string()));
    }
    Ok(Some(extra))
}

/// The id a stream or subtitle request goes out under: the episode's own id when there is one (blank counts as none),
/// otherwise the title's.
fn request_id(target: &PlayableRef) -> String {
    target.video_id.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).unwrap_or_else(|| target.id.to_stremio())
}

#[async_trait::async_trait]
impl MediaProvider for StremioProvider {
    fn manifest(&self) -> &ProviderManifest {
        &self.manifest
    }

    async fn get_catalog(&self, req: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
        if !self.manifest.supports(Resource::Catalog, req.media_type, None) {
            return Err(ProviderError::Unsupported(format!("catalog {}", req.catalog_id)));
        }
        let def = self
            .manifest
            .catalogs
            .iter()
            .find(|c| c.id == req.catalog_id && c.media_type == req.media_type)
            .ok_or_else(|| ProviderError::Unsupported(format!("catalog {}", req.catalog_id)))?;
        let Some(extra) = catalog_extras(def, req)? else {
            return Ok(CatalogPage { items: vec![], has_more: false });
        };
        let url = self.resource_url("catalog", stremio_type(req.media_type), &req.catalog_id, &extra);
        let json = self.get(url, CATALOG_LIMIT).await?;
        let items = parse_metas(&json, &self.manifest.id)?;
        let has_more = def.supports_skip && items.len() >= PAGE_SIZE_HINT;
        Ok(CatalogPage { items, has_more })
    }

    async fn get_metadata(&self, media_type: MediaType, id: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
        let raw = id.to_stremio();
        if !self.manifest.supports(Resource::Meta, media_type, Some(&raw)) {
            return Ok(None);
        }
        let url = self.resource_url("meta", stremio_type(media_type), &raw, &[]);
        let json = self.get(url, META_LIMIT).await?;
        parse_meta(&json, &self.manifest.id)
    }

    async fn get_streams(&self, target: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
        let raw = request_id(target);
        if !self.manifest.supports(Resource::Stream, target.media_type, Some(&raw)) {
            return Ok(vec![]);
        }
        let url = self.resource_url("stream", stremio_type(target.media_type), &raw, &[]);
        let json = self.get(url, STREAM_LIMIT).await?;
        parse_streams(&json, &self.manifest)
    }

    async fn get_subtitles(&self, target: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
        let raw = request_id(target);
        if !self.manifest.supports(Resource::Subtitles, target.media_type, Some(&raw)) {
            return Ok(vec![]);
        }
        let url = self.resource_url("subtitles", stremio_type(target.media_type), &raw, &[]);
        let json = self.get(url, STREAM_LIMIT).await?;
        parse_subtitles(&json, &self.manifest.id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_and_resource_urls() {
        let m = Url::parse("https://addon.example/abc%20cfg/manifest.json?x=1").unwrap();
        let base = base_url(&m).unwrap();
        assert_eq!(base.as_str(), "https://addon.example/abc%20cfg?x=1");
        let u = build_resource_url(&base, "stream", "series", "tt1:2:3", &[]);
        assert_eq!(u.as_str(), "https://addon.example/abc%20cfg/stream/series/tt1%3A2%3A3.json?x=1");
        let u = build_resource_url(&base, "catalog", "movie", "top", &[("search", "the matrix".into()), ("skip", "100".into())]);
        assert_eq!(u.as_str(), "https://addon.example/abc%20cfg/catalog/movie/top/search=the%20matrix&skip=100.json?x=1");
        // Ids can't escape the path or inject query parameters.
        let m_no_q = Url::parse("https://addon.example/abc%20cfg/manifest.json").unwrap();
        let base_no_q = base_url(&m_no_q).unwrap();
        let u = build_resource_url(&base_no_q, "meta", "movie", "../../admin?x#y", &[]);
        assert_eq!(u.path(), "/abc%20cfg/meta/movie/..%2F..%2Fadmin%3Fx%23y.json");
        assert!(u.query().is_none());
    }

    #[test]
    fn normalize_stremio_schemes_and_base_urls() {
        assert_eq!(
            normalize_manifest_url("  stremio://torrentio.strem.fun/providers=yts,eztv|sort=qualitysize/manifest.json  ").unwrap().as_str(),
            "https://torrentio.strem.fun/providers=yts,eztv|sort=qualitysize/manifest.json"
        );
        assert_eq!(
            normalize_manifest_url("STREMIO://localhost:7000/manifest.json").unwrap().as_str(),
            "http://localhost:7000/manifest.json"
        );
        assert_eq!(normalize_manifest_url("stremio://127.0.0.1:7000/cfg").unwrap().as_str(), "http://127.0.0.1:7000/cfg/manifest.json");
        assert_eq!(normalize_manifest_url("stremio://[::1]:7000/manifest.json").unwrap().as_str(), "http://[::1]:7000/manifest.json");
        assert_eq!(
            normalize_manifest_url("stremio://localhost.example.com/manifest.json").unwrap().as_str(),
            "https://localhost.example.com/manifest.json"
        );
        // Base URL without /manifest.json preserves config segment and query params.
        assert_eq!(
            normalize_manifest_url("https://addon.example/providers=yts,eztv|sort=qualitysize?token=abc").unwrap().as_str(),
            "https://addon.example/providers=yts,eztv|sort=qualitysize/manifest.json?token=abc"
        );
    }

    #[test]
    fn preserves_symbols_percent_encoding_and_base64_without_double_encoding() {
        // Raw symbols: | = , : ; + @
        let raw = "https://torrentio.strem.fun/providers=yts,eztv|sort=qualitysize|lang=en:es;fr+de@1/manifest.json";
        let norm = normalize_manifest_url(raw).unwrap();
        assert_eq!(norm.as_str(), raw);
        let base = base_url(&norm).unwrap();
        assert_eq!(
            build_resource_url(&base, "stream", "series", "tt0944947:1:2", &[]).as_str(),
            "https://torrentio.strem.fun/providers=yts,eztv|sort=qualitysize|lang=en:es;fr+de@1/stream/series/tt0944947%3A1%3A2.json"
        );

        // Pre-encoded %7C and %2F must not be double-encoded (%257C) or blindly unescaped (%2F -> /).
        let encoded = "https://addon.example/providers=yts%2Ceztv%7Ctoken=a%2Fb%3Dc/manifest.json";
        let norm_enc = normalize_manifest_url(encoded).unwrap();
        assert_eq!(norm_enc.as_str(), encoded);
        assert!(!norm_enc.as_str().contains("%257C"));
        assert!(norm_enc.as_str().contains("%2F"));
        let base_enc = base_url(&norm_enc).unwrap();
        assert_eq!(
            build_resource_url(&base_enc, "catalog", "movie", "top", &[]).as_str(),
            "https://addon.example/providers=yts%2Ceztv%7Ctoken=a%2Fb%3Dc/catalog/movie/top.json"
        );

        // Base64 / Base64URL config segments (Comet, MediaFusion, AIOStreams).
        let b64 = "https://comet.example/eyJpbmRleGVycyI6WyJ0b3JyZW50aW8iXSwicmVzb2x1dGlvbnMiOlsiNGsiXX0=/manifest.json";
        let norm_b64 = normalize_manifest_url(b64).unwrap();
        assert_eq!(norm_b64.as_str(), b64);
        let base_b64 = base_url(&norm_b64).unwrap();
        assert_eq!(
            build_resource_url(&base_b64, "stream", "movie", "tt0133093", &[]).as_str(),
            "https://comet.example/eyJpbmRleGVycyI6WyJ0b3JyZW50aW8iXSwicmVzb2x1dGlvbnMiOlsiNGsiXX0=/stream/movie/tt0133093.json"
        );

        // Deduplication key treats raw and percent-encoded delimiters identically.
        assert_eq!(
            canonical_manifest_key("https://torrentio.strem.fun/providers=yts,eztv|sort=qualitysize/manifest.json"),
            canonical_manifest_key("stremio://TORRENTIO.STREM.FUN/providers=yts%2ceztv%7Csort=qualitysize/manifest.json")
        );
    }

    #[tokio::test]
    async fn http_round_trip_with_raw_symbols_and_percent_encoded_config() {
        use nimbus_security::NetworkPolicy;
        use std::sync::{Arc, Mutex};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = seen.clone();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else { break };
                let sink = sink.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first_line = req.lines().next().unwrap_or("").to_owned();
                    sink.lock().unwrap().push(first_line.clone());
                    let body = if first_line.contains("/manifest.json") {
                        r#"{"id":"test.symbols","name":"Sym","version":"1.0.0","types":["series"],"resources":["stream"]}"#
                    } else {
                        r#"{"streams":[]}"#
                    };
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });

        let client = SafeHttpClient::new(NetworkPolicy::from_strings(&[&addr.to_string()]).0.shared());
        let raw_url = format!("http://{addr}/providers=yts,eztv|sort=qualitysize|qualityfilter=scr/manifest.json?lang=en");
        let provider = StremioProvider::load(client, &raw_url).await.unwrap();
        let _ = provider
            .get_streams(&PlayableRef {
                id: MediaId::from_stremio("tt0944947").unwrap(),
                media_type: MediaType::Episode,
                video_id: Some("tt0944947:1:2".into()),
            })
            .await
            .unwrap();

        let lines = seen.lock().unwrap().clone();
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].contains("/providers=yts,eztv|sort=qualitysize|qualityfilter=scr/manifest.json?lang=en"),
            "manifest request: {}",
            lines[0]
        );
        assert!(
            lines[1].contains("/providers=yts,eztv|sort=qualitysize|qualityfilter=scr/stream/series/tt0944947%3A1%3A2.json?lang=en"),
            "stream request: {}",
            lines[1]
        );
    }

    #[test]
    fn tv_catalogs_are_requested_as_tv() {
        // Regression: "tv" used to be folded into "channel", so live-TV add-ons
        // got /catalog/channel/… and answered 404.
        let m = parse_manifest(&serde_json::json!({
            "id": "x.tv", "name": "TV", "version": "1", "types": ["tv"], "resources": ["catalog", "stream"],
            "catalogs": [{"type": "tv", "id": "live"}]
        }))
        .unwrap();
        assert_eq!(m.catalogs[0].media_type, MediaType::Tv);
        let base = Url::parse("https://a.example/cfg").unwrap();
        let u = build_resource_url(&base, "catalog", stremio_type(m.catalogs[0].media_type), "live", &[]);
        assert_eq!(u.path(), "/cfg/catalog/tv/live.json");
    }

    #[test]
    fn rejects_non_manifest_url() {
        let m = Url::parse("https://addon.example/whatever.json").unwrap();
        assert!(base_url(&m).is_err());
    }

    fn def(f: impl FnOnce(&mut CatalogDef)) -> CatalogDef {
        let mut d = CatalogDef {
            id: "top".into(),
            media_type: MediaType::Movie,
            name: "Top".into(),
            supports_search: false,
            search_only: false,
            supports_skip: false,
            genres: vec![],
            genre_required: false,
        };
        f(&mut d);
        d
    }

    fn req(f: impl FnOnce(&mut CatalogRequest)) -> CatalogRequest {
        let mut r = CatalogRequest { catalog_id: "top".into(), media_type: MediaType::Movie, search: None, genre: None, skip: 0 };
        f(&mut r);
        r
    }

    #[test]
    fn catalog_requests_only_send_declared_extras() {
        // Nothing declared: a plain request has no extras, and paging or genre can't be asked for.
        assert_eq!(catalog_extras(&def(|_| {}), &req(|_| {})).unwrap(), Some(vec![]));
        assert_eq!(catalog_extras(&def(|_| {}), &req(|r| r.skip = 50)).unwrap(), None, "no skip support: nothing after page one");
        assert!(matches!(catalog_extras(&def(|_| {}), &req(|r| r.genre = Some("Action".into()))), Err(ProviderError::Unsupported(_))));
        // A blank genre is no genre.
        let with_genres = def(|d| {
            d.genres = vec!["Action".into(), "Drama".into()];
            d.genre_required = true;
        });
        assert_eq!(
            catalog_extras(&with_genres, &req(|r| r.genre = Some("   ".into()))).unwrap(),
            Some(vec![("genre", "Action".to_owned())])
        );
        assert_eq!(
            catalog_extras(&with_genres, &req(|r| r.genre = Some(" Drama ".into()))).unwrap(),
            Some(vec![("genre", "Drama".to_owned())])
        );
        // Paging and search are sent when declared.
        let full = def(|d| {
            d.supports_skip = true;
            d.supports_search = true;
        });
        let got = catalog_extras(
            &full,
            &req(|r| {
                r.skip = 100;
                r.search = Some(" matrix ".into());
            }),
        )
        .unwrap();
        assert_eq!(got, Some(vec![("search", "matrix".to_owned()), ("skip", "100".to_owned())]));
        // Search-only catalogs have nothing to show without a query.
        assert_eq!(catalog_extras(&def(|d| d.search_only = true), &req(|r| r.search = Some("  ".into()))).unwrap(), None);
    }

    #[test]
    fn blank_video_ids_fall_back_to_the_title_id() {
        let mut t = PlayableRef { id: MediaId::from_stremio("tt1").unwrap(), media_type: MediaType::Movie, video_id: Some("   ".into()) };
        assert_eq!(request_id(&t), "tt1");
        t.video_id = Some(String::new());
        assert_eq!(request_id(&t), "tt1");
        t.video_id = Some(" tt1:1:2 ".into());
        assert_eq!(request_id(&t), "tt1:1:2");
        t.video_id = None;
        assert_eq!(request_id(&t), "tt1");
    }
}
