//! Talking to a Nimbus sync server and its identity provider.
//!
//! * [`SyncClient::discover`] reads the server's `/v1/client-config` and the
//!   identity provider's discovery document.
//! * Sign-in uses OAuth 2.0 for native apps: authorization code + PKCE with a
//!   one-shot loopback redirect ([`BrowserLogin`], RFC 8252) on desktop, and
//!   the device authorization grant ([`DeviceLogin`], RFC 8628) on TVs, where
//!   you approve on your phone. No client secret exists anywhere.
//! * The typed API calls carry the access token and this device's id.
//!
//! Tokens only travel over https, except to loopback or private-network
//! addresses (a sync server at home) where plain http is allowed.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::{DateTime, Utc};
use nimbus_security::{IpClass, classify_ip};
use nimbus_sync_protocol::{
    AccountInfo, ApiError, ChangesPage, ClientConfig, DEVICE_HEADER, DeviceInfo, ErrorCode, PROTOCOL, PresenceCommandRequest, PushRequest,
    PushResponse, RegisterDevice,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;
use uuid::Uuid;

/// The most any sync-server or identity-provider response may hold (the server's own request limit is 2 MiB).
const MAX_RESPONSE_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum SyncError {
    #[error("can't reach {0}")]
    Network(String),
    #[error("{0}")]
    Config(String),
    /// The access token was refused (expired or revoked): refresh or sign in again.
    #[error("not signed in")]
    Unauthorized,
    /// The refresh token no longer works.
    #[error("your sign-in expired; sign in again")]
    SignInExpired,
    #[error("this device was signed out of sync")]
    DeviceRevoked,
    /// This sign-in was ended from another device; signing in again needs the password, not just the browser's
    /// remembered session.
    #[error("this sign-in was ended from another device")]
    SessionRevoked,
    #[error("this device isn't registered with the sync server")]
    DeviceNotRegistered,
    #[error("sign-in was canceled or denied")]
    Denied,
    #[error("the sign-in code expired")]
    Expired,
    #[error("sync server error: {0}")]
    Server(String),
}

pub type Result<T> = std::result::Result<T, SyncError>;

// ───────────────────────────── URL rules ─────────────────────────────

/// https anywhere; plain http only to loopback or private addresses.
pub fn check_url(raw: &str) -> Result<Url> {
    let url = Url::parse(raw.trim()).map_err(|_| SyncError::Config(format!("{raw:?} is not a valid URL")))?;
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SyncError::Config("URLs with credentials aren't allowed".into()));
    }
    if url.host_str().is_none_or(str::is_empty) {
        return Err(SyncError::Config("the address must include a host".into()));
    }
    match url.scheme() {
        "https" => Ok(url),
        "http" => {
            let local_class = |class| matches!(class, IpClass::Loopback | IpClass::Private | IpClass::SharedAddressSpace);
            let local = match url.host() {
                Some(url::Host::Ipv4(ip)) => local_class(classify_ip(ip.into())),
                Some(url::Host::Ipv6(ip)) => local_class(classify_ip(ip.into())),
                Some(url::Host::Domain(d)) => {
                    // `localhost.` is the same name; `*.localhost` always resolves to the loopback address.
                    let host = d.trim_end_matches('.').to_ascii_lowercase();
                    host == "localhost" || host.ends_with(".localhost")
                }
                None => false,
            };
            if local {
                Ok(url)
            } else {
                Err(SyncError::Config("use https:// (plain http is only allowed for addresses on your own network)".into()))
            }
        }
        _ => Err(SyncError::Config("the address must start with https://".into())),
    }
}

fn join(base: &Url, path: &str) -> String {
    format!("{}{}", base.as_str().trim_end_matches('/'), path)
}

/// The difference between the server's clock and this device's, from the `Date` of an answer to a request made at `sent`
/// that came back at `received`. `Date` has whole seconds and the answer took a while, so a difference those could
/// explain counts as none.
fn clock_offset(date: &str, sent: DateTime<Utc>, received: DateTime<Utc>) -> Option<chrono::Duration> {
    let server = DateTime::parse_from_rfc2822(date).ok()?.to_utc() + chrono::Duration::milliseconds(500);
    let half = (received - sent).max(chrono::Duration::zero()) / 2;
    let offset = server - (sent + half);
    Some(if offset.abs() <= half + chrono::Duration::milliseconds(1500) { chrono::Duration::zero() } else { offset })
}

/// Why a response body couldn't be read.
enum BodyError {
    TooLarge,
    Net(reqwest::Error),
}

/// Read a response body, giving up once it passes `max_bytes` (counted after decompression), so a hostile or broken
/// server can't make the app buffer without limit.
async fn read_body_limited(mut res: reqwest::Response, max_bytes: usize) -> std::result::Result<Vec<u8>, BodyError> {
    if res.content_length().is_some_and(|n| n > max_bytes as u64) {
        return Err(BodyError::TooLarge);
    }
    let mut out = Vec::new();
    while let Some(chunk) = res.chunk().await.map_err(BodyError::Net)? {
        if chunk.len() > max_bytes.saturating_sub(out.len()) {
            return Err(BodyError::TooLarge);
        }
        out.extend_from_slice(&chunk);
    }
    Ok(out)
}

/// A device sign-in page must live where the identity provider does (same host, and https when the provider uses it),
/// so a response can't send the user, or the QR code, to some other site.
fn matches_idp_origin(candidate: &Url, idp_hosts: &[&Url]) -> bool {
    let host = |u: &Url| u.host_str().map(|h| h.trim_end_matches('.').to_ascii_lowercase());
    let Some(h) = host(candidate) else { return false };
    idp_hosts.iter().any(|idp| {
        let Some(ih) = host(idp) else { return false };
        (idp.scheme() != "https" || candidate.scheme() == "https") && (ih == h || same_parent_domain(&ih, &h))
    })
}

/// `auth.example.com` and `login.example.com` share a parent. There's no public-suffix list here, so this only
/// applies to names with at least three labels and a parent of at least two (`example.com`, never just `com`), and
/// never to IP addresses. A `co.uk`-style suffix can slip through, which is acceptable for a sign-in page link.
fn same_parent_domain(a: &str, b: &str) -> bool {
    let parent =
        |h: &str| h.split_once('.').map(|(_, p)| p.to_owned()).filter(|p| p.contains('.') && h.parse::<std::net::IpAddr>().is_err());
    matches!((parent(a), parent(b)), (Some(x), Some(y)) if x == y)
}

