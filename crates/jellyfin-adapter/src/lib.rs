//! Jellyfin personal media server adapter.
//!
//! All requests go through [`SafeHttpClient`], so private/LAN server addresses
//! trigger Nimbus's `localNeedsApproval` gate until explicitly approved on each
//! device. The API token is held in memory only for HTTP requests and is stored
//! exclusively in the platform `SecretStore` (`provider.secret.<provider_id>`).

pub mod parse;

use nimbus_domain::limits;
use nimbus_domain::{MediaDetails, MediaId, MediaType, PlayableRef, StreamDescriptor, SubtitleDescriptor};
use nimbus_provider_api::{CatalogPage, CatalogRequest, MediaProvider, ProviderError, ProviderManifest, Resource, encode_component};
use nimbus_security::{SafeHttpClient, SecurityError};
use parse::{
    WireAuthResponse, WireBaseItem, WireItemsResponse, WireSystemInfo, WireUser, build_manifest, parse_details, parse_direct_play_streams,
    parse_season_episode, parse_subtitles, parse_summary, to_jellyfin_provider_id,
};
use serde::Serialize;
use url::Url;

const INFO_LIMIT: usize = 256 * 1024;
const LIST_LIMIT: usize = 8 * 1024 * 1024;
const ITEM_LIMIT: usize = 4 * 1024 * 1024;
const PAGE_SIZE: u32 = 50;
/// For search results that are played straight away, so they carry their files.
const ITEM_FIELDS: &str = "ProviderIds,Overview,Genres,MediaSources,RunTimeTicks";
/// For catalog pages and episode lists, which never read a file's details. `MediaSources` is by far the largest field.
const LIST_FIELDS: &str = "ProviderIds,Overview,Genres,RunTimeTicks";
/// For looking a title up to show its details page.
const METADATA_FIELDS: &str = "ProviderIds,Overview,Genres,RunTimeTicks,People";
const DETAIL_FIELDS: &str = "ProviderIds,Overview,Genres,MediaSources,RunTimeTicks,People";

/// Result of authenticating against a Jellyfin server (API key or username/password exchange).
/// Never retains the user's password.
#[derive(Debug, Clone)]
pub struct JellyfinAuth {
    pub base_url: Url,
    pub user_id: String,
    pub access_token: String,
    pub server_id: String,
    pub server_name: String,
    pub version: String,
}

/// Normalize a user-supplied Jellyfin server base URL (trim, strip trailing slashes, query, and fragment).
pub fn normalize_server_url(raw: &str) -> Result<Url, ProviderError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ProviderError::NotAManifest("Enter a Jellyfin server URL".into()));
    }
    let with_scheme = if trimmed.contains("://") { trimmed.to_owned() } else { format!("http://{trimmed}") };
    let mut url = Url::parse(&with_scheme).map_err(|e| ProviderError::NotAManifest(format!("invalid server URL: {e}")))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ProviderError::NotAManifest("server URL must start with http:// or https://".into()));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(ProviderError::NotAManifest("server URL must include a host".into()));
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(ProviderError::Network(SecurityError::CredentialsInUrl));
    }
    url.set_query(None);
    url.set_fragment(None);
    let path = url.path().trim_end_matches('/').to_owned();
    url.set_path(&path);
    Ok(url)
}

/// Sanitize a per-install UUID into a safe Jellyfin `DeviceId` token (prevents session collisions across installs).
pub fn sanitize_device_id(raw: &str) -> String {
    let cleaned: String = raw.trim().chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).take(64).collect();
    if cleaned.is_empty() { "nimbus".to_owned() } else { cleaned }
}

/// Format the Jellyfin `Authorization: MediaBrowser ...` header value.
pub fn media_browser_auth_value(device_id: &str, token: Option<&str>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let dev = sanitize_device_id(device_id);
    match token.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => {
            let safe_token: String = t.chars().filter(|c| !c.is_control() && *c != '"').collect();
            format!("MediaBrowser Client=\"Nimbus\", Device=\"Nimbus\", DeviceId=\"{dev}\", Version=\"{version}\", Token=\"{safe_token}\"")
        }
        None => format!("MediaBrowser Client=\"Nimbus\", Device=\"Nimbus\", DeviceId=\"{dev}\", Version=\"{version}\""),
    }
}

fn auth_header(device_id: &str, token: Option<&str>) -> Vec<(String, String)> {
    vec![("Authorization".to_owned(), media_browser_auth_value(device_id, token))]
}

