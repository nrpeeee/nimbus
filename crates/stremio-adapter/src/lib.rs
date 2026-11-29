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
        let url = client.check_url(manifest_url)?;
        let (final_url, json): (Url, serde_json::Value) = client.get_json(url.as_str(), MANIFEST_LIMIT).await?;
        let manifest = parse_manifest(&json)?;
        Ok(Self { client, base: base_url(&final_url)?, manifest })
    }

    /// Rebuild from a manifest already validated and stored locally.
    pub fn from_cached(client: SafeHttpClient, manifest_url: &str, manifest: ProviderManifest) -> Result<Self, ProviderError> {
        let url = client.check_url(manifest_url)?;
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

/// The add-on's base URL: the manifest URL minus a trailing `manifest.json`.
pub fn base_url(manifest_url: &Url) -> Result<Url, ProviderError> {
    let mut base = manifest_url.clone();
    base.set_query(None);
    base.set_fragment(None);
    let path = base.path().to_owned();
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
        assert_eq!(base.as_str(), "https://addon.example/abc%20cfg");
        let u = build_resource_url(&base, "stream", "series", "tt1:2:3", &[]);
        assert_eq!(u.as_str(), "https://addon.example/abc%20cfg/stream/series/tt1%3A2%3A3.json");
        let u = build_resource_url(&base, "catalog", "movie", "top", &[("search", "the matrix".into()), ("skip", "100".into())]);
        assert_eq!(u.as_str(), "https://addon.example/abc%20cfg/catalog/movie/top/search=the%20matrix&skip=100.json");
        // Ids can't escape the path.
        let u = build_resource_url(&base, "meta", "movie", "../../admin?x#y", &[]);
        assert_eq!(u.path(), "/abc%20cfg/meta/movie/..%2F..%2Fadmin%3Fx%23y.json");
        assert!(u.query().is_none());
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