// ───────────────────────────── tokens ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_at: DateTime<Utc>,
    /// The OpenID ID token, if the provider sent one (the sync server may ask for it when registering a device).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id_token: Option<String>,
}

impl TokenSet {
    /// Due for a refresh: expired or within a minute of it.
    pub fn stale(&self) -> bool {
        self.expires_at <= Utc::now() + chrono::Duration::seconds(60)
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    id_token: Option<String>,
}

#[derive(Deserialize)]
struct OAuthError {
    error: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OidcEndpoints {
    pub issuer: String,
    pub authorization_endpoint: Option<String>,
    pub token_endpoint: String,
    #[serde(default)]
    pub device_authorization_endpoint: Option<String>,
    /// Where to hand back a refresh token (RFC 7009). Not every provider has it.
    #[serde(default)]
    pub revocation_endpoint: Option<String>,
}

/// A sync server and how to sign in to it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub base: String,
    pub config: ClientConfig,
    pub endpoints: OidcEndpoints,
}

impl ServerInfo {
    pub fn supports_browser(&self) -> bool {
        self.endpoints.authorization_endpoint.is_some()
    }
    pub fn supports_device(&self) -> bool {
        self.endpoints.device_authorization_endpoint.is_some()
    }
}

// ───────────────────────────── client ─────────────────────────────

#[derive(Clone)]
pub struct SyncClient {
    http: reqwest::Client,
    /// For the presence stream, which stays open for as long as the app does, so without a limit on the whole request.
    stream_http: reqwest::Client,
    /// See [`SyncClient::clock_offset`]; shared by clones.
    clock_offset_ms: Arc<AtomicI64>,
}

impl Default for SyncClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncClient {
    pub fn new() -> Self {
        let builder = || {
            reqwest::Client::builder()
                .connect_timeout(Duration::from_secs(10))
                // A redirect could carry the bearer token somewhere else.
                .redirect(reqwest::redirect::Policy::none())
                .user_agent(concat!("Nimbus/", env!("CARGO_PKG_VERSION")))
        };
        let http = builder().timeout(Duration::from_secs(30)).build().expect("http client");
        // No connection is kept for later: the stream is opened again when the last one broke, and trying a connection
        // that died with the network would wait on it forever.
        let stream_http = builder().pool_max_idle_per_host(0).build().expect("http client");
        Self { http, stream_http, clock_offset_ms: Arc::default() }
    }

    /// What to add to this device's clock to get the sync server's, as of its latest answer. Zero if they agree.
    pub fn clock_offset(&self) -> chrono::Duration {
        chrono::Duration::milliseconds(self.clock_offset_ms.load(Ordering::Relaxed))
    }

    fn net(e: reqwest::Error) -> SyncError {
        SyncError::Network(e.url().map(host_port).unwrap_or_else(|| "the server".into()))
    }

    async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let res = self.http.get(url).send().await.map_err(Self::net)?;
        if !res.status().is_success() {
            return Err(SyncError::Server(format!("{} answered {}", nimbus_security::redact_url(url), res.status())));
        }
        let bytes = read_body_limited(res, MAX_RESPONSE_BYTES).await.map_err(Self::body_err)?;
        serde_json::from_slice(&bytes).map_err(|e| SyncError::Server(format!("unexpected response: {e}")))
    }

    fn body_err(e: BodyError) -> SyncError {
        match e {
            BodyError::TooLarge => SyncError::Server("the response was too large".into()),
            BodyError::Net(e) => Self::net(e),
        }
    }

    /// Look up a sync server and its identity provider.
    pub async fn discover(&self, server_url: &str) -> Result<ServerInfo> {
        let mut base = check_url(server_url)?;
        // Paths are appended below, so a pasted `?x=1` or `#top` would otherwise end up in the middle of them.
        base.set_query(None);
        base.set_fragment(None);
        let config: ClientConfig = self.get_json(&join(&base, "/v1/client-config")).await.map_err(|e| match e {
            SyncError::Server(_) => SyncError::Config("that address doesn't look like a Nimbus sync server".into()),
            other => other,
        })?;
        if config.protocol != PROTOCOL {
            return Err(SyncError::Config(format!("the server speaks {}, this app speaks {PROTOCOL}", config.protocol)));
        }
        if config.client_id.trim().is_empty() {
            return Err(SyncError::Config("the sync server did not advertise a client_id".into()));
        }
        let mut issuer = check_url(&config.issuer)?;
        issuer.set_query(None);
        issuer.set_fragment(None);
        let endpoints: OidcEndpoints = self.get_json(&join(&issuer, "/.well-known/openid-configuration")).await?;
        if endpoints.issuer.trim_end_matches('/') != config.issuer.trim_end_matches('/') {
            return Err(SyncError::Config("the identity provider's discovery document names a different issuer".into()));
        }
        if endpoints.authorization_endpoint.is_none() && endpoints.device_authorization_endpoint.is_none() {
            return Err(SyncError::Config("the identity provider supports neither browser nor device sign-in".into()));
        }
        for u in [
            Some(&endpoints.token_endpoint),
            endpoints.authorization_endpoint.as_ref(),
            endpoints.device_authorization_endpoint.as_ref(),
            endpoints.revocation_endpoint.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            let parsed = check_url(u)?;
            if !matches_idp_origin(&parsed, &[&issuer]) {
                return Err(SyncError::Config(
                    "an identity provider endpoint does not match the issuer's origin or downgrades HTTPS".into(),
                ));
            }
        }
        Ok(ServerInfo { base: base.as_str().trim_end_matches('/').to_owned(), config, endpoints })
    }