fn join_url(base: &Url, path: &str, query: &[(&str, String)]) -> Url {
    let mut u = base.clone();
    let base_path = base.path().trim_end_matches('/');
    u.set_path(&format!("{base_path}{path}"));
    if !query.is_empty() {
        u.query_pairs_mut().extend_pairs(query.iter().map(|(k, v)| (*k, v.as_str())));
    }
    u
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct AuthByNameBody<'a> {
    username: &'a str,
    pw: &'a str,
}

/// Exchange a username and password for `(user_id, access_token)` via `/Users/AuthenticateByName`.
/// The password is sent once over `SafeHttpClient` and never stored.
pub async fn authenticate_by_name(
    client: &SafeHttpClient,
    raw_url: &str,
    username: &str,
    password: &str,
    device_id: &str,
) -> Result<JellyfinAuth, ProviderError> {
    let base = normalize_server_url(raw_url)?;
    let _ = client.check_url(base.as_str())?;
    let user = username.trim();
    if user.is_empty() {
        return Err(ProviderError::NotAManifest("Enter a Jellyfin username".into()));
    }
    let url = join_url(&base, "/Users/AuthenticateByName", &[]);
    let (_, auth): (_, WireAuthResponse) =
        client.post_json(url.as_str(), &auth_header(device_id, None), &AuthByNameBody { username: user, pw: password }, INFO_LIMIT).await?;
    let token = auth.access_token.trim().to_owned();
    if token.is_empty() {
        return Err(ProviderError::malformed("Jellyfin did not return an access token"));
    }
    let info = fetch_system_info(client, &base, device_id, &token).await?;
    Ok(JellyfinAuth {
        base_url: base,
        user_id: auth.user.id,
        access_token: token,
        server_id: info.id.unwrap_or_else(|| "jellyfin".to_owned()),
        server_name: info.server_name.unwrap_or_else(|| "Jellyfin".to_owned()),
        version: info.version.unwrap_or_else(|| "1.0.0".to_owned()),
    })
}

/// Verify an API key against a Jellyfin server and resolve the active user ID.
pub async fn authenticate_with_api_key(
    client: &SafeHttpClient,
    raw_url: &str,
    api_key: &str,
    device_id: &str,
) -> Result<JellyfinAuth, ProviderError> {
    let base = normalize_server_url(raw_url)?;
    let _ = client.check_url(base.as_str())?;
    let token = api_key.trim();
    if token.is_empty() {
        return Err(ProviderError::NotAManifest("Enter a Jellyfin API key".into()));
    }
    let info = fetch_system_info(client, &base, device_id, token).await?;
    let user_id = resolve_user_id(client, &base, device_id, token).await?;
    Ok(JellyfinAuth {
        base_url: base,
        user_id,
        access_token: token.to_owned(),
        server_id: info.id.unwrap_or_else(|| "jellyfin".to_owned()),
        server_name: info.server_name.unwrap_or_else(|| "Jellyfin".to_owned()),
        version: info.version.unwrap_or_else(|| "1.0.0".to_owned()),
    })
}

async fn fetch_system_info(client: &SafeHttpClient, base: &Url, device_id: &str, token: &str) -> Result<WireSystemInfo, ProviderError> {
    let url = join_url(base, "/System/Info", &[]);
    let (_, info): (_, WireSystemInfo) =
        client.get_json_with_headers(url.as_str(), &auth_header(device_id, Some(token)), INFO_LIMIT).await?;
    Ok(info)
}

async fn resolve_user_id(client: &SafeHttpClient, base: &Url, device_id: &str, token: &str) -> Result<String, ProviderError> {
    let headers = auth_header(device_id, Some(token));
    let me_url = join_url(base, "/Users/Me", &[]);
    if let Ok((_, user)) = client.get_json_with_headers::<WireUser>(me_url.as_str(), &headers, INFO_LIMIT).await
        && !user.id.trim().is_empty()
    {
        return Ok(user.id);
    }
    let users_url = join_url(base, "/Users", &[]);
    let (_, users): (_, Vec<WireUser>) = client.get_json_with_headers(users_url.as_str(), &headers, INFO_LIMIT).await?;
    users
        .into_iter()
        .map(|u| u.id)
        .find(|id| !id.trim().is_empty())
        .ok_or_else(|| ProviderError::malformed("Jellyfin server returned no users for this API key"))
}

