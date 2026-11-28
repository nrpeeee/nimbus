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
    AccountInfo, ApiError, ChangesPage, ClientConfig, DEVICE_HEADER, DeviceInfo, ErrorCode, PROTOCOL, PushRequest, PushResponse,
    RegisterDevice,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::Url;
use uuid::Uuid;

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
    match url.scheme() {
        "https" => Ok(url),
        "http" => {
            let local = match url.host() {
                Some(url::Host::Ipv4(ip)) => {
                    matches!(classify_ip(ip.into()), IpClass::Loopback | IpClass::Private | IpClass::SharedAddressSpace)
                }
                Some(url::Host::Ipv6(ip)) => matches!(classify_ip(ip.into()), IpClass::Loopback | IpClass::Private),
                Some(url::Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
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
}

impl Default for SyncClient {
    fn default() -> Self {
        Self::new()
    }
}

impl SyncClient {
    pub fn new() -> Self {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            // A redirect could carry the bearer token somewhere else.
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("Nimbus/", env!("CARGO_PKG_VERSION")))
            .build()
            .expect("http client");
        Self { http }
    }

    fn net(e: reqwest::Error) -> SyncError {
        SyncError::Network(e.url().map(host_port).unwrap_or_else(|| "the server".into()))
    }

    async fn get_json<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let res = self.http.get(url).send().await.map_err(Self::net)?;
        if !res.status().is_success() {
            return Err(SyncError::Server(format!("{} answered {}", nimbus_security::redact_url(url), res.status())));
        }
        res.json().await.map_err(|e| SyncError::Server(format!("unexpected response: {}", e.without_url())))
    }

    /// Look up a sync server and its identity provider.
    pub async fn discover(&self, server_url: &str) -> Result<ServerInfo> {
        let base = check_url(server_url)?;
        let config: ClientConfig = self.get_json(&join(&base, "/v1/client-config")).await.map_err(|e| match e {
            SyncError::Server(_) => SyncError::Config("that address doesn't look like a Nimbus sync server".into()),
            other => other,
        })?;
        if config.protocol != PROTOCOL {
            return Err(SyncError::Config(format!("the server speaks {}, this app speaks {PROTOCOL}", config.protocol)));
        }
        let issuer = check_url(&config.issuer)?;
        let endpoints: OidcEndpoints = self.get_json(&join(&issuer, "/.well-known/openid-configuration")).await?;
        if endpoints.issuer.trim_end_matches('/') != config.issuer.trim_end_matches('/') {
            return Err(SyncError::Config("the identity provider's discovery document names a different issuer".into()));
        }
        for u in
            [Some(&endpoints.token_endpoint), endpoints.authorization_endpoint.as_ref(), endpoints.device_authorization_endpoint.as_ref()]
                .into_iter()
                .flatten()
        {
            check_url(u)?;
        }
        Ok(ServerInfo { base: base.as_str().trim_end_matches('/').to_owned(), config, endpoints })
    }

    async fn token_request(&self, info: &ServerInfo, form: &[(&str, &str)]) -> std::result::Result<TokenSet, String> {
        let mut form: Vec<(&str, &str)> = form.to_vec();
        form.push(("client_id", &info.config.client_id));
        let res =
            self.http.post(&info.endpoints.token_endpoint).form(&form).send().await.map_err(|e| format!("network: {}", e.without_url()))?;
        let status = res.status();
        let body = res.text().await.map_err(|e| format!("network: {}", e.without_url()))?;
        if !status.is_success() {
            let code = serde_json::from_str::<OAuthError>(&body).map(|e| e.error).unwrap_or_else(|_| format!("http {status}"));
            return Err(code);
        }
        let t: TokenResponse = serde_json::from_str(&body).map_err(|_| "bad token response".to_string())?;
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
        let r: R = res.json().await.map_err(|_| SyncError::Server("bad device sign-in response".into()))?;
        // Only show the user links that go where they should.
        let verification_uri_complete = r.verification_uri_complete.filter(|u| check_url(u).is_ok());
        check_url(&r.verification_uri)?;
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
        let mut interval = login.interval;
        loop {
            tokio::time::sleep(interval).await;
            if Utc::now() > login.expires_at {
                return Err(SyncError::Expired);
            }
            match self
                .token_request(info, &[("grant_type", "urn:ietf:params:oauth:grant-type:device_code"), ("device_code", &login.device_code)])
                .await
            {
                Ok(t) => return Ok(t),
                Err(e) if e == "authorization_pending" => {}
                Err(e) if e == "slow_down" => interval += Duration::from_secs(5),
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

    async fn send<T: DeserializeOwned>(rb: reqwest::RequestBuilder) -> Result<T> {
        let res = rb.send().await.map_err(Self::net)?;
        let status = res.status();
        if status.is_success() {
            let text = res.text().await.map_err(Self::net)?;
            let text = if text.is_empty() { "null".to_owned() } else { text };
            return serde_json::from_str(&text).map_err(|e| SyncError::Server(format!("unexpected response: {e}")));
        }
        let err: Option<ApiError> = res.json().await.ok();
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
        Self::send(self.api(reqwest::Method::POST, info, "/v1/devices/register", token, req.device_id).json(req)).await
    }

    pub async fn push(&self, info: &ServerInfo, token: &str, device: Uuid, req: &PushRequest) -> Result<PushResponse> {
        Self::send(self.api(reqwest::Method::POST, info, "/v1/sync/changes", token, device).json(req)).await
    }

    /// Changes after `cursor`. With `profiles`, every profile's records and the profile list (only ask a server that
    /// lists `FEATURE_PROFILES`); without, the main profile's records only.
    pub async fn changes(&self, info: &ServerInfo, token: &str, device: Uuid, cursor: &str, profiles: bool) -> Result<ChangesPage> {
        let mut rb = self.api(reqwest::Method::GET, info, "/v1/sync/changes", token, device).query(&[("cursor", cursor)]);
        if profiles {
            rb = rb.query(&[("profiles", "1")]);
        }
        Self::send(rb).await
    }

    pub async fn devices(&self, info: &ServerInfo, token: &str, device: Uuid) -> Result<Vec<DeviceInfo>> {
        Self::send(self.api(reqwest::Method::GET, info, "/v1/devices", token, device)).await
    }

    pub async fn revoke(&self, info: &ServerInfo, token: &str, device: Uuid, target: Uuid) -> Result<()> {
        Self::send::<serde_json::Value>(self.api(reqwest::Method::DELETE, info, &format!("/v1/devices/{target}"), token, device))
            .await
            .map(|_| ())
    }

    pub async fn account(&self, info: &ServerInfo, token: &str, device: Uuid) -> Result<AccountInfo> {
        Self::send(self.api(reqwest::Method::GET, info, "/v1/account", token, device)).await
    }

    pub async fn delete_account_data(&self, info: &ServerInfo, token: &str, device: Uuid) -> Result<()> {
        Self::send::<serde_json::Value>(self.api(reqwest::Method::DELETE, info, "/v1/account/data", token, device)).await.map(|_| ())
    }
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

/// Answer one connection to the loopback redirect. `Some` when it carried the authorization response (the code, or
/// a denial); `None` for anything else (a favicon probe, a wrong `state`, a malformed request), each of which gets a
/// reply of its own.
async fn serve_callback(mut sock: tokio::net::TcpStream, expected_state: &str) -> Option<Result<String>> {
    let mut buf = vec![0u8; 8192];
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
    let target = head.lines().next().and_then(|l| l.split(' ').nth(1)).unwrap_or("");
    let Ok(url) = Url::parse(&format!("http://127.0.0.1{target}")) else {
        let _ = sock.write_all(b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        return None;
    };
    if url.path() != "/callback" {
        let _ = sock.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        return None;
    }
    let get = |k: &str| url.query_pairs().find(|(n, _)| n == k).map(|(_, v)| v.into_owned());
    let reply = |ok: bool| {
        let body = if ok {
            DONE_PAGE.to_owned()
        } else {
            DONE_PAGE.replace("Signed in", "Sign-in failed").replace("You can close", "Close")
        };
        format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        )
    };
    // The state must match, or this isn't the response to our request.
    if get("state").as_deref() != Some(expected_state) {
        let _ = sock.write_all(reply(false).as_bytes()).await;
        return None;
    }
    if get("error").is_some() {
        let _ = sock.write_all(reply(false).as_bytes()).await;
        return Some(Err(SyncError::Denied));
    }
    let Some(code) = get("code") else {
        let _ = sock.write_all(b"HTTP/1.1 400 Bad Request\r\ncontent-length: 0\r\nconnection: close\r\n\r\n").await;
        return None;
    };
    let _ = sock.write_all(reply(true).as_bytes()).await;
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
}