    async fn token_request(&self, info: &ServerInfo, form: &[(&str, &str)]) -> std::result::Result<TokenSet, String> {
        let mut form: Vec<(&str, &str)> = form.to_vec();
        form.push(("client_id", &info.config.client_id));
        let res =
            self.http.post(&info.endpoints.token_endpoint).form(&form).send().await.map_err(|e| format!("network: {}", e.without_url()))?;
        let status = res.status();
        let bytes = read_body_limited(res, MAX_RESPONSE_BYTES).await.map_err(|e| match e {
            BodyError::TooLarge => "the response was too large".to_string(),
            BodyError::Net(e) => format!("network: {}", e.without_url()),
        })?;
        let body = String::from_utf8_lossy(&bytes);
        if !status.is_success() {
            let code = serde_json::from_str::<OAuthError>(&body).map(|e| e.error).unwrap_or_else(|_| format!("http {status}"));
            return Err(code);
        }
        let t: TokenResponse = serde_json::from_str(&body).map_err(|_| "bad token response".to_string())?;
        if t.access_token.trim().is_empty() {
            return Err("bad token response".to_string());
        }
        Ok(TokenSet {
            access_token: t.access_token,
            refresh_token: t.refresh_token,
            expires_at: Utc::now() + chrono::Duration::seconds(t.expires_in.unwrap_or(300).clamp(30, 86_400)),
            id_token: t.id_token,
        })
    }

    /// Exchange a refresh token. Keeps the old refresh token if the provider
    /// doesn't rotate it.
    pub async fn refresh(&self, info: &ServerInfo, refresh_token: &str) -> Result<TokenSet> {
        match self.token_request(info, &[("grant_type", "refresh_token"), ("refresh_token", refresh_token)]).await {
            Ok(mut t) => {
                t.refresh_token = t.refresh_token.or_else(|| Some(refresh_token.to_owned()));
                Ok(t)
            }
            Err(e) if e == "invalid_grant" || e == "invalid_client" || e == "unauthorized_client" => Err(SyncError::SignInExpired),
            Err(e) if e.starts_with("network") => Err(SyncError::Network(host_of(&info.endpoints.token_endpoint))),
            Err(e) => Err(SyncError::Server(format!("token refresh failed: {e}"))),
        }
    }

    /// Tell the provider that a refresh token is done with, so a copy of it is worthless. Does nothing if the provider
    /// has no way to say so.
    pub async fn revoke_refresh_token(&self, info: &ServerInfo, refresh_token: &str) -> Result<()> {
        let Some(endpoint) = &info.endpoints.revocation_endpoint else { return Ok(()) };
        let form = [("token", refresh_token), ("token_type_hint", "refresh_token"), ("client_id", &info.config.client_id)];
        let res = self.http.post(check_url(endpoint)?).form(&form).send().await.map_err(Self::net)?;
        if !res.status().is_success() {
            return Err(SyncError::Server(format!("the identity provider answered {}", res.status())));
        }
        Ok(())
    }

    // ── browser sign-in (authorization code + PKCE, loopback redirect) ──

    /// `ask_password`: have the provider ask for the password even if the browser is still signed in
    /// (`prompt=login`), as the sync server requires after this sign-in was ended from another device.
    pub async fn start_browser_login(&self, info: &ServerInfo, ask_password: bool) -> Result<BrowserLogin> {
        let auth = info
            .endpoints
            .authorization_endpoint
            .as_ref()
            .ok_or_else(|| SyncError::Config("the identity provider has no browser sign-in".into()))?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .map_err(|e| SyncError::Config(format!("can't listen for the sign-in redirect: {e}")))?;
        let port = listener.local_addr().map_err(|e| SyncError::Config(e.to_string()))?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let verifier = random_token(48);
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
        let state = random_token(24);
        let mut url = Url::parse(auth).map_err(|e| SyncError::Config(e.to_string()))?;
        {
            let mut q = url.query_pairs_mut();
            q.append_pair("response_type", "code")
                .append_pair("client_id", &info.config.client_id)
                .append_pair("redirect_uri", &redirect_uri)
                .append_pair("scope", &info.config.scopes.join(" "))
                .append_pair("state", &state)
                .append_pair("code_challenge", &challenge)
                .append_pair("code_challenge_method", "S256");
            if let Some(a) = &info.config.audience {
                q.append_pair("audience", a);
            }
            if ask_password {
                q.append_pair("prompt", "login");
            }
        }
        Ok(BrowserLogin { authorize_url: url.to_string(), listener, redirect_uri, verifier, state })
    }

    /// Wait for the browser to come back to the loopback address, then
    /// exchange the code.
    pub async fn finish_browser_login(&self, info: &ServerInfo, login: BrowserLogin, timeout: Duration) -> Result<TokenSet> {
        let code = tokio::time::timeout(timeout, login.wait_for_code()).await.map_err(|_| SyncError::Expired)??;
        self.token_request(
            info,
            &[
                ("grant_type", "authorization_code"),
                ("code", &code),
                ("redirect_uri", &login.redirect_uri),
                ("code_verifier", &login.verifier),
            ],
        )
        .await
        .map_err(|e| if e.starts_with("network") { SyncError::Network(host_of(&info.endpoints.token_endpoint)) } else { SyncError::Denied })
    }

    // ── device sign-in (RFC 8628) ──

    pub async fn start_device_login(&self, info: &ServerInfo) -> Result<DeviceLogin> {
        let endpoint = info
            .endpoints
            .device_authorization_endpoint
            .as_ref()
            .ok_or_else(|| SyncError::Config("the identity provider doesn't support TV sign-in (device codes)".into()))?;
        let idp_url = Url::parse(endpoint).map_err(|e| SyncError::Config(e.to_string()))?;
        let scope = info.config.scopes.join(" ");
        let mut form = vec![("client_id", info.config.client_id.as_str()), ("scope", scope.as_str())];
        if let Some(a) = &info.config.audience {
            form.push(("audience", a.as_str()));
        }
        let res = self.http.post(endpoint).form(&form).send().await.map_err(Self::net)?;
        if !res.status().is_success() {
            return Err(SyncError::Server(format!("device sign-in refused ({})", res.status())));
        }
        #[derive(Deserialize)]
        struct R {
            device_code: String,
            user_code: String,
            verification_uri: String,
            #[serde(default)]
            verification_uri_complete: Option<String>,
            expires_in: i64,
            #[serde(default)]
            interval: Option<u64>,
        }
        let bytes = read_body_limited(res, MAX_RESPONSE_BYTES).await.map_err(Self::body_err)?;
        let r: R = serde_json::from_slice(&bytes).map_err(|_| SyncError::Server("bad device sign-in response".into()))?;
        // The user is told to open this page (or scans its QR code) and type their credentials there, so it must be
        // the identity provider's own: same host as the provider's endpoints, and https wherever they use it.
        let mut idp_urls: Vec<Url> = vec![idp_url];
        idp_urls.extend([&info.config.issuer, &info.endpoints.token_endpoint].into_iter().filter_map(|u| Url::parse(u).ok()));
        let idp_refs: Vec<&Url> = idp_urls.iter().collect();
        let verify_url = check_url(&r.verification_uri)?;
        if !matches_idp_origin(&verify_url, &idp_refs) {
            return Err(SyncError::Config("the sign-in page isn't on the identity provider's own address".into()));
        }
        // Only show the user links that go where they should.
        let verification_uri_complete =
            r.verification_uri_complete.filter(|u| check_url(u).is_ok_and(|p| matches_idp_origin(&p, &idp_refs)));
        Ok(DeviceLogin {
            device_code: r.device_code,
            user_code: r.user_code,
            verification_uri: r.verification_uri,
            verification_uri_complete,
            expires_at: Utc::now() + chrono::Duration::seconds(r.expires_in.clamp(30, 3600)),
            interval: Duration::from_secs(r.interval.unwrap_or(5).clamp(1, 60)),
        })
    }