pub struct JellyfinProvider {
    client: SafeHttpClient,
    base: Url,
    user_id: String,
    api_key: String,
    device_id: String,
    manifest: ProviderManifest,
}

impl JellyfinProvider {
    /// Connect to a Jellyfin server using an already-authenticated [`JellyfinAuth`] and fetch its libraries.
    pub async fn connect(client: SafeHttpClient, auth: JellyfinAuth, device_id: &str) -> Result<Self, ProviderError> {
        let device_id = sanitize_device_id(device_id);
        let views_url = join_url(&auth.base_url, &format!("/Users/{}/Views", encode_component(&auth.user_id)), &[]);
        let (_, views): (_, WireItemsResponse) =
            client.get_json_with_headers(views_url.as_str(), &auth_header(&device_id, Some(&auth.access_token)), LIST_LIMIT).await?;
        let manifest = build_manifest(&auth.server_id, &auth.server_name, &auth.version, &views.items);
        Ok(Self { client, base: auth.base_url, user_id: auth.user_id, api_key: auth.access_token, device_id, manifest })
    }

    /// Rebuild a provider from a cached manifest and secret token retrieved from `SecretStore`.
    pub fn from_cached(
        client: SafeHttpClient,
        base_url: &str,
        api_key: String,
        user_id: String,
        device_id: &str,
        manifest: ProviderManifest,
    ) -> Result<Self, ProviderError> {
        let base = normalize_server_url(base_url)?;
        let _ = client.check_url(base.as_str())?;
        Ok(Self { client, base, user_id, api_key, device_id: sanitize_device_id(device_id), manifest })
    }

    pub fn base_url(&self) -> &Url {
        &self.base
    }

    pub fn user_id(&self) -> &str {
        &self.user_id
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, String)],
        limit: usize,
    ) -> Result<T, ProviderError> {
        let url = join_url(&self.base, path, query);
        Ok(self.client.get_json_with_headers(url.as_str(), &auth_header(&self.device_id, Some(&self.api_key)), limit).await?.1)
    }

    async fn fetch_item_by_id(&self, item_id: &str) -> Result<Option<WireBaseItem>, ProviderError> {
        let path = format!("/Users/{}/Items/{}", encode_component(&self.user_id), encode_component(item_id));
        match self.get_json::<WireBaseItem>(&path, &[("Fields", DETAIL_FIELDS.to_owned())], ITEM_LIMIT).await {
            Ok(item) => Ok(Some(item)),
            Err(ProviderError::Network(SecurityError::HttpStatus { status: 404, .. })) => Ok(None),
            Err(e) => Err(e),
        }
    }

    async fn find_by_provider_ids(
        &self,
        include_types: &str,
        ids: &[MediaId],
        fields: &str,
    ) -> Result<Option<WireBaseItem>, ProviderError> {
        let eq: Vec<String> = ids.iter().filter_map(to_jellyfin_provider_id).collect();
        if eq.is_empty() {
            return Ok(None);
        }
        let path = format!("/Users/{}/Items", encode_component(&self.user_id));
        let query = vec![
            ("Recursive", "true".to_owned()),
            ("IncludeItemTypes", include_types.to_owned()),
            ("AnyProviderIdEquals", eq.join(",")),
            ("Fields", fields.to_owned()),
            ("Limit", "1".to_owned()),
        ];
        let resp: WireItemsResponse = self.get_json(&path, &query, LIST_LIMIT).await?;
        Ok(resp.items.into_iter().next())
    }

    async fn fetch_episodes(&self, series_id: &str, season: Option<u32>, fields: &str) -> Result<Vec<WireBaseItem>, ProviderError> {
        let path = format!("/Shows/{}/Episodes", encode_component(series_id));
        let mut query = vec![("UserId", self.user_id.clone()), ("Fields", fields.to_owned())];
        if let Some(s) = season {
            query.push(("Season", s.to_string()));
        }
        let resp: WireItemsResponse = self.get_json(&path, &query, LIST_LIMIT).await?;
        Ok(resp.items)
    }

    async fn resolve_playable_item(&self, target: &PlayableRef, alternate_ids: &[MediaId]) -> Result<Option<WireBaseItem>, ProviderError> {
        let all_ids: Vec<MediaId> = std::iter::once(target.id.clone()).chain(alternate_ids.iter().cloned()).collect();

        // Direct Jellyfin item IDs take priority (zero extra search round-trips).
        if target.media_type == MediaType::Movie {
            if let Some(jf) = all_ids.iter().find(|id| id.namespace() == "jellyfin") {
                return self.fetch_item_by_id(jf.value()).await;
            }
            return self.find_by_provider_ids("Movie", &all_ids, ITEM_FIELDS).await;
        }

        // Series / Episode resolution.
        if let Some(vid) = target.video_id.as_deref() {
            if let Some((season, episode)) = parse_season_episode(vid) {
                let series_id = match all_ids.iter().find(|id| id.namespace() == "jellyfin") {
                    Some(jf) => jf.value().to_owned(),
                    None => match self.find_by_provider_ids("Series", &all_ids, "ProviderIds").await? {
                        Some(series) => series.id,
                        None => return Ok(None),
                    },
                };
                // The season is listed without files, then only the wanted episode is fetched with them.
                let episodes = match self.fetch_episodes(&series_id, Some(season), "").await {
                    Ok(episodes) => episodes,
                    Err(ProviderError::Network(SecurityError::HttpStatus { status: 404, .. })) => return Ok(None),
                    Err(e) => return Err(e),
                };
                return match episodes.into_iter().find(|e| e.index_number == Some(episode)) {
                    Some(found) => self.fetch_item_by_id(&found.id).await,
                    None => Ok(None),
                };
            }
            // Otherwise `video_id` is likely a Jellyfin episode item ID directly.
            return self.fetch_item_by_id(vid).await;
        }

        if let Some(jf) = all_ids.iter().find(|id| id.namespace() == "jellyfin") {
            return self.fetch_item_by_id(jf.value()).await;
        }
        self.find_by_provider_ids("Movie,Episode", &all_ids, ITEM_FIELDS).await
    }
}

