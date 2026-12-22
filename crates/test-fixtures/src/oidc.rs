//! A minimal OpenID Connect provider for tests and local development.
//!
//! It speaks just enough of the real protocols for the sync client and server
//! to be tested end to end without an external identity provider:
//! discovery, JWKS, authorization code + PKCE (S256, loopback redirects),
//! the device authorization grant (RFC 8628) refresh-token rotation
//! and revocation (RFC 7009).
//! Tokens are RS256 JWTs signed with a key that is **for tests only** and
//! published in this repository.
//!
//! There's no login page: `/authorize` signs in as the `login_hint`
//! parameter (or the default subject), and device codes are approved with
//! [`MockOidc::approve_device`] or `GET /device?user_code=…&subject=…`.
//!
//! Sessions behave like Keycloak's: a browser sign-in reuses the subject's
//! existing session (same `sid`, and `auth_time` unchanged, as with a still
//! valid SSO cookie) unless `prompt=login` asks for the password again, which
//! moves `auth_time` on. Each device-code sign-in is a new session.

use axum::extract::{Form, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Test-only signing key. Never trust tokens signed by it.
const TEST_KEY_PEM: &str = include_str!("oidc_test_key.pem");
const TEST_KEY_N: &str = "_2VUAuSfNNUYJChOfHeULEodI6oZElWr4uxSGxHEZxZ4yfJCuwqcl_-8srLv0PHMi4Opl59jgMVSO47lkAVoAx4DYSpPnqvf8EeR0btWJkRph3X4EXa1DFrJlQZdgEc3Sw0N6q-21mYHG6wGnFDuxhH1vWq_tQkHSpwXbtGjdjYmOLFJJNdWt9lrSmdb286ZSCcbHxAcU6hkZ_xMHEk7fa9fKj3kAkLbSAMRO2V1tlyJB3zX4JE-xrWZ48b_Y47fENcOKHD_h-Fy72d3HggD6KDU5wQ7014kfx0fWyTAgB4Amq02BAmRldLi2_FSMPNOYvmzfNn28eDV1X4ia-c4NQ";
pub const TEST_KID: &str = "nimbus-test-1";
pub const TEST_CLIENT_ID: &str = "nimbus-app";
pub const TEST_AUDIENCE: &str = "nimbus-sync";

struct Code {
    client_id: String,
    redirect_uri: String,
    challenge: String,
    grant: Grant,
}

/// Who signed in, in which session, and when they last entered a password.
#[derive(Clone)]
struct Grant {
    subject: String,
    sid: String,
    auth_time: u64,
}

struct DeviceAuth {
    client_id: String,
    user_code: String,
    subject: Option<String>,
    denied: bool,
    expires: Instant,
    last_poll: Option<Instant>,
}

struct Inner {
    issuer: String,
    default_subject: String,
    token_ttl: Duration,
    codes: HashMap<String, Code>,
    devices: HashMap<String, DeviceAuth>,
    /// refresh token -> the sign-in it continues
    refresh: HashMap<String, Grant>,
    /// subject -> the browser's single sign-on session (sid, auth_time), like a provider's session cookie
    sso: HashMap<String, (String, u64)>,
    counter: u64,
}

impl Inner {
    fn random(&mut self, prefix: &str) -> String {
        self.counter += 1;
        let mut b = [0u8; 16];
        getrandom::getrandom(&mut b).expect("random");
        format!("{prefix}{}{}", self.counter, URL_SAFE_NO_PAD.encode(b))
    }
}

#[derive(Clone)]
pub struct MockOidc {
    pub issuer: String,
    inner: Arc<Mutex<Inner>>,
}

impl MockOidc {
    /// Approve a pending device sign-in as `subject`. Returns false if no
    /// such code is pending.
    pub fn approve_device(&self, user_code: &str, subject: &str) -> bool {
        let mut g = self.inner.lock().unwrap();
        let now = Instant::now();
        // A code that was denied or has expired is finished; approving it later changes nothing.
        match g.devices.values_mut().find(|d| d.user_code == user_code && !d.denied && now <= d.expires) {
            Some(d) => {
                d.subject = Some(subject.to_owned());
                true
            }
            None => false,
        }
    }

    pub fn deny_device(&self, user_code: &str) -> bool {
        let mut g = self.inner.lock().unwrap();
        let now = Instant::now();
        g.devices
            .values_mut()
            .find(|d| d.user_code == user_code && d.subject.is_none() && now <= d.expires)
            .map(|d| d.denied = true)
            .is_some()
    }

    /// Lifetime of issued access tokens (default 10 minutes).
    pub fn set_token_ttl(&self, ttl: Duration) {
        self.inner.lock().unwrap().token_ttl = ttl;
    }

    /// Invalidate every refresh token (as if the user signed out everywhere at the provider).
    pub fn revoke_refresh_tokens(&self) {
        self.inner.lock().unwrap().refresh.clear();
    }

    /// How many refresh tokens still work.
    pub fn refresh_tokens(&self) -> usize {
        self.inner.lock().unwrap().refresh.len()
    }

    /// A token that expired `ago` seconds ago (for server tests).
    pub fn expired_token(&self, subject: &str, audience: &str, ago: u64) -> String {
        let g = self.inner.lock().unwrap();
        let now = now_secs();
        let claims = json!({"iss": g.issuer, "sub": subject, "aud": audience, "iat": now - ago - 600, "exp": now - ago});
        let mut h = Header::new(Algorithm::RS256);
        h.kid = Some(TEST_KID.into());
        jsonwebtoken::encode(&h, &claims, &EncodingKey::from_rsa_pem(TEST_KEY_PEM.as_bytes()).expect("test key")).expect("sign")
    }

    /// Mint an access token directly (for server tests).
    pub fn access_token(&self, subject: &str, audience: &str, ttl: Duration) -> String {
        let g = self.inner.lock().unwrap();
        sign(&g.issuer, subject, audience, ttl, json!({}))
    }

    /// An access token from identity-provider session `sid` (for server tests).
    pub fn session_access_token(&self, subject: &str, sid: &str, ttl: Duration) -> String {
        let g = self.inner.lock().unwrap();
        sign(&g.issuer, subject, TEST_AUDIENCE, ttl, json!({"sid": sid}))
    }

    /// An ID token for session `sid`, saying the password was last entered at `auth_time` (Unix seconds).
    pub fn id_token(&self, subject: &str, sid: &str, auth_time: u64) -> String {
        let g = self.inner.lock().unwrap();
        sign(&g.issuer, subject, TEST_CLIENT_ID, g.token_ttl, json!({"sid": sid, "auth_time": auth_time}))
    }

    /// The current time as the provider sees it (for `auth_time`).
    pub fn now(&self) -> u64 {
        now_secs()
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

fn sign(issuer: &str, subject: &str, audience: &str, ttl: Duration, extra: Value) -> String {
    let now = now_secs();
    let mut claims = json!({
        "iss": issuer, "sub": subject, "aud": audience,
        "iat": now, "exp": now + ttl.as_secs(), "name": format!("Test user {subject}"),
    });
    if let (Some(c), Value::Object(extra)) = (claims.as_object_mut(), extra) {
        c.extend(extra);
    }
    let mut h = Header::new(Algorithm::RS256);
    h.kid = Some(TEST_KID.into());
    jsonwebtoken::encode(&h, &claims, &EncodingKey::from_rsa_pem(TEST_KEY_PEM.as_bytes()).expect("test key")).expect("sign")
}

/// Start the provider on `addr`; the issuer is `http://{bound address}`.
pub async fn spawn_oidc(addr: SocketAddr) -> std::io::Result<MockOidc> {
    spawn_oidc_as(addr, None).await
}

/// Like [`spawn_oidc`] with an explicit issuer URL (e.g. the LAN address when
/// bound to `0.0.0.0`).
pub async fn spawn_oidc_as(addr: SocketAddr, issuer: Option<String>) -> std::io::Result<MockOidc> {
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let issuer = issuer.unwrap_or(format!("http://{}", listener.local_addr()?));
    let inner = Arc::new(Mutex::new(Inner {
        issuer: issuer.clone(),
        default_subject: "user-1".into(),
        token_ttl: Duration::from_secs(600),
        codes: HashMap::new(),
        devices: HashMap::new(),
        refresh: HashMap::new(),
        sso: HashMap::new(),
        counter: 0,
    }));
    let mock = MockOidc { issuer, inner };
    let app = Router::new()
        .route("/.well-known/openid-configuration", get(discovery))
        .route("/jwks", get(jwks))
        .route("/authorize", get(authorize))
        .route("/device_authorization", post(device_authorization))
        .route("/device", get(device_page))
        .route("/token", post(token))
        .route("/revoke", post(revoke))
        .with_state(mock.clone());
    tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    });
    Ok(mock)
}

async fn discovery(State(m): State<MockOidc>) -> Json<Value> {
    let i = &m.issuer;
    Json(json!({
        "issuer": i,
        "authorization_endpoint": format!("{i}/authorize"),
        "token_endpoint": format!("{i}/token"),
        "device_authorization_endpoint": format!("{i}/device_authorization"),
        "revocation_endpoint": format!("{i}/revoke"),
        "jwks_uri": format!("{i}/jwks"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code", "refresh_token", "urn:ietf:params:oauth:grant-type:device_code"],
        "code_challenge_methods_supported": ["S256"],
        "subject_types_supported": ["public"],
        "id_token_signing_alg_values_supported": ["RS256"],
    }))
}

async fn jwks() -> Json<Value> {
    Json(json!({"keys": [{"kty": "RSA", "kid": TEST_KID, "use": "sig", "alg": "RS256", "n": TEST_KEY_N, "e": "AQAB"}]}))
}

fn oauth_error(status: StatusCode, error: &str) -> Response {
    (status, Json(json!({"error": error}))).into_response()
}

#[derive(Deserialize)]
struct AuthorizeQuery {
    response_type: String,
    client_id: String,
    redirect_uri: String,
    #[serde(default)]
    state: Option<String>,
    code_challenge: Option<String>,
    code_challenge_method: Option<String>,
    #[serde(default)]
    login_hint: Option<String>,
    #[serde(default)]
    prompt: Option<String>,
}

/// `http://127.0.0.1:<port>/…` or `http://[::1]:<port>/…`, with the port running right up to the path: anything else
/// between them (`127.0.0.1:80@evil.example`) would make the real host something other than loopback.
fn is_loopback_redirect(uri: &str) -> bool {
    let rest = uri.strip_prefix("http://127.0.0.1:").or_else(|| uri.strip_prefix("http://[::1]:"));
    let Some(rest) = rest else { return false };
    let port = rest.split(['/', '?', '#']).next().unwrap_or("");
    port.parse::<u16>().is_ok_and(|p| p > 0)
}

async fn authorize(State(m): State<MockOidc>, Query(q): Query<AuthorizeQuery>) -> Response {
    if q.response_type != "code" || q.client_id != TEST_CLIENT_ID || !is_loopback_redirect(&q.redirect_uri) {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_request");
    }
    // Public clients must use PKCE.
    let (Some(challenge), Some("S256")) = (q.code_challenge.filter(|c| !c.is_empty()), q.code_challenge_method.as_deref()) else {
        return oauth_error(StatusCode::BAD_REQUEST, "invalid_request");
    };
    let mut g = m.inner.lock().unwrap();
    let code = g.random("code-");
    let subject = q.login_hint.unwrap_or_else(|| g.default_subject.clone());
    // Single sign-on: the existing session is reused, and only a real password prompt moves auth_time on.
    let (sid, auth_time) = match g.sso.get(&subject).cloned() {
        // Always later than the sign-in before it, even within the same second, so tests can tell the two apart.
        Some((sid, prev)) if q.prompt.as_deref() == Some("login") => (sid, now_secs().max(prev + 1)),
        Some(existing) => existing,
        None => (g.random("sid-"), now_secs()),
    };
    g.sso.insert(subject.clone(), (sid.clone(), auth_time));
    let grant = Grant { subject, sid, auth_time };
    g.codes.insert(code.clone(), Code { client_id: q.client_id, redirect_uri: q.redirect_uri.clone(), challenge, grant });
    let mut url = url_with(&q.redirect_uri, &[("code", &code)]);
    if let Some(s) = q.state {
        url = url_with(&url, &[("state", &s)]);
    }
    Redirect::to(&url).into_response()
}

fn url_with(base: &str, params: &[(&str, &str)]) -> String {
    let mut out = base.to_owned();
    for (k, v) in params {
        out.push(if out.contains('?') { '&' } else { '?' });
        out.push_str(k);
        out.push('=');
        out.push_str(&v.replace('%', "%25").replace('&', "%26").replace('=', "%3D").replace(' ', "%20").replace('#', "%23"));
    }
    out
}

#[derive(Deserialize)]
struct DeviceAuthForm {
    client_id: String,
}

async fn device_authorization(State(m): State<MockOidc>, Form(f): Form<DeviceAuthForm>) -> Response {
    if f.client_id != TEST_CLIENT_ID {
        return oauth_error(StatusCode::UNAUTHORIZED, "invalid_client");
    }
    let mut g = m.inner.lock().unwrap();
    let device_code = g.random("dev-");
    let n = g.counter;
    let user_code = format!("NMBS-{:04}", n % 10_000);
    g.devices.insert(
        device_code.clone(),
        DeviceAuth {
            client_id: f.client_id,
            user_code: user_code.clone(),
            subject: None,
            denied: false,
            expires: Instant::now() + Duration::from_secs(600),
            last_poll: None,
        },
    );
    let i = &g.issuer;
    Json(json!({
        "device_code": device_code,
        "user_code": user_code,
        "verification_uri": format!("{i}/device"),
        "verification_uri_complete": format!("{i}/device?user_code={user_code}"),
        "expires_in": 600,
        "interval": 1,
    }))
    .into_response()
}

#[derive(Deserialize)]
struct DevicePage {
    user_code: String,
    #[serde(default)]
    subject: Option<String>,
}

async fn device_page(State(m): State<MockOidc>, Query(q): Query<DevicePage>) -> Response {
    let subject = q.subject.unwrap_or_else(|| m.inner.lock().unwrap().default_subject.clone());
    if m.approve_device(&q.user_code, &subject) {
        "Device approved. You can return to your TV.".into_response()
    } else {
        (StatusCode::NOT_FOUND, "unknown code").into_response()
    }
}

#[derive(Deserialize)]
struct TokenForm {
    grant_type: String,
    #[serde(default)]
    code: Option<String>,
    #[serde(default)]
    redirect_uri: Option<String>,
    #[serde(default)]
    client_id: Option<String>,
    #[serde(default)]
    code_verifier: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    device_code: Option<String>,
}

fn tokens(g: &mut Inner, grant: Grant) -> Response {
    let access = sign(&g.issuer, &grant.subject, TEST_AUDIENCE, g.token_ttl, json!({"sid": grant.sid}));
    let id_token = sign(&g.issuer, &grant.subject, TEST_CLIENT_ID, g.token_ttl, json!({"sid": grant.sid, "auth_time": grant.auth_time}));
    let refresh = g.random("rt-");
    g.refresh.insert(refresh.clone(), grant);
    Json(json!({
        "access_token": access, "token_type": "Bearer", "expires_in": g.token_ttl.as_secs(),
        "refresh_token": refresh, "id_token": id_token, "scope": "openid profile offline_access",
    }))
    .into_response()
}

async fn token(State(m): State<MockOidc>, Form(f): Form<TokenForm>) -> Response {
    let mut g = m.inner.lock().unwrap();
    if f.client_id.as_deref() != Some(TEST_CLIENT_ID) {
        return oauth_error(StatusCode::UNAUTHORIZED, "invalid_client");
    }
    match f.grant_type.as_str() {
        "authorization_code" => {
            let Some(c) = f.code.as_deref().and_then(|c| g.codes.remove(c)) else {
                return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant");
            };
            let verifier = f.code_verifier.unwrap_or_default();
            let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
            if c.client_id != TEST_CLIENT_ID || f.redirect_uri.as_deref() != Some(c.redirect_uri.as_str()) || challenge != c.challenge {
                return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant");
            }
            tokens(&mut g, c.grant)
        }
        "refresh_token" => {
            // Rotation: the old refresh token stops working.
            let Some(grant) = f.refresh_token.as_deref().and_then(|t| g.refresh.remove(t)) else {
                return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant");
            };
            tokens(&mut g, grant)
        }
        "urn:ietf:params:oauth:grant-type:device_code" => {
            let Some(code) = f.device_code else { return oauth_error(StatusCode::BAD_REQUEST, "invalid_request") };
            let Some(d) = g.devices.get_mut(&code) else { return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant") };
            if d.client_id != TEST_CLIENT_ID {
                return oauth_error(StatusCode::BAD_REQUEST, "invalid_grant");
            }
            if Instant::now() > d.expires {
                g.devices.remove(&code);
                return oauth_error(StatusCode::BAD_REQUEST, "expired_token");
            }
            if d.denied {
                g.devices.remove(&code);
                return oauth_error(StatusCode::BAD_REQUEST, "access_denied");
            }
            let too_fast = d.last_poll.is_some_and(|t| t.elapsed() < Duration::from_millis(900));
            d.last_poll = Some(Instant::now());
            if too_fast {
                return oauth_error(StatusCode::BAD_REQUEST, "slow_down");
            }
            match d.subject.clone() {
                None => oauth_error(StatusCode::BAD_REQUEST, "authorization_pending"),
                Some(subject) => {
                    g.devices.remove(&code);
                    // A TV signs in on its own: a session of its own.
                    let grant = Grant { subject, sid: g.random("sid-"), auth_time: now_secs() };
                    tokens(&mut g, grant)
                }
            }
        }
        _ => oauth_error(StatusCode::BAD_REQUEST, "unsupported_grant_type"),
    }
}

#[derive(Deserialize)]
struct RevokeForm {
    client_id: String,
    token: String,
}

/// RFC 7009: an unknown token is fine too.
async fn revoke(State(m): State<MockOidc>, Form(f): Form<RevokeForm>) -> Response {
    if f.client_id != TEST_CLIENT_ID {
        return oauth_error(StatusCode::UNAUTHORIZED, "invalid_client");
    }
    m.inner.lock().unwrap().refresh.remove(&f.token);
    StatusCode::OK.into_response()
}

#[cfg(test)]
mod tests {
    use super::is_loopback_redirect;

    #[test]
    fn only_real_loopback_redirects_are_accepted() {
        for ok in ["http://127.0.0.1:8123/cb", "http://[::1]:9/", "http://127.0.0.1:65535", "http://127.0.0.1:80?x=1"] {
            assert!(is_loopback_redirect(ok), "{ok}");
        }
        for bad in [
            "http://127.0.0.1:80@evil.example/cb",
            "http://127.0.0.1:/cb",
            "http://127.0.0.1:0/cb",
            "http://127.0.0.1:99999/cb",
            "http://127.0.0.1.evil.example:80/cb",
            "https://127.0.0.1:80/cb",
            "http://localhost:80/cb",
            "",
        ] {
            assert!(!is_loopback_redirect(bad), "{bad}");
        }
    }
}