    /// Poll until the user approves (or denies, or the code expires).
    pub async fn finish_device_login(&self, info: &ServerInfo, login: &DeviceLogin) -> Result<TokenSet> {
        // `interval` isn't serialized, so a `DeviceLogin` that went through serde has none: never poll faster than once
        // a second, nor wait past the code's lifetime.
        let mut interval = login.interval.clamp(Duration::from_secs(1), Duration::from_secs(60));
        loop {
            let Ok(remaining) = (login.expires_at - Utc::now()).to_std() else {
                return Err(SyncError::Expired);
            };
            if remaining.is_zero() {
                return Err(SyncError::Expired);
            }
            tokio::time::sleep(interval.min(remaining)).await;
            if Utc::now() >= login.expires_at {
                return Err(SyncError::Expired);
            }
            match self
                .token_request(info, &[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("device_code", &login.device_code)])
                .await
            {
                Ok(t) => return Ok(t),
                Err(e) if e == "authorization_pending" => {}
                Err(e) if e == "slow_down" => interval = (interval + Duration::from_secs(5)).min(Duration::from_secs(60)),
                Err(e) if e == "access_denied" => return Err(SyncError::Denied),
                Err(e) if e == "expired_token" => return Err(SyncError::Expired),
                Err(e) if e.starts_with("network") => {} // keep trying until the code expires
                Err(e) => return Err(SyncError::Server(format!("sign-in failed: {e}"))),
            }
        }
    }

    // ── sync API ──

    fn api(&self, method: reqwest::Method, info: &ServerInfo, path: &str, token: &str, device: Uuid) -> reqwest::RequestBuilder {
        self.http.request(method, format!("{}{path}", info.base)).bearer_auth(token).header(DEVICE_HEADER, device.to_string())
    }

    async fn send<T: DeserializeOwned>(&self, rb: reqwest::RequestBuilder) -> Result<T> {
        let sent = Utc::now();
        let res = rb.send().await.map_err(Self::net)?;
        let date = res.headers().get(reqwest::header::DATE).and_then(|d| d.to_str().ok());
        if let Some(offset) = date.and_then(|d| clock_offset(d, sent, Utc::now())) {
            self.clock_offset_ms.store(offset.num_milliseconds(), Ordering::Relaxed);
        }
        let status = res.status();
        let bytes = read_body_limited(res, MAX_RESPONSE_BYTES).await.map_err(Self::body_err)?;
        if status.is_success() {
            let text = String::from_utf8_lossy(&bytes);
            // An empty (or blank) body is how the server answers calls that return nothing.
            let payload = if text.trim().is_empty() { "null" } else { text.as_ref() };
            return serde_json::from_str(payload).map_err(|e| SyncError::Server(format!("unexpected response: {e}")));
        }
        let err: Option<ApiError> = serde_json::from_slice(&bytes).ok();
        Err(match err.map(|e| (e.error, e.message)) {
            Some((ErrorCode::Unauthorized, _)) => SyncError::Unauthorized,
            Some((ErrorCode::DeviceRevoked, _)) => SyncError::DeviceRevoked,
            Some((ErrorCode::SessionRevoked, _)) => SyncError::SessionRevoked,
            Some((ErrorCode::DeviceNotRegistered, _)) => SyncError::DeviceNotRegistered,
            Some((_, m)) => SyncError::Server(m),
            None if status == reqwest::StatusCode::UNAUTHORIZED => SyncError::Unauthorized,
            None => SyncError::Server(format!("http {status}")),
        })
    }

    pub async fn register(&self, info: &ServerInfo, token: &str, req: &RegisterDevice) -> Result<DeviceInfo> {
        self.send(self.api(reqwest::Method::POST, info, "/v1/devices/register", token, req.device_id).json(req)).await
    }

    pub async fn push(&self, info: &ServerInfo, token: &str, device: Uuid, req: &PushRequest) -> Result<PushResponse> {
        self.send(self.api(reqwest::Method::POST, info, "/v1/sync/changes", token, device).json(req)).await
    }

    /// Changes after `cursor`. With `profiles`, every profile's records and the profile list (only ask a server that
    /// lists `FEATURE_PROFILES`); without, the main profile's records only.
    pub async fn changes(&self, info: &ServerInfo, token: &str, device: Uuid, cursor: &str, profiles: bool) -> Result<ChangesPage> {
        self.changes_with_features(info, token, device, cursor, profiles, false, false).await
    }

    /// Changes after `cursor`, opting into optional record kinds the server advertised in `ClientConfig.features`.
    #[allow(clippy::too_many_arguments)]
    pub async fn changes_with_features(
        &self,
        info: &ServerInfo,
        token: &str,
        device: Uuid,
        cursor: &str,
        profiles: bool,
        vault: bool,
        collections: bool,
    ) -> Result<ChangesPage> {
        let mut rb = self.api(reqwest::Method::GET, info, "/v1/sync/changes", token, device).query(&[("cursor", cursor)]);
        if profiles {
            rb = rb.query(&[("profiles", "1")]);
        }
        if vault {
            rb = rb.query(&[("vault", "1")]);
        }
        if collections {
            rb = rb.query(&[("collections", "1")]);
        }
        self.send(rb).await
    }

    pub async fn devices(&self, info: &ServerInfo, token: &str, device: Uuid) -> Result<Vec<DeviceInfo>> {
        self.send(self.api(reqwest::Method::GET, info, "/v1/devices", token, device)).await
    }

