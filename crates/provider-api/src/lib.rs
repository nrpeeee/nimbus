//! The contract between the application and any source of catalogs, metadata,
//! streams or subtitles. The UI never learns which protocol a result came from.

use nimbus_domain::{MediaDetails, MediaSummary, MediaType, PlayableRef, StreamDescriptor, SubtitleDescriptor};
use nimbus_security::SecurityError;
use serde::{Deserialize, Serialize};

// ───────────────────────────── manifest ─────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProviderProtocol {
    /// A Stremio-compatible add-on (`/manifest.json`).
    Stremio,
    /// The Nimbus custom provider API (`/v1/manifest`).
    NimbusV1,
    /// A personal Jellyfin media server.
    Jellyfin,
}

impl ProviderProtocol {
    pub fn as_str(self) -> &'static str {
        match self {
            ProviderProtocol::Stremio => "stremio",
            ProviderProtocol::NimbusV1 => "nimbusV1",
            ProviderProtocol::Jellyfin => "jellyfin",
        }
    }
}

impl std::str::FromStr for ProviderProtocol {
    type Err = ProviderError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stremio" => Ok(ProviderProtocol::Stremio),
            "nimbusv1" | "nimbus-v1" | "nimbus_v1" => Ok(ProviderProtocol::NimbusV1),
            "jellyfin" => Ok(ProviderProtocol::Jellyfin),
            other => Err(ProviderError::NotAManifest(format!("unknown provider protocol '{other}'"))),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Resource {
    Catalog,
    Meta,
    Stream,
    Subtitles,
}

/// One declared catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogDef {
    pub id: String,
    pub media_type: MediaType,
    pub name: String,
    pub supports_search: bool,
    /// The catalog only works with a search query (Stremio `extraRequired: ["search"]`).
    pub search_only: bool,
    pub supports_skip: bool,
    pub genres: Vec<String>,
    /// A genre must be chosen (Stremio `extraRequired: ["genre"]`).
    pub genre_required: bool,
}

/// A resource the provider serves, and what it serves it for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResourceDef {
    pub resource: Resource,
    pub types: Vec<MediaType>,
    /// If set, the provider only answers for ids with one of these prefixes
    /// (Stremio `idPrefixes`, compared against the raw provider id).
    pub id_prefixes: Option<Vec<String>>,
}

/// A provider's declared identity and capabilities, already validated.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderManifest {
    pub id: String,
    pub version: String,
    pub name: String,
    pub description: Option<String>,
    pub logo: Option<String>,
    pub protocol: ProviderProtocol,
    pub types: Vec<MediaType>,
    pub resources: Vec<ResourceDef>,
    pub catalogs: Vec<CatalogDef>,
    /// Streams from this provider carry expiring or signed URLs.
    pub expiring_urls: bool,
    /// The provider needs credentials the user must configure.
    pub requires_auth: bool,
}

impl ProviderManifest {
    /// Does this provider serve `resource` for this type and raw id?
    pub fn supports(&self, resource: Resource, media_type: MediaType, raw_id: Option<&str>) -> bool {
        self.resources.iter().any(|r| {
            // A resource that declares no types inherits the manifest's own list.
            let types = if r.types.is_empty() { &self.types } else { &r.types };
            r.resource == resource
                && (types.is_empty()
                    || types.contains(&media_type)
                    || (media_type == MediaType::Episode && types.contains(&MediaType::Series)))
                && match (&r.id_prefixes, raw_id) {
                    // An empty prefix list (Stremio `"idPrefixes": []`) means unrestricted, not "matches nothing".
                    (Some(prefixes), Some(id)) if !prefixes.is_empty() => prefixes.iter().any(|p| id.starts_with(p.as_str())),
                    _ => true,
                }
        })
    }

    pub fn has_resource(&self, resource: Resource) -> bool {
        self.resources.iter().any(|r| r.resource == resource)
    }
}

// ───────────────────────────── requests ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogRequest {
    pub catalog_id: String,
    pub media_type: MediaType,
    pub search: Option<String>,
    pub genre: Option<String>,
    pub skip: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogPage {
    pub items: Vec<MediaSummary>,
    /// The provider may have more items after these.
    pub has_more: bool,
}

// ───────────────────────────── errors ─────────────────────────────