#[async_trait::async_trait]
impl MediaProvider for JellyfinProvider {
    fn manifest(&self) -> &ProviderManifest {
        &self.manifest
    }

    async fn get_catalog(&self, req: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
        if !self.manifest.supports(Resource::Catalog, req.media_type, None) {
            return Ok(CatalogPage { items: vec![], has_more: false });
        }
        let include_type = match req.media_type {
            MediaType::Movie => "Movie",
            MediaType::Series => "Series",
            MediaType::Episode => "Episode",
            _ => return Ok(CatalogPage { items: vec![], has_more: false }),
        };
        let path = format!("/Users/{}/Items", encode_component(&self.user_id));
        let mut query = vec![
            ("ParentId", req.catalog_id.clone()),
            ("IncludeItemTypes", include_type.to_owned()),
            ("Recursive", "true".to_owned()),
            ("Fields", LIST_FIELDS.to_owned()),
            ("StartIndex", req.skip.to_string()),
            ("Limit", PAGE_SIZE.to_string()),
        ];
        if let Some(s) = req.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            query.push(("SearchTerm", s.chars().take(200).collect()));
        }
        if let Some(g) = req.genre.as_deref().map(str::trim).filter(|g| !g.is_empty()) {
            query.push(("Genres", g.chars().take(64).collect()));
        }
        let resp: WireItemsResponse = self.get_json(&path, &query, LIST_LIMIT).await?;
        let total = resp.total_record_count.unwrap_or(0);
        let items: Vec<_> = resp
            .items
            .into_iter()
            .take(limits::MAX_CATALOG_ITEMS)
            .filter_map(|i| parse_summary(&self.base, &self.manifest.id, &i))
            .collect();
        let has_more = u64::from(req.skip) + (items.len() as u64) < total;
        Ok(CatalogPage { items, has_more })
    }

    async fn get_metadata(&self, media_type: MediaType, id: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
        let item = if id.namespace() == "jellyfin" {
            self.fetch_item_by_id(id.value()).await?
        } else {
            let include = match media_type {
                MediaType::Movie => "Movie",
                MediaType::Series => "Series",
                MediaType::Episode => "Episode",
                _ => return Ok(None),
            };
            self.find_by_provider_ids(include, std::slice::from_ref(id), METADATA_FIELDS).await?
        };
        let Some(item) = item else { return Ok(None) };
        let episodes = if item.item_type.as_deref().is_some_and(|t| t.eq_ignore_ascii_case("series")) {
            self.fetch_episodes(&item.id, None, LIST_FIELDS).await.unwrap_or_default()
        } else {
            vec![]
        };
        Ok(parse_details(&self.base, &self.manifest.id, &item, &episodes))
    }

    async fn get_streams(&self, target: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
        self.get_streams_with_ids(target, &[]).await
    }

    async fn get_streams_with_ids(&self, target: &PlayableRef, alternate_ids: &[MediaId]) -> Result<Vec<StreamDescriptor>, ProviderError> {
        let Some(item) = self.resolve_playable_item(target, alternate_ids).await? else {
            return Ok(vec![]);
        };
        Ok(parse_direct_play_streams(&self.base, &self.api_key, &self.device_id, &self.manifest.id, &self.manifest.name, &item))
    }

    async fn get_subtitles(&self, target: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
        let Some(item) = self.resolve_playable_item(target, &[]).await? else {
            return Ok(vec![]);
        };
        let mut out = Vec::new();
        for ms in &item.media_sources {
            let ms_id = ms.id.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or(item.id.trim());
            out.extend(parse_subtitles(
                &self.base,
                &self.api_key,
                &self.device_id,
                &self.manifest.id,
                item.id.trim(),
                ms_id,
                &ms.media_streams,
            ));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::StreamSource;
    use nimbus_provider_api::ProviderProtocol;
    use nimbus_security::NetworkPolicy;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    async fn spawn_mock_jellyfin() -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let sink = requests.clone();

        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                let sink = sink.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 8192];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]).to_string();
                    let first_line = req.lines().next().unwrap_or("").to_owned();
                    sink.lock().unwrap().push(req.clone());

                    let body = if first_line.starts_with("POST /Users/AuthenticateByName ") {
                        r#"{"User":{"Id":"u1","Name":"Alice"},"AccessToken":"tok-from-signin"}"#.to_owned()
                    } else if first_line.starts_with("GET /System/Info ") {
                        r#"{"Id":"srv-42","ServerName":"HomeNAS","Version":"10.9.11"}"#.to_owned()
                    } else if first_line.starts_with("GET /Users/Me ") {
                        r#"{"Id":"u1","Name":"Alice"}"#.to_owned()
                    } else if first_line.starts_with("GET /Users/u1/Views ") {
                        r#"{"Items":[
                            {"Id":"lib-movies","Name":"Movies","CollectionType":"movies"},
                            {"Id":"lib-tv","Name":"TV Shows","CollectionType":"tvshows"},
                            {"Id":"lib-music","Name":"Music","CollectionType":"music"}
                        ],"TotalRecordCount":3}"#
                            .to_owned()
                    } else if first_line.contains("/Users/u1/Items/ep-102") {
                        r#"{
                            "Id":"ep-102","Name":"Cat's in the Bag...","Type":"Episode",
                            "ParentIndexNumber":1,"IndexNumber":2,
                            "ProviderIds":{"Imdb":"tt1054724"},
                            "MediaSources":[{
                                "Id":"ms-ep-102","Name":"Breaking.Bad.S01E02.1080p.mkv",
                                "Path":"/media/tv/Breaking.Bad.S01E02.1080p.mkv",
                                "Container":"mkv","Size":2147483648,
                                "MediaStreams":[
                                    {"Index":0,"Type":"Video","Codec":"h264","Width":1920,"Height":1080,"VideoRange":"SDR"},
                                    {"Index":1,"Type":"Audio","Codec":"eac3","Channels":6,"Language":"eng","DisplayTitle":"English DDP 5.1"}
                                ]
                            }]
                        }"#
                        .to_owned()
                    } else if first_line.contains("/Shows/ser-1/Episodes") {
                        r#"{"Items":[
                            {
                                "Id":"ep-102","Name":"Cat's in the Bag...","Type":"Episode",
                                "ParentIndexNumber":1,"IndexNumber":2,
                                "MediaSources":[{
                                    "Id":"ms-ep-102","Name":"Breaking.Bad.S01E02.1080p.mkv",
                                    "Path":"/media/tv/Breaking.Bad.S01E02.1080p.mkv",
                                    "Container":"mkv","Size":2147483648,
                                    "MediaStreams":[
                                        {"Index":0,"Type":"Video","Codec":"h264","Width":1920,"Height":1080,"VideoRange":"SDR"},
                                        {"Index":1,"Type":"Audio","Codec":"eac3","Channels":6,"Language":"eng","DisplayTitle":"English DDP 5.1"}
                                    ]
                                }]
                            }
                        ],"TotalRecordCount":1}"#
                            .to_owned()
                    } else if first_line.contains("AnyProviderIdEquals=") && first_line.contains("IncludeItemTypes=Series") {
                        r#"{"Items":[{"Id":"ser-1","Name":"Breaking Bad","Type":"Series","ProviderIds":{"Imdb":"tt0903747","Tmdb":"1396"}}],"TotalRecordCount":1}"#.to_owned()
                    } else if first_line.contains("AnyProviderIdEquals=") && first_line.contains("Tmdb.603") {
                        r#"{
                            "Items":[{
                                "Id":"mov-matrix","Name":"The Matrix","Type":"Movie","ProductionYear":1999,
                                "Overview":"A computer hacker learns the truth.",
                                "Genres":["Sci-Fi","Action"],
                                "RunTimeTicks":81600000000,
                                "ProviderIds":{"Imdb":"tt0133093","Tmdb":"603","Tvdb":"169"},
                                "MediaSources":[{
                                    "Id":"ms-matrix-4k","Name":"The.Matrix.1999.2160p.Remux.mkv",
                                    "Path":"/media/movies/The.Matrix.1999.2160p.Remux.mkv",
                                    "Container":"mkv","Size":42949672960,
                                    "MediaStreams":[
                                        {"Index":0,"Type":"Video","Codec":"hevc","Width":3840,"Height":2160,"VideoRange":"HDR","VideoRangeType":"DOVIWithHDR10"},
                                        {"Index":1,"Type":"Audio","Codec":"truehd","Channels":8,"Language":"eng","DisplayTitle":"TrueHD 7.1 Atmos"},
                                        {"Index":2,"Type":"Subtitle","Codec":"subrip","Language":"eng","DisplayTitle":"English (SRT)","IsExternal":true,"IsTextSubtitleStream":true},
                                        {"Index":3,"Type":"Subtitle","Codec":"ass","Language":"jpn","DisplayTitle":"Japanese (ASS)","IsExternal":false,"IsTextSubtitleStream":true,"DeliveryUrl":"/Videos/mov-matrix/ms-matrix-4k/Subtitles/3/0/Stream.ass"},
                                        {"Index":4,"Type":"Subtitle","Codec":"srt","Language":"fra","DisplayTitle":"Third-Party Sub","IsExternal":true,"IsTextSubtitleStream":true,"DeliveryUrl":"https://thirdparty.example/subs/matrix.srt"},
                                        {"Index":5,"Type":"Subtitle","Codec":"srt","Language":"deu","DisplayTitle":"Proto-Rel Sub","IsExternal":true,"IsTextSubtitleStream":true,"DeliveryUrl":"//evil.example/subs/matrix.srt"}
                                    ]
                                }]
                            }],
                            "TotalRecordCount":1
                        }"#
                        .to_owned()
                    } else if first_line.contains("/Users/u1/Items?") {
                        r#"{
                            "Items":[{
                                "Id":"mov-matrix","Name":"The Matrix","Type":"Movie","ProductionYear":1999,
                                "Overview":"A computer hacker learns the truth.",
                                "Genres":["Sci-Fi"],
                                "RunTimeTicks":81600000000,
                                "ProviderIds":{"Imdb":"tt0133093","Tmdb":"603","Tvdb":"169"},
                                "MediaSources":[{
                                    "Id":"ms-matrix-4k","Name":"The.Matrix.1999.2160p.Remux.mkv",
                                    "Path":"/media/movies/The.Matrix.1999.2160p.Remux.mkv",
                                    "Container":"mkv","Size":42949672960,
                                    "MediaStreams":[
                                        {"Index":0,"Type":"Video","Codec":"hevc","Width":3840,"Height":2160,"VideoRange":"HDR","VideoRangeType":"DOVIWithHDR10"}
                                    ]
                                }]
                            }],
                            "TotalRecordCount":1
                        }"#
                        .to_owned()
                    } else {
                        let resp = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                        let _ = socket.write_all(resp.as_bytes()).await;
                        return;
                    };

                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(resp.as_bytes()).await;
                });
            }
        });

        (format!("http://{addr}"), requests)
    }

    fn client_for(base_url: &str) -> SafeHttpClient {
        let u = Url::parse(base_url).unwrap();
        let host = format!("{}:{}", u.host_str().unwrap(), u.port_or_known_default().unwrap());
        SafeHttpClient::new(NetworkPolicy::from_strings(&[host.as_str()]).0.shared())
    }

    #[tokio::test]
    async fn unapproved_lan_server_is_blocked_by_safe_http_client() {
        let (base, _) = spawn_mock_jellyfin().await;
        let blocked = SafeHttpClient::new(NetworkPolicy::default().shared());
        let err = authenticate_with_api_key(&blocked, &base, "secret-key", "install-uuid-1").await.unwrap_err();
        assert!(matches!(err, ProviderError::Network(SecurityError::DestinationBlocked { .. })), "{err:?}");
    }

    #[tokio::test]
    async fn authenticates_by_name_and_maps_libraries_items_and_direct_play_streams() {
        let (base, requests) = spawn_mock_jellyfin().await;
        let client = client_for(&base);
        let dev_id = "550e8400-e29b-41d4-a716-446655440000";

        let auth = authenticate_by_name(&client, &base, "Alice", "s3cr3t-pw", dev_id).await.unwrap();
        assert_eq!(auth.user_id, "u1");
        assert_eq!(auth.access_token, "tok-from-signin");
        assert_eq!(auth.server_name, "HomeNAS");

        let provider = JellyfinProvider::connect(client, auth, dev_id).await.unwrap();
        let m = provider.manifest();
        assert_eq!(m.protocol, ProviderProtocol::Jellyfin);
        assert_eq!(m.id, "jellyfin.srv42");
        assert_eq!(m.catalogs.len(), 2, "music library skipped; movies + tv kept");

        // Catalog mapping + ProviderIds -> alternate_ids
        let page = provider
            .get_catalog(&CatalogRequest {
                catalog_id: "lib-movies".into(),
                media_type: MediaType::Movie,
                search: Some("Matrix".into()),
                genre: None,
                skip: 0,
            })
            .await
            .unwrap();
        assert_eq!(page.items.len(), 1);
        let item = &page.items[0];
        assert_eq!(item.id, MediaId::new("jellyfin", "mov-matrix").unwrap());
        assert_eq!(
            item.alternate_ids,
            vec![MediaId::imdb("tt0133093").unwrap(), MediaId::new("tmdb", "603").unwrap(), MediaId::new("tvdb", "169").unwrap(),]
        );
        // Poster URL must never embed the API token.
        assert!(!item.poster.as_deref().unwrap_or("").contains("tok-from-signin"));

        // Cross-ID stream lookup using alternate TMDB id
        let streams = provider
            .get_streams_with_ids(
                &PlayableRef { media_type: MediaType::Movie, id: MediaId::imdb("tt9999999").unwrap(), video_id: None },
                &[MediaId::new("tmdb", "603").unwrap()],
            )
            .await
            .unwrap();
        assert_eq!(streams.len(), 1);
        let s = &streams[0];
        assert!(!s.expires);
        assert_eq!(s.size_bytes, Some(42_949_672_960));
        assert_eq!(s.filename.as_deref(), Some("The.Matrix.1999.2160p.Remux.mkv"));
        match &s.source {
            StreamSource::Url { url } => {
                assert!(url.contains("/Videos/mov-matrix/stream?static=true&MediaSourceId=ms-matrix-4k"), "{url}");
                assert!(!url.contains("api_key=") && !url.contains("tok-from-signin"), "stream URL must not carry api_key: {url}");
            }
            other => panic!("expected Url stream, got {other:?}"),
        }
        assert_eq!(s.headers.len(), 1);
        assert_eq!(s.headers[0].name, "Authorization");
        assert!(s.headers[0].value.contains("Token=\"tok-from-signin\"") && s.headers[0].value.contains(&format!("DeviceId=\"{dev_id}\"")));

        let desc = s.description.as_deref().unwrap();
        assert!(desc.contains("MKV") && desc.contains("2160p") && desc.contains("HEVC") && desc.contains("DV") && desc.contains("HDR10"));
        assert!(desc.contains("TrueHD 7.1 Atmos"), "{desc}");
        assert_eq!(s.subtitles.len(), 4);
        // Same-origin subtitles carry auth in headers and never in URL query string.
        assert!(s.subtitles[0].url.ends_with("/Stream.srt") && !s.subtitles[0].url.contains("api_key="));
        assert_eq!(s.subtitles[0].headers.len(), 1);
        assert!(s.subtitles[0].headers[0].value.contains("Token=\"tok-from-signin\""));
        assert!(s.subtitles[1].url.ends_with("/Stream.ass") && !s.subtitles[1].url.contains("api_key="));
        assert_eq!(s.subtitles[1].headers.len(), 1);
        // Third-party absolute and protocol-relative subtitle URLs NEVER get api_key or auth headers.
        assert_eq!(s.subtitles[2].url, "https://thirdparty.example/subs/matrix.srt");
        assert!(s.subtitles[2].headers.is_empty(), "third-party subtitle must not receive Jellyfin auth headers");
        assert_eq!(s.subtitles[3].url, "http://evil.example/subs/matrix.srt");
        assert!(s.subtitles[3].headers.is_empty(), "protocol-relative third-party subtitle must not receive Jellyfin auth headers");

        // Series episode resolution from Stremio-style video_id
        let ep_streams = provider
            .get_streams(&PlayableRef {
                media_type: MediaType::Episode,
                id: MediaId::imdb("tt0903747").unwrap(),
                video_id: Some("tt0903747:1:2".into()),
            })
            .await
            .unwrap();
        assert_eq!(ep_streams.len(), 1);
        match &ep_streams[0].source {
            StreamSource::Url { url } => {
                assert!(url.contains("/Videos/ep-102/stream?static=true&MediaSourceId=ms-ep-102"));
                assert!(!url.contains("api_key="));
            }
            other => panic!("expected Url stream, got {other:?}"),
        }

        // Verify Authorization: MediaBrowser DeviceId=<uuid>, Token=... header was sent on authenticated calls.
        let seen = requests.lock().unwrap();
        assert!(seen.iter().any(|r| {
            let l = r.to_ascii_lowercase();
            l.contains("authorization: mediabrowser")
                && r.contains(&format!("DeviceId=\"{dev_id}\""))
                && r.contains("Token=\"tok-from-signin\"")
        }));
    }

    #[tokio::test]
    async fn catalog_and_details_requests_do_not_ask_for_media_sources() {
        let (base, requests) = spawn_mock_jellyfin().await;
        let client = client_for(&base);
        let auth = authenticate_with_api_key(&client, &base, "api-key-123", "install-uuid-3").await.unwrap();
        let provider = JellyfinProvider::connect(client, auth, "install-uuid-3").await.unwrap();
        requests.lock().unwrap().clear();

        let catalog = CatalogRequest { catalog_id: "lib-movies".into(), media_type: MediaType::Movie, search: None, genre: None, skip: 0 };
        assert_eq!(provider.get_catalog(&catalog).await.unwrap().items.len(), 1);
        let details = provider.get_metadata(MediaType::Series, &MediaId::imdb("tt0903747").unwrap()).await.unwrap().unwrap();
        assert_eq!(details.videos.len(), 1);

        let seen = requests.lock().unwrap();
        assert_eq!(seen.len(), 3, "catalog, series search, episode list");
        for request in seen.iter() {
            let line = request.lines().next().unwrap();
            assert!(line.contains("Fields=") && !line.contains("MediaSources"), "{line}");
        }
    }

    #[tokio::test]
    async fn episode_playback_fetches_files_for_the_one_episode_only() {
        let (base, requests) = spawn_mock_jellyfin().await;
        let client = client_for(&base);
        let auth = authenticate_with_api_key(&client, &base, "api-key-123", "install-uuid-4").await.unwrap();
        let provider = JellyfinProvider::connect(client, auth, "install-uuid-4").await.unwrap();
        requests.lock().unwrap().clear();

        let episode = |series: &str| PlayableRef {
            media_type: MediaType::Episode,
            id: MediaId::new("jellyfin", series).unwrap(),
            video_id: Some(format!("{series}:1:2")),
        };
        assert_eq!(provider.get_streams(&episode("ser-1")).await.unwrap().len(), 1);
        {
            let seen = requests.lock().unwrap();
            let lines: Vec<&str> = seen.iter().map(|r| r.lines().next().unwrap()).collect();
            assert_eq!(lines.len(), 2, "no series lookup: {lines:?}");
            assert!(lines[0].starts_with("GET /Shows/ser-1/Episodes") && !lines[0].contains("MediaSources"), "{lines:?}");
            assert!(lines[1].starts_with("GET /Users/u1/Items/ep-102"), "{lines:?}");
        }
        // A series the server no longer has means no sources, not an error.
        assert!(provider.get_streams(&episode("gone")).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn authenticates_with_api_key() {
        let (base, _) = spawn_mock_jellyfin().await;
        let client = client_for(&base);
        let auth = authenticate_with_api_key(&client, &base, "api-key-123", "install-uuid-2").await.unwrap();
        assert_eq!(auth.user_id, "u1");
        assert_eq!(auth.access_token, "api-key-123");
        assert_eq!(auth.server_id, "srv-42");
    }
}