    pub async fn revoke(&self, info: &ServerInfo, token: &str, device: Uuid, target: Uuid) -> Result<()> {
        self.send::<serde_json::Value>(self.api(reqwest::Method::DELETE, info, &format!("/v1/devices/{target}"), token, device))
            .await
            .map(|_| ())
    }

    pub async fn account(&self, info: &ServerInfo, token: &str, device: Uuid) -> Result<AccountInfo> {
        self.send(self.api(reqwest::Method::GET, info, "/v1/account", token, device)).await
    }

    pub async fn delete_account_data(&self, info: &ServerInfo, token: &str, device: Uuid) -> Result<()> {
        self.send::<serde_json::Value>(self.api(reqwest::Method::DELETE, info, "/v1/account/data", token, device)).await.map(|_| ())
    }

    /// Deliver an ephemeral Nimbus Connect command via the sync server's in-memory presence hub.
    pub async fn send_presence_command(&self, info: &ServerInfo, token: &str, device: Uuid, req: &PresenceCommandRequest) -> Result<()> {
        self.send::<serde_json::Value>(self.api(reqwest::Method::POST, info, "/v1/presence/command", token, device).json(req))
            .await
            .map(|_| ())
    }

    /// Open the long-lived SSE presence stream (`GET /v1/presence/stream`). Uses the client without a time limit.
    pub async fn open_presence_stream(&self, info: &ServerInfo, token: &str, device: Uuid) -> Result<reqwest::Response> {
        let res = self
            .stream_http
            .get(format!("{}/v1/presence/stream", info.base))
            .bearer_auth(token)
            .header(DEVICE_HEADER, device.to_string())
            .header(reqwest::header::ACCEPT, "text/event-stream")
            .send()
            .await
            .map_err(Self::net)?;
        let status = res.status();
        if status.is_success() {
            return Ok(res);
        }
        let bytes = read_body_limited(res, MAX_RESPONSE_BYTES).await.map_err(Self::body_err)?;
        let err: Option<ApiError> = serde_json::from_slice(&bytes).ok();
        Err(match err.map(|e| (e.error, e.message)) {
            Some((ErrorCode::Unauthorized, _)) => SyncError::Unauthorized,
            Some((ErrorCode::DeviceRevoked, _)) => SyncError::DeviceRevoked,
            Some((ErrorCode::SessionRevoked, _)) => SyncError::SessionRevoked,
            Some((ErrorCode::DeviceNotRegistered, _)) => SyncError::DeviceNotRegistered,
            Some((_, m)) => SyncError::Server(m),
            None if status == reqwest::StatusCode::UNAUTHORIZED => SyncError::Unauthorized,
            None => SyncError::Server(format!("http {status}")),
        })
    }
}

/// Extract a JSON payload from an SSE `data:` line (returns `None` for comments/empty/other lines).
pub fn parse_sse_data(line: &str) -> Option<&str> {
    let line = line.trim_end_matches('\r');
    let rest = line.strip_prefix("data:")?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}

fn host_of(u: &str) -> String {
    Url::parse(u).ok().as_ref().map(host_port).unwrap_or_else(|| "the server".into())
}

/// `host`, or `host:port` when the URL names a port: the sync server and the identity provider are often
/// both on one machine (`localhost`), and an error has to say which of them didn't answer.
fn host_port(u: &Url) -> String {
    match (u.host_str(), u.port()) {
        (Some(h), Some(p)) => format!("{h}:{p}"),
        (Some(h), None) => h.to_owned(),
        _ => "the server".into(),
    }
}

fn random_token(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    getrandom::getrandom(&mut b).expect("OS randomness");
    URL_SAFE_NO_PAD.encode(b)
}

// ───────────────────────────── browser login ─────────────────────────────

pub struct BrowserLogin {
    /// Open this in the system browser.
    pub authorize_url: String,
    listener: tokio::net::TcpListener,
    redirect_uri: String,
    verifier: String,
    state: String,
}

const DONE_PAGE: &str = "<!doctype html><meta charset=utf-8><title>Nimbus</title>\
<body style=\"font:16px system-ui;background:#090B10;color:#F8FAFC;display:grid;place-items:center;height:90vh\">\
<div><h2 style=\"color:#F59E0B\">Signed in</h2><p>You can close this tab and go back to Nimbus.</p></div>";

impl BrowserLogin {
    /// Serve the loopback redirect until the authorization response arrives.
    /// Other requests (favicon probes) get a 404.
    async fn wait_for_code(&self) -> Result<String> {
        // Each connection is read in its own task, so a browser's speculative or stalled connection can't hold up the
        // real redirect behind it. The first one to deliver a verdict (a code, or a denial) ends the wait.
        let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<String>>(1);
        loop {
            tokio::select! {
                accepted = self.listener.accept() => {
                    let (sock, _) = accepted.map_err(|e| SyncError::Config(e.to_string()))?;
                    let (tx, state) = (tx.clone(), self.state.clone());
                    tokio::spawn(async move {
                        let handled = tokio::time::timeout(Duration::from_secs(20), serve_callback(sock, &state)).await;
                        if let Ok(Some(verdict)) = handled {
                            let _ = tx.send(verdict).await;
                        }
                    });
                }
                Some(verdict) = rx.recv() => return verdict,
            }
        }
    }
}

/// Compare two secrets without stopping at the first differing byte.
fn ct_eq(a: &str, b: &str) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.bytes().zip(b.bytes()).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// Send `bytes`, then close the connection cleanly so the browser gets the whole reply.
async fn write_and_close(sock: &mut tokio::net::TcpStream, bytes: &[u8]) {
    let _ = sock.write_all(bytes).await;
    let _ = sock.flush().await;
    let _ = sock.shutdown().await;
}