#[derive(Debug, thiserror::Error)]
pub enum ProviderError {
    #[error(transparent)]
    Network(#[from] SecurityError),
    #[error("provider response was malformed: {0}")]
    Malformed(String),
    #[error("provider does not support {0}")]
    Unsupported(String),
    #[error("not a recognized provider manifest: {0}")]
    NotAManifest(String),
}

impl ProviderError {
    pub fn malformed(e: impl std::fmt::Display) -> Self {
        Self::Malformed(e.to_string())
    }
}

// ───────────────────────────── trait ─────────────────────────────

/// Any source of media. Implementations must validate and bound everything
/// they return; callers treat the results as trusted domain values.
#[async_trait::async_trait]
pub trait MediaProvider: Send + Sync {
    fn manifest(&self) -> &ProviderManifest;

    fn provider_id(&self) -> &str {
        &self.manifest().id
    }

    async fn get_catalog(&self, request: &CatalogRequest) -> Result<CatalogPage, ProviderError>;

    async fn get_metadata(&self, media_type: MediaType, id: &nimbus_domain::MediaId) -> Result<Option<MediaDetails>, ProviderError>;

    async fn get_streams(&self, target: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError>;

    /// Like [`Self::get_streams`], with additional known identifiers for the same title (e.g., IMDb, TMDB, TVDB)
    /// so multi-ID providers such as Jellyfin can resolve across identifier systems in one call.
    async fn get_streams_with_ids(
        &self,
        target: &PlayableRef,
        _alternate_ids: &[nimbus_domain::MediaId],
    ) -> Result<Vec<StreamDescriptor>, ProviderError> {
        self.get_streams(target).await
    }

    async fn get_subtitles(&self, target: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError>;
}

/// Shared structural check: http(s) scheme (matched on ASCII bytes, so a multi-byte character can never be sliced),
/// a non-empty authority, no control characters or whitespace anywhere, and bounded length.
fn has_valid_http_structure(raw: &str) -> bool {
    if raw.len() > nimbus_domain::limits::MAX_URL_LEN {
        return false;
    }
    let bytes = raw.as_bytes();
    let rest = if bytes.get(..8).is_some_and(|p| p.eq_ignore_ascii_case(b"https://")) {
        &raw[8..]
    } else if bytes.get(..7).is_some_and(|p| p.eq_ignore_ascii_case(b"http://")) {
        &raw[7..]
    } else {
        return false;
    };
    if bytes.iter().any(|b| b.is_ascii_control() || b.is_ascii_whitespace()) {
        return false;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    authority_end > 0
}

/// Only http(s) URLs pass (a stream, subtitle or page address). Anything else (`javascript:`, `file:`, data blobs) is
/// dropped. Where the address leads is the network policy's business later, which reports a blocked stream to the
/// user instead of hiding it, so this checks the scheme, structure and length only.
pub fn sanitize_http_url(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    has_valid_http_structure(raw).then(|| raw.to_owned())
}

/// Only image URLs with http(s) schemes reach the UI. Anything else
/// (`javascript:`, `file:`, data blobs) is dropped, as are URLs aimed at cloud-metadata hosts or carrying credentials.
/// The UI fetches artwork itself, outside the network policy, so this is the one place those are stopped.
pub fn sanitize_image_url(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    (has_valid_http_structure(raw) && !nimbus_security::is_never_allowed_url(raw)).then(|| raw.to_owned())
}

/// Validate provider-requested playback headers, dropping any that fail. Names are normalized by the validator, so a
/// repeated header (`User-Agent` / `user-agent`) keeps its last value and takes one slot, not two.
pub fn clean_headers<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> Vec<nimbus_domain::HttpHeader> {
    let mut out: Vec<nimbus_domain::HttpHeader> = Vec::new();
    for (k, v) in pairs {
        match nimbus_security::validate_header(k, v) {
            Ok((name, value)) => {
                if let Some(existing) = out.iter_mut().find(|h| h.name == name) {
                    existing.value = value;
                } else {
                    if out.len() >= nimbus_domain::limits::MAX_HEADERS {
                        break;
                    }
                    out.push(nimbus_domain::HttpHeader { name, value });
                }
            }
            Err(e) => tracing::warn!("dropping provider header: {e}"),
        }
    }
    out
}

/// Percent-encode like JavaScript's `encodeURIComponent`.
pub fn encode_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoding() {
        assert_eq!(encode_component("tt1:1:2"), "tt1%3A1%3A2");
        assert_eq!(encode_component("the matrix/../x"), "the%20matrix%2F..%2Fx");
        assert_eq!(encode_component("é"), "%C3%A9");
    }

    #[test]
    fn headers_are_filtered() {
        let h = clean_headers([("User-Agent", "x"), ("Host", "evil"), ("Referer", "a\r\nb")]);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].name, "user-agent");
    }

