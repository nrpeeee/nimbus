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
use nimbus_provider_api::{CatalogPage, CatalogRequest, MediaProvider, ProviderError, ProviderManifest, Resource, encode_component};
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

#[async_trait::async_trait]
impl MediaProvider for StremioProvider {
    fn manifest(&self) -> &ProviderManifest {
        &self.manifest
    }

    async fn get_catalog(&self, req: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
        let def = self
            .manifest
            .catalogs
            .iter()
            .find(|c| c.id == req.catalog_id && c.media_type == req.media_type)
            .ok_or_else(|| ProviderError::Unsupported(format!("catalog {}", req.catalog_id)))?;
        let mut extra: Vec<(&str, String)> = Vec::new();
        if let Some(q) = req.search.as_deref().filter(|q| !q.trim().is_empty()) {
            if !def.supports_search {
                return Err(ProviderError::Unsupported("search".into()));
            }
            extra.push(("search", q.trim().chars().take(200).collect()));
        } else if def.search_only {
            return Ok(CatalogPage { items: vec![], has_more: false });
        }
        if let Some(g) = &req.genre {
            extra.push(("genre", g.clone()));
        } else if def.genre_required {
            match def.genres.first() {
                Some(g) => extra.push(("genre", g.clone())),
                None => return Ok(CatalogPage { items: vec![], has_more: false }),
            }
        }
        if req.skip > 0 {
            extra.push(("skip", req.skip.to_string()));
        }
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
        let raw = target.video_id.clone().unwrap_or_else(|| target.id.to_stremio());
        if !self.manifest.supports(Resource::Stream, target.media_type, Some(&raw)) {
            return Ok(vec![]);
        }
        let url = self.resource_url("stream", stremio_type(target.media_type), &raw, &[]);
        let json = self.get(url, STREAM_LIMIT).await?;
        parse_streams(&json, &self.manifest)
    }

    async fn get_subtitles(&self, target: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
        let raw = target.video_id.clone().unwrap_or_else(|| target.id.to_stremio());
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
}