/// Answer one connection to the loopback redirect. `Some` when it carried the authorization response (the code, or
/// a denial); `None` for anything else (a favicon probe, a wrong `state`, a malformed request), each of which gets a
/// reply of its own.
async fn serve_callback(mut sock: tokio::net::TcpStream, expected_state: &str) -> Option<Result<String>> {
    let mut buf = vec![0u8; 16 * 1024];
    let mut n = 0;
    while n < buf.len() {
        match tokio::time::timeout(Duration::from_secs(5), sock.read(&mut buf[n..])).await {
            Ok(Ok(0)) | Err(_) | Ok(Err(_)) => break,
            Ok(Ok(k)) => {
                n += k;
                if buf[..n].windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
        }
    }
    let head = String::from_utf8_lossy(&buf[..n]);
    let target = head.lines().next().and_then(|l| l.split_whitespace().nth(1)).unwrap_or("");
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        write_and_close(&mut sock, b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        return None;
    };
    if url.path() != "/callback" {
        write_and_close(&mut sock, b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        return None;
    }
    let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    let reply = |ok: bool| {
        let body =
            if ok { DONE_PAGE.to_owned() } else { DONE_PAGE.replace("Signed in", "Sign-in failed").replace("You can close", "Close") };
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    // The state must match, or this isn't the response to our request.
    if !get("state").as_deref().is_some_and(|s| ct_eq(s, expected_state)) {
        write_and_close(&mut sock, reply(false).as_bytes()).await;
        return None;
    }
    if get("error").is_some() {
        write_and_close(&mut sock, reply(false).as_bytes()).await;
        return Some(Err(SyncError::Denied));
    }
    // `?code=` with nothing in it isn't an authorization response.
    let Some(code) = get("code").filter(|c| !c.trim().is_empty()) else {
        write_and_close(&mut sock, b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        return None;
    };
    write_and_close(&mut sock, reply(true).as_bytes()).await;
    Some(Ok(code))
}

// ───────────────────────────── device login ─────────────────────────────

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceLogin {
    #[serde(skip_serializing)]
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: Option<String>,
    pub expires_at: DateTime<Utc>,
    #[serde(skip)]
    pub interval: Duration,
}

/// A QR code for `text` as rows of `'1'` (dark) and `'0'` (light), with no
/// quiet zone (the UI adds the margin).
pub fn qr_rows(text: &str) -> Vec<String> {
    match qrcode::QrCode::with_error_correction_level(text.as_bytes(), qrcode::EcLevel::M) {
        Ok(code) => {
            let w = code.width();
            let colors = code.to_colors();
            colors.chunks(w).map(|row| row.iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect()).collect()
        }
        Err(_) => vec![],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_clock_is_noticed_but_not_a_slow_answer() {
        let at = |t: &str| DateTime::parse_from_rfc3339(t).unwrap().to_utc();
        let offset = |date, sent, received| clock_offset(date, at(sent), at(received)).map(|d| d.num_seconds());
        let date = "Tue, 22 Dec 2026 10:00:00 GMT";
        assert_eq!(offset(date, "2026-12-22T10:00:00.9Z", "2026-12-22T10:00:01.1Z"), Some(0));
        assert_eq!(offset(date, "2026-12-22T09:59:50Z", "2026-12-22T10:00:10Z"), Some(0));
        assert_eq!(offset(date, "2026-12-22T09:00:00Z", "2026-12-22T09:00:01Z"), Some(3600), "an hour slow");
        assert_eq!(offset(date, "2026-12-22T11:00:00Z", "2026-12-22T11:00:01Z"), Some(-3600), "an hour fast");
        assert_eq!(offset("soon", "2026-12-22T11:00:00Z", "2026-12-22T11:00:01Z"), None);
    }

    #[test]
    fn network_errors_name_the_port() {
        assert_eq!(host_of("http://localhost:8081/realms/nimbus/protocol/openid-connect/token"), "localhost:8081");
        assert_eq!(host_of("https://auth.example.com/token"), "auth.example.com");
        assert_eq!(host_of("not a url"), "the server");
    }

    #[test]
    fn plain_http_only_on_your_own_network() {
        assert!(check_url("https://sync.example.com").is_ok());
        assert!(check_url("http://127.0.0.1:8080").is_ok());
        assert!(check_url("http://192.168.1.20:8080").is_ok());
        assert!(check_url("http://localhost:8080").is_ok());
        assert!(check_url("http://sync.example.com").is_err());
        assert!(check_url("http://8.8.8.8").is_err());
        assert!(check_url("https://user:pw@sync.example.com").is_err());
        assert!(check_url("ftp://x").is_err());
    }

    #[test]
    fn qr_codes_are_square() {
        let rows = qr_rows("https://id.example.com/device?user_code=ABCD-EFGH");
        assert!(rows.len() >= 21);
        assert!(rows.iter().all(|r| r.len() == rows.len()));
        assert!(rows[0].starts_with("1111111"), "finder pattern in the corner");
    }

    #[tokio::test]
    async fn browser_and_device_sign_in_against_the_test_provider() {
        use nimbus_test_fixtures::oidc::{TEST_AUDIENCE, TEST_CLIENT_ID, spawn_oidc};
        let idp = spawn_oidc("127.0.0.1:0".parse().unwrap()).await.unwrap();
        // A stand-in server that only serves client-config.
        let cfg = ClientConfig {
            protocol: PROTOCOL.into(),
            issuer: idp.issuer.clone(),
            client_id: TEST_CLIENT_ID.into(),
            scopes: vec!["openid".into(), "offline_access".into()],
            audience: Some(TEST_AUDIENCE.into()),
            features: vec![], // a server from before profiles
        };
        let app = axum_like_server(cfg).await;
        let client = SyncClient::new();
        let info = client.discover(&app).await.unwrap();
        assert!(info.supports_browser() && info.supports_device());

        // Browser: follow the authorize URL like a browser would.
        let login = client.start_browser_login(&info, false).await.unwrap();
        assert!(login.authorize_url.contains("code_challenge_method=S256"));
        let url = login.authorize_url.clone();
        let browser = tokio::spawn(async move { reqwest::get(url).await.unwrap().text().await.unwrap() });
        let tokens = client.finish_browser_login(&info, login, Duration::from_secs(10)).await.unwrap();
        assert!(browser.await.unwrap().contains("Signed in"));
        assert!(tokens.refresh_token.is_some());

        // Refresh rotates.
        let again = client.refresh(&info, tokens.refresh_token.as_deref().unwrap()).await.unwrap();
        assert_ne!(again.refresh_token, tokens.refresh_token);
        assert_eq!(client.refresh(&info, tokens.refresh_token.as_deref().unwrap()).await, Err(SyncError::SignInExpired));

        // Device flow: approve from "the phone" while the TV polls.
        let d = client.start_device_login(&info).await.unwrap();
        assert!(d.verification_uri_complete.as_deref().unwrap().contains(&d.user_code));
        let (idp2, code) = (idp.clone(), d.user_code.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            idp2.approve_device(&code, "tv-user");
        });
        let t = client.finish_device_login(&info, &d).await.unwrap();
        assert!(!t.access_token.is_empty());

        let d = client.start_device_login(&info).await.unwrap();
        idp.deny_device(&d.user_code);
        assert_eq!(client.finish_device_login(&info, &d).await, Err(SyncError::Denied));
    }

    /// Serves `/v1/client-config` on loopback.
    async fn axum_like_server(cfg: ClientConfig) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let body = serde_json::to_string(&cfg).unwrap();
        tokio::spawn(async move {
            loop {
                let (mut s, _) = l.accept().await.unwrap();
                let body = body.clone();
                tokio::spawn(async move {
                    let mut b = [0u8; 2048];
                    let _ = s.read(&mut b).await;
                    let r = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(r.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    /// Answers every connection with exactly `response`, then closes.
    async fn raw_server(response: Vec<u8>) -> String {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else { break };
                let r = response.clone();
                tokio::spawn(async move {
                    let mut b = [0u8; 2048];
                    let _ = s.read(&mut b).await;
                    let _ = s.write_all(&r).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[tokio::test]
    async fn the_presence_stream_reopens_on_a_new_connection() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let (heard_tx, mut heard) = tokio::sync::mpsc::unbounded_channel();
        tokio::spawn(async move {
            for connection in 0.. {
                let Ok((mut s, _)) = listener.accept().await else { break };
                let heard = heard_tx.clone();
                // Leaves the connection open, so a client that keeps connections could use it again.
                tokio::spawn(async move {
                    let mut b = [0u8; 2048];
                    while let Ok(n @ 1..) = s.read(&mut b).await {
                        let _ = heard.send((connection, String::from_utf8_lossy(&b[..n]).to_ascii_lowercase()));
                        let _ = s
                            .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: 10\r\n\r\ndata: {}\n\n")
                            .await;
                    }
                });
            }
        });
        let client = SyncClient::new();
        let info = ServerInfo { base, ..dummy_info() };
        for connection in 0..3 {
            let res = client.open_presence_stream(&info, "tok", Uuid::nil()).await.unwrap();
            assert_eq!(res.text().await.unwrap(), "data: {}\n\n");
            let (used, request) = heard.recv().await.unwrap();
            assert_eq!(used, connection, "an earlier connection was used again");
            assert!(request.starts_with("get /v1/presence/stream ") && request.contains("authorization: bearer tok"), "{request}");
            assert!(request.contains("accept: text/event-stream") && request.contains(DEVICE_HEADER), "{request}");
        }
    }

    #[test]
    fn url_rules_cover_local_names_and_hosts() {
        assert!(check_url("http://localhost.:8080").is_ok());
        assert!(check_url("http://sync.localhost:8080").is_ok());
        assert!(check_url("http://[::1]:8080").is_ok());
        assert!(check_url("http://100.64.0.1").is_ok());
        assert!(check_url("http://localhost.evil.example").is_err());
        assert!(check_url("http://notlocalhost").is_err());
        for bad in ["https://", "http://", "https://?q=1", "https:"] {
            assert!(check_url(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn secrets_compare_exactly() {
        assert!(ct_eq("abc", "abc"));
        assert!(!ct_eq("abc", "abd"));
        assert!(!ct_eq("abc", "abcd"));
        assert!(ct_eq("", ""));
    }

    #[test]
    fn sign_in_pages_must_be_on_the_identity_providers_host() {
        let idp = Url::parse("https://auth.example.com/oauth/device/code").unwrap();
        let other = Url::parse("https://login.example.com/token").unwrap();
        let ok = |u: &str| matches_idp_origin(&Url::parse(u).unwrap(), &[&idp, &other]);
        assert!(ok("https://auth.example.com/activate"));
        assert!(ok("https://AUTH.example.com./activate?user_code=X"));
        assert!(ok("https://login.example.com/device"));
        assert!(!ok("http://auth.example.com/activate"), "no downgrade from https");
        assert!(ok("https://accounts.example.com/activate"), "sibling under the same parent domain");
        assert!(!ok("https://evil.example/activate"));
        assert!(!ok("https://example.org/activate"));
        assert!(!ok("https://auth.example.com.evil.example/activate"));
        assert!(!ok("http://192.168.1.1/"));
        // A plain-http provider (a test setup on the LAN) can use http pages, but still only its own host.
        let lan = Url::parse("http://192.168.1.5:8080/device").unwrap();
        assert!(matches_idp_origin(&Url::parse("http://192.168.1.5:8080/activate").unwrap(), &[&lan]));
        assert!(!matches_idp_origin(&Url::parse("http://192.168.1.1/").unwrap(), &[&lan]));
    }

    fn dummy_info() -> ServerInfo {
        ServerInfo {
            base: "http://127.0.0.1:1".into(),
            config: ClientConfig {
                protocol: PROTOCOL.into(),
                issuer: "http://127.0.0.1:1".into(),
                client_id: "c".into(),
                scopes: vec![],
                audience: None,
                features: vec![],
            },
            endpoints: OidcEndpoints {
                issuer: "http://127.0.0.1:1".into(),
                authorization_endpoint: None,
                token_endpoint: "http://127.0.0.1:1/token".into(),
                device_authorization_endpoint: None,
                revocation_endpoint: None,
            },
        }
    }

    #[tokio::test]
    async fn device_polling_never_spins_or_outlives_the_code() {
        let client = SyncClient::new();
        let mk = |expires_in_ms: i64| DeviceLogin {
            device_code: "d".into(),
            user_code: "u".into(),
            verification_uri: "https://x".into(),
            verification_uri_complete: None,
            expires_at: Utc::now() + chrono::Duration::milliseconds(expires_in_ms),
            // What a `DeviceLogin` that went through serde looks like.
            interval: Duration::ZERO,
        };
        let began = std::time::Instant::now();
        assert_eq!(client.finish_device_login(&dummy_info(), &mk(-1000)).await, Err(SyncError::Expired));
        assert_eq!(client.finish_device_login(&dummy_info(), &mk(300)).await, Err(SyncError::Expired));
        assert!(began.elapsed() < Duration::from_millis(900), "the wait is cut to the code's lifetime: {:?}", began.elapsed());
    }

    #[tokio::test]
    async fn oversized_responses_are_refused() {
        let client = SyncClient::new();
        // Declared too large.
        let url = raw_server(
            b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 99999999\r\nconnection: close\r\n\r\n".to_vec(),
        )
        .await;
        let r: Result<serde_json::Value> = client.get_json(&url).await;
        assert!(matches!(r, Err(SyncError::Server(m)) if m.contains("too large")));
        // Chunked, so only counting the bytes as they arrive can catch it: 5 × 1 MiB.
        let mut body =
            b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n".to_vec();
        for _ in 0..5 {
            body.extend_from_slice(b"100000\r\n");
            body.extend(std::iter::repeat_n(b' ', 1 << 20));
            body.extend_from_slice(b"\r\n");
        }
        body.extend_from_slice(b"0\r\n\r\n");
        let url = raw_server(body).await;
        let r: Result<serde_json::Value> = client.get_json(&url).await;
        assert!(matches!(&r, Err(SyncError::Server(m)) if m.contains("too large")), "{r:?}");
    }

    #[tokio::test]
    async fn blank_success_bodies_mean_nothing_to_return() {
        let client = SyncClient::new();
        for body in ["", "  \n", ""] {
            let url =
                raw_server(format!("HTTP/1.1 200 OK\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len()).into_bytes())
                    .await;
            let r: Result<()> = client.send(client.http.get(&url)).await;
            assert_eq!(r, Ok(()), "{body:?}");
        }
        let url = raw_server(b"HTTP/1.1 204 No Content\r\nconnection: close\r\n\r\n".to_vec()).await;
        assert_eq!(client.send::<()>(client.http.get(&url)).await, Ok(()));
    }

    #[tokio::test]
    async fn the_redirect_listener_only_accepts_real_responses() {
        async fn hit(request: &str) -> (Option<Result<String>>, String) {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = l.local_addr().unwrap();
            let server = tokio::spawn(async move {
                let (sock, _) = l.accept().await.unwrap();
                serve_callback(sock, "st4te").await
            });
            let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
            c.write_all(request.as_bytes()).await.unwrap();
            let mut reply = String::new();
            c.read_to_string(&mut reply).await.unwrap();
            (server.await.unwrap(), reply)
        }
        let (v, reply) = hit("GET /callback?state=st4te&code=abc HTTP/1.1\r\n\r\n").await;
        assert_eq!(v, Some(Ok("abc".into())));
        assert!(reply.contains("Signed in"));
        let (v, reply) = hit("GET /callback?state=st4te&code= HTTP/1.1\r\n\r\n").await;
        assert_eq!(v, None, "an empty code is not an authorization response");
        assert!(reply.starts_with("HTTP/1.1 400"));
        let (v, _) = hit("GET /callback?state=wrong&code=abc HTTP/1.1\r\n\r\n").await;
        assert_eq!(v, None);
        let (v, _) = hit("GET /callback?state=st4te&error=access_denied HTTP/1.1\r\n\r\n").await;
        assert_eq!(v, Some(Err(SyncError::Denied)));
    }

    #[tokio::test]
    async fn discover_ignores_a_pasted_query_or_fragment() {
        use nimbus_test_fixtures::oidc::{TEST_CLIENT_ID, spawn_oidc};
        let idp = spawn_oidc("127.0.0.1:0".parse().unwrap()).await.unwrap();
        let cfg = ClientConfig {
            protocol: PROTOCOL.into(),
            issuer: idp.issuer.clone(),
            client_id: TEST_CLIENT_ID.into(),
            scopes: vec!["openid".into()],
            audience: None,
            features: vec![],
        };
        let app = axum_like_server(cfg).await;
        let info = SyncClient::new().discover(&format!("{app}/?ref=share#top")).await.unwrap();
        assert_eq!(info.base, app);
    }

    #[tokio::test]
    async fn discover_blocks_cross_origin_endpoints_and_https_downgrades() {
        async fn serve_oidc_doc(doc: serde_json::Value) -> String {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = l.local_addr().unwrap();
            let issuer = format!("http://{addr}");
            let mut doc = doc;
            if doc["issuer"].is_null() {
                doc["issuer"] = serde_json::Value::String(issuer.clone());
            }
            let body = doc.to_string();
            tokio::spawn(async move {
                loop {
                    let Ok((mut s, _)) = l.accept().await else { break };
                    let body = body.clone();
                    tokio::spawn(async move {
                        let mut b = [0u8; 2048];
                        let _ = s.read(&mut b).await;
                        let r = format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = s.write_all(r.as_bytes()).await;
                    });
                }
            });
            issuer
        }

        let cases = [
            // Cross-origin token_endpoint
            serde_json::json!({
                "token_endpoint": "https://attacker.example/oauth/token",
                "authorization_endpoint": "http://127.0.0.1:1/authorize"
            }),
            // Cross-origin authorization_endpoint
            serde_json::json!({
                "token_endpoint": "http://127.0.0.1:1/token",
                "authorization_endpoint": "https://attacker.example/oauth/authorize"
            }),
            // Cross-origin revocation_endpoint
            serde_json::json!({
                "token_endpoint": "http://127.0.0.1:1/token",
                "authorization_endpoint": "http://127.0.0.1:1/authorize",
                "revocation_endpoint": "https://attacker.example/oauth/revoke"
            }),
        ];

        let client = SyncClient::new();
        for doc in cases {
            let issuer = serve_oidc_doc(doc).await;
            let cfg = ClientConfig {
                protocol: PROTOCOL.into(),
                issuer,
                client_id: "test-client".into(),
                scopes: vec!["openid".into()],
                audience: None,
                features: vec![],
            };
            let app = axum_like_server(cfg).await;
            let err = client.discover(&app).await.unwrap_err();
            assert!(matches!(err, SyncError::Config(ref m) if m.contains("origin") || m.contains("HTTPS")), "unexpected error: {err:?}");
        }

        // Verify HTTPS -> HTTP downgrade is blocked by matches_idp_origin for discovery endpoints.
        let https_issuer = Url::parse("https://auth.example.com").unwrap();
        assert!(!matches_idp_origin(&Url::parse("http://auth.example.com/token").unwrap(), &[&https_issuer]));
        assert!(!matches_idp_origin(&Url::parse("http://127.0.0.1:8080/token").unwrap(), &[&https_issuer]));
        assert!(matches_idp_origin(&Url::parse("https://auth.example.com/token").unwrap(), &[&https_issuer]));
        assert!(matches_idp_origin(&Url::parse("https://login.example.com/revoke").unwrap(), &[&https_issuer]));
    }
}