    #[test]
    fn images() {
        assert_eq!(sanitize_image_url(Some(" https://a/b.jpg ")), Some("https://a/b.jpg".into()));
        assert_eq!(sanitize_image_url(Some("javascript:alert(1)")), None);
        assert_eq!(sanitize_image_url(Some("data:image/png;base64,AAA")), None);
        assert_eq!(sanitize_image_url(None), None);
        assert_eq!(sanitize_image_url(Some("http://169.254.169.254/latest/meta-data")), None);
        assert_eq!(sanitize_image_url(Some("http://metadata.google.internal/x.png")), None);
        assert_eq!(sanitize_image_url(Some("https://user:pw@a/b.jpg")), None);
        assert_eq!(sanitize_image_url(Some("http://0.0.0.0/x.png")), None);
        // A stream aimed at a metadata address still reaches the policy, which reports it as blocked.
        assert_eq!(sanitize_http_url(Some("http://169.254.169.254/x")), Some("http://169.254.169.254/x".into()));
        assert_eq!(sanitize_http_url(Some("javascript:alert(1)")), None);
    }

    #[test]
    fn url_edge_cases() {
        assert_eq!(sanitize_http_url(Some("http://")), None);
        assert_eq!(sanitize_http_url(Some("https:///path")), None);
        assert_eq!(sanitize_http_url(Some("http:///etc/passwd")), None);
        assert_eq!(sanitize_http_url(Some("https://?q=1")), None);
        assert_eq!(sanitize_http_url(Some("https://example.com/a\r\nHeader: 1")), None);
        assert_eq!(sanitize_http_url(Some("https://example.com/a\0b")), None);
        assert_eq!(sanitize_http_url(Some("https://example.com/my file.mp4")), None);
        assert_eq!(sanitize_http_url(Some("HTTPS://example.com/x")), Some("HTTPS://example.com/x".into()));
        assert_eq!(sanitize_http_url(Some("http://éxample.com/stream.m3u8")), Some("http://éxample.com/stream.m3u8".into()));
        assert_eq!(sanitize_http_url(Some("é")), None);
        assert_eq!(sanitize_image_url(Some("https:///img.png")), None);
    }

    #[test]
    fn headers_deduplicate_by_normalized_name() {
        let h = clean_headers([("User-Agent", "first"), ("user-agent", "second")]);
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].name, "user-agent");
        assert_eq!(h[0].value, "second");
    }

    #[test]
    fn supports_falls_back_to_manifest_types() {
        let m = ProviderManifest {
            id: "x".into(),
            version: "1".into(),
            name: "X".into(),
            description: None,
            logo: None,
            protocol: ProviderProtocol::Stremio,
            types: vec![MediaType::Movie],
            resources: vec![ResourceDef { resource: Resource::Stream, types: vec![], id_prefixes: Some(vec![]) }],
            catalogs: vec![],
            expiring_urls: false,
            requires_auth: false,
        };
        assert!(m.supports(Resource::Stream, MediaType::Movie, Some("tt1")));
        assert!(!m.supports(Resource::Stream, MediaType::Series, Some("tt1")));
        assert!(!m.supports(Resource::Stream, MediaType::Episode, Some("tt1:1:1")));
    }

    #[test]
    fn supports_respects_prefixes_and_episode_mapping() {
        let m = ProviderManifest {
            id: "x".into(),
            version: "1".into(),
            name: "X".into(),
            description: None,
            logo: None,
            protocol: ProviderProtocol::Stremio,
            types: vec![MediaType::Series],
            resources: vec![ResourceDef {
                resource: Resource::Stream,
                types: vec![MediaType::Series],
                id_prefixes: Some(vec!["tt".into()]),
            }],
            catalogs: vec![],
            expiring_urls: false,
            requires_auth: false,
        };
        assert!(m.supports(Resource::Stream, MediaType::Series, Some("tt1")));
        assert!(m.supports(Resource::Stream, MediaType::Episode, Some("tt1:1:1")));
        assert!(!m.supports(Resource::Stream, MediaType::Series, Some("kitsu:1")));
        assert!(!m.supports(Resource::Stream, MediaType::Movie, Some("tt1")));
        assert!(!m.supports(Resource::Meta, MediaType::Series, None));
    }

    #[test]
    fn protocol_round_trips() {
        for p in [ProviderProtocol::Stremio, ProviderProtocol::NimbusV1, ProviderProtocol::Jellyfin] {
            assert_eq!(p.as_str().parse::<ProviderProtocol>().unwrap(), p);
        }
        assert!("nimbus-v1".parse::<ProviderProtocol>().unwrap() == ProviderProtocol::NimbusV1);
        assert!("JELLYFIN".parse::<ProviderProtocol>().unwrap() == ProviderProtocol::Jellyfin);
        assert!("unknown".parse::<ProviderProtocol>().is_err());
    }
}
