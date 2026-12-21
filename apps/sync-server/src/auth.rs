//! Access-token validation against an OpenID Connect provider.
//!
//! The server never sees passwords. Clients sign in with the provider
//! (authorization code + PKCE, or the device flow on TVs) and send the access
//! token; this module checks its signature against the provider's published
//! keys and its issuer, audience and expiry. Keys are discovered from
//! `{issuer}/.well-known/openid-configuration` on first use and re-fetched
//! (at most once a minute) when a token names a key we haven't seen, which is
//! how provider key rotation is picked up.

use jsonwebtoken::jwk::{Jwk, JwkSet, KeyAlgorithm, PublicKeyUse};
use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header};
use serde::Deserialize;
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct OidcSettings {
    pub issuer: String,
    /// Expected `aud` of access tokens.
    pub audience: String,
    /// Allow an `http://` issuer (local development and tests only).
    pub allow_http: bool,
}

/// Who a valid token belongs to.
#[derive(Debug, Clone, PartialEq)]
pub struct Principal {
    pub issuer: String,
    pub subject: String,
    pub display_name: Option<String>,
    /// The identity-provider session the token belongs to (the `sid` claim), when the provider says.
    pub session: Option<String>,
}

/// What a verified ID token says about a sign-in.
#[derive(Debug, Clone, PartialEq)]
pub struct SignIn {
    pub subject: String,
    pub session: Option<String>,
    /// When the person last actually entered their password (Unix seconds), if the provider says.
    pub auth_time: Option<i64>,
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("missing or malformed bearer token")]
    Missing,
    #[error("token rejected: {0}")]
    Invalid(String),
    #[error("identity provider unavailable: {0}")]
    Provider(String),
}

const ALLOWED: &[Algorithm] = &[
    Algorithm::RS256,
    Algorithm::RS384,
    Algorithm::RS512,
    Algorithm::PS256,
    Algorithm::PS384,
    Algorithm::PS512,
    Algorithm::ES256,
    Algorithm::ES384,
    Algorithm::EdDSA,
];

/// Refetch the key set at most this often when a token names an unknown key.
const REFRESH_COOLDOWN: Duration = Duration::from_secs(60);

/// After a failed fetch, requests that need keys fail at once for this long instead of each trying (and waiting out
/// the 10 s time-out) one behind another while the identity provider is down.
const FAILURE_COOLDOWN: Duration = Duration::from_secs(5);

/// The most an identity-provider document (discovery, key set) may be.
const MAX_PROVIDER_JSON: usize = 1024 * 1024;

#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    jwks_uri: String,
}

#[derive(Deserialize)]
struct Claims {
    sub: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    preferred_username: Option<String>,
    #[serde(default)]
    email: Option<String>,
    #[serde(default)]
    sid: Option<String>,
    #[serde(default)]
    auth_time: Option<i64>,
}

struct Keys {
    issuer: String,
    jwks_uri: String,
    set: JwkSet,
    fetched: Instant,
}

pub struct OidcVerifier {
    settings: OidcSettings,
    http: reqwest::Client,
    /// The provider's keys as last fetched. Every request reads this without waiting on anything; a fetch swaps in a
    /// new set when it's done.
    keys: RwLock<Option<Arc<Keys>>>,
    /// Held while fetching keys, so concurrent requests that need new keys share one fetch instead of each making one.
    fetching: tokio::sync::Mutex<()>,
    refresh_cooldown: Duration,
    /// When the last key fetch failed, until the next success.
    last_failure: std::sync::Mutex<Option<Instant>>,
    failure_cooldown: Duration,
}

impl OidcVerifier {
    pub fn new(settings: OidcSettings) -> anyhow::Result<Self> {
        let issuer = url::Url::parse(&settings.issuer)?;
        if issuer.scheme() != "https" && !(settings.allow_http && issuer.scheme() == "http") {
            anyhow::bail!("OIDC issuer must be https:// (set OIDC_ALLOW_HTTP=1 only for local testing)");
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("nimbus-sync-server/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            settings,
            http,
            keys: RwLock::new(None),
            fetching: tokio::sync::Mutex::new(()),
            refresh_cooldown: REFRESH_COOLDOWN,
            last_failure: std::sync::Mutex::new(None),
            failure_cooldown: FAILURE_COOLDOWN,
        })
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<T, AuthError> {
        let res = self.http.get(url).send().await.map_err(|e| AuthError::Provider(e.without_url().to_string()))?;
        if !res.status().is_success() {
            return Err(AuthError::Provider(format!("{url} answered {}", res.status())));
        }
        // Read at most MAX_PROVIDER_JSON: a provider (or whatever answers in its place) can't make the server buffer more.
        if res.content_length().is_some_and(|n| n > MAX_PROVIDER_JSON as u64) {
            return Err(AuthError::Provider(format!("{url} answered with too much data")));
        }
        let mut res = res;
        let mut body = Vec::new();
        while let Some(chunk) =
            res.chunk().await.map_err(|e| AuthError::Provider(format!("bad response from {url}: {}", e.without_url())))?
        {
            if body.len() + chunk.len() > MAX_PROVIDER_JSON {
                return Err(AuthError::Provider(format!("{url} answered with too much data")));
            }
            body.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&body).map_err(|e| AuthError::Provider(format!("bad response from {url}: {e}")))
    }

    fn current(&self) -> Option<Arc<Keys>> {
        self.keys.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Fetch the keys again, unless another request already did while this one waited its turn. `seen` is the key
    /// set the caller looked in (`None`: there was none yet).
    async fn reload(&self, seen: Option<&Arc<Keys>>) -> Result<Arc<Keys>, AuthError> {
        let _one_fetch = self.fetching.lock().await;
        let current = self.current();
        if let Some(k) = &current
            && seen.is_none_or(|s| !Arc::ptr_eq(s, k))
        {
            return Ok(k.clone()); // fetched by someone else meanwhile
        }
        // The provider failed a moment ago: say so at once rather than make this request wait on it too.
        let recently_failed =
            self.last_failure.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|t| t.elapsed() < self.failure_cooldown);
        if recently_failed {
            return Err(AuthError::Provider("the identity provider isn't answering; try again in a few seconds".into()));
        }
        let keys = match self.fetch(current.as_deref()).await {
            Ok(k) => Arc::new(k),
            Err(e) => {
                *self.last_failure.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now());
                return Err(e);
            }
        };
        *self.last_failure.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.keys.write().unwrap_or_else(|e| e.into_inner()) = Some(keys.clone());
        Ok(keys)
    }

    async fn fetch(&self, current: Option<&Keys>) -> Result<Keys, AuthError> {
        let (issuer, jwks_uri) = match current {
            Some(k) => (k.issuer.clone(), k.jwks_uri.clone()),
            None => {
                let base = self.settings.issuer.trim_end_matches('/');
                let d: Discovery = self.get_json(&format!("{base}/.well-known/openid-configuration")).await?;
                // OIDC Discovery §4.3: the document must name the issuer we asked for.
                if d.issuer.trim_end_matches('/') != base {
                    return Err(AuthError::Provider(format!("discovery issuer {:?} doesn't match {:?}", d.issuer, base)));
                }
                let jwks = url::Url::parse(&d.jwks_uri).map_err(|e| AuthError::Provider(e.to_string()))?;
                if jwks.scheme() != "https" && !(self.settings.allow_http && jwks.scheme() == "http") {
                    return Err(AuthError::Provider("jwks_uri must be https".into()));
                }
                (d.issuer, d.jwks_uri)
            }
        };
        let set: JwkSet = self.get_json(&jwks_uri).await?;
        Ok(Keys { issuer, jwks_uri, set, fetched: Instant::now() })
    }

    fn pick<'a>(set: &'a JwkSet, kid: Option<&str>, alg: Algorithm) -> Option<&'a Jwk> {
        let usable = |k: &&Jwk| {
            k.common.public_key_use.as_ref().is_none_or(|u| *u == PublicKeyUse::Signature)
                && k.common.key_algorithm.is_none_or(|ka| key_alg_matches(ka, alg))
        };
        match kid {
            Some(kid) => set.keys.iter().filter(usable).find(|k| k.common.key_id.as_deref() == Some(kid)),
            None => {
                let mut it = set.keys.iter().filter(usable);
                let first = it.next();
                // Without a kid, only accept an unambiguous single key.
                if it.next().is_some() { None } else { first }
            }
        }
    }

    /// Check an access token for this server.
    pub async fn verify(&self, token: &str) -> Result<Principal, AuthError> {
        let audience = self.settings.audience.clone();
        let (issuer, c) = self.decode(token, &audience).await?;
        let non_empty = |s: Option<String>| s.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty());
        let display_name = non_empty(c.name)
            .or_else(|| non_empty(c.preferred_username))
            .or_else(|| non_empty(c.email))
            .map(|n| n.chars().take(100).collect());
        Ok(Principal { issuer, subject: c.sub, display_name, session: session_id(c.sid)? })
    }

    /// Check an ID token issued to the app (`client_id` is its audience).
    pub async fn verify_id_token(&self, token: &str, client_id: &str) -> Result<SignIn, AuthError> {
        let (_, c) = self.decode(token, client_id).await?;
        Ok(SignIn { subject: c.sub, session: session_id(c.sid)?, auth_time: c.auth_time.filter(|t| *t > 0) })
    }

    async fn decode(&self, token: &str, audience: &str) -> Result<(String, Claims), AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::Invalid("not a JWT".into()))?;
        if !ALLOWED.contains(&header.alg) {
            return Err(AuthError::Invalid(format!("algorithm {:?} not allowed", header.alg)));
        }
        let pick = |keys: &Keys| Self::pick(&keys.set, header.kid.as_deref(), header.alg).cloned();
        let mut keys = match self.current() {
            Some(k) => k,
            None => self.reload(None).await?,
        };
        let mut found = pick(&keys);
        // A key id we don't know may be a rotation: look again, but not more than once per cooldown.
        if found.is_none() && keys.fetched.elapsed() >= self.refresh_cooldown {
            keys = self.reload(Some(&keys)).await?;
            found = pick(&keys);
        }
        let key = found.ok_or_else(|| AuthError::Invalid("signing key not recognized".into()))?;
        let issuer = keys.issuer.clone();
        let decoding = DecodingKey::from_jwk(&key).map_err(|e| AuthError::Invalid(e.to_string()))?;
        let mut v = Validation::new(header.alg);
        v.set_issuer(&[issuer.as_str()]);
        v.set_audience(&[audience]);
        v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        v.validate_nbf = true;
        v.leeway = 30;
        let data = decode::<Claims>(token, &decoding, &v).map_err(|e| AuthError::Invalid(e.to_string()))?;
        let c = data.claims;
        if c.sub.is_empty() || c.sub.len() > 255 {
            return Err(AuthError::Invalid("bad subject".into()));
        }
        Ok((issuer, c))
    }
}

/// An empty `sid` is no session; an absurdly long one is refused rather than stored.
fn session_id(sid: Option<String>) -> Result<Option<String>, AuthError> {
    match sid.filter(|s| !s.is_empty()) {
        Some(s) if s.len() > 255 => Err(AuthError::Invalid("bad session id".into())),
        other => Ok(other),
    }
}

fn key_alg_matches(ka: KeyAlgorithm, alg: Algorithm) -> bool {
    matches!(
        (ka, alg),
        (KeyAlgorithm::RS256, Algorithm::RS256)
            | (KeyAlgorithm::RS384, Algorithm::RS384)
            | (KeyAlgorithm::RS512, Algorithm::RS512)
            | (KeyAlgorithm::PS256, Algorithm::PS256)
            | (KeyAlgorithm::PS384, Algorithm::PS384)
            | (KeyAlgorithm::PS512, Algorithm::PS512)
            | (KeyAlgorithm::ES256, Algorithm::ES256)
            | (KeyAlgorithm::ES384, Algorithm::ES384)
            | (KeyAlgorithm::EdDSA, Algorithm::EdDSA)
    )
}

/// `Authorization: Bearer <token>`.
pub fn bearer(value: Option<&str>) -> Result<&str, AuthError> {
    let v = value.ok_or(AuthError::Missing)?;
    let (scheme, token) = v.split_once(' ').ok_or(AuthError::Missing)?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.trim().is_empty() || token.len() > 16 * 1024 {
        return Err(AuthError::Missing);
    }
    Ok(token.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use base64::engine::general_purpose::URL_SAFE_NO_PAD;
    use nimbus_test_fixtures::oidc::{MockOidc, TEST_AUDIENCE, spawn_oidc_as};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    /// The test provider behind a proxy that counts key fetches and can make them slow.
    struct Provider {
        oidc: MockOidc,
        jwks_fetches: Arc<AtomicUsize>,
        discovery_fetches: Arc<AtomicUsize>,
        jwks_delay_ms: Arc<AtomicU64>,
    }

    async fn provider() -> Provider {
        let proxy = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", proxy.local_addr().unwrap());
        let real = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let oidc = spawn_oidc_as(real, Some(issuer)).await.unwrap();
        let (jwks_fetches, discovery_fetches) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let jwks_delay_ms = Arc::new(AtomicU64::new(0));
        let (j, d, delay) = (Arc::clone(&jwks_fetches), Arc::clone(&discovery_fetches), Arc::clone(&jwks_delay_ms));
        let app = axum::Router::new().fallback(move |uri: axum::http::Uri| {
            let (j, d, delay) = (j.clone(), d.clone(), delay.clone());
            async move {
                if uri.path() == "/jwks" {
                    j.fetch_add(1, Ordering::SeqCst);
                    tokio::time::sleep(Duration::from_millis(delay.load(Ordering::SeqCst))).await;
                } else {
                    d.fetch_add(1, Ordering::SeqCst);
                }
                let body = reqwest::get(format!("http://{real}{}", uri.path())).await.unwrap().text().await.unwrap();
                ([(axum::http::header::CONTENT_TYPE, "application/json")], body)
            }
        });
        tokio::spawn(async move { axum::serve(proxy, app).await.unwrap() });
        Provider { oidc, jwks_fetches, discovery_fetches, jwks_delay_ms }
    }

    fn verifier(p: &Provider) -> OidcVerifier {
        OidcVerifier::new(OidcSettings { issuer: p.oidc.issuer.clone(), audience: TEST_AUDIENCE.into(), allow_http: true }).unwrap()
    }

    fn token(p: &Provider) -> String {
        p.oidc.access_token("u", TEST_AUDIENCE, Duration::from_secs(600))
    }

    /// A token naming a key the provider doesn't (yet) publish, as right after a key rotation.
    fn unknown_key_token(p: &Provider) -> String {
        let good = token(p);
        let (_, rest) = good.split_once('.').unwrap();
        let header = URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","typ":"JWT","kid":"rotated-key"}"#);
        format!("{header}.{rest}")
    }

    #[tokio::test]
    async fn a_cold_start_fetches_the_keys_once_for_everyone() {
        let p = provider().await;
        let v = Arc::new(verifier(&p));
        p.jwks_delay_ms.store(200, Ordering::SeqCst);
        let jobs: Vec<_> = (0..50)
            .map(|_| {
                let (v, t) = (v.clone(), token(&p));
                tokio::spawn(async move { v.verify(&t).await })
            })
            .collect();
        for j in jobs {
            assert_eq!(j.await.unwrap().unwrap().subject, "u");
        }
        assert_eq!(p.discovery_fetches.load(Ordering::SeqCst), 1);
        assert_eq!(p.jwks_fetches.load(Ordering::SeqCst), 1, "50 requests, one fetch");
    }

    #[tokio::test]
    async fn a_slow_key_refresh_doesnt_hold_up_tokens_with_known_keys() {
        let p = provider().await;
        let mut v = verifier(&p);
        v.refresh_cooldown = Duration::ZERO;
        let v = Arc::new(v);
        v.verify(&token(&p)).await.unwrap(); // keys loaded
        p.jwks_delay_ms.store(2_000, Ordering::SeqCst);

        let slow = {
            let (v, t) = (v.clone(), unknown_key_token(&p));
            tokio::spawn(async move { v.verify(&t).await })
        };
        tokio::time::sleep(Duration::from_millis(200)).await; // the refresh is under way
        let began = Instant::now();
        v.verify(&token(&p)).await.unwrap();
        assert!(began.elapsed() < Duration::from_millis(500), "waited {:?} behind the key fetch", began.elapsed());
        assert!(matches!(slow.await.unwrap(), Err(AuthError::Invalid(_))), "still an unknown key after looking again");
        assert_eq!(p.jwks_fetches.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn requests_waiting_on_the_same_refresh_share_it() {
        let p = provider().await;
        let mut v = verifier(&p);
        v.refresh_cooldown = Duration::ZERO;
        let v = Arc::new(v);
        v.verify(&token(&p)).await.unwrap();
        p.jwks_delay_ms.store(300, Ordering::SeqCst);
        let jobs: Vec<_> = (0..20)
            .map(|_| {
                let (v, t) = (v.clone(), unknown_key_token(&p));
                tokio::spawn(async move { v.verify(&t).await })
            })
            .collect();
        for j in jobs {
            assert!(j.await.unwrap().is_err());
        }
        assert_eq!(p.jwks_fetches.load(Ordering::SeqCst), 2, "the first load, then one refetch for all 20");
    }

    #[tokio::test]
    async fn unknown_keys_refetch_at_most_once_per_cooldown() {
        let p = provider().await;
        let v = verifier(&p); // the real one-minute cooldown
        v.verify(&token(&p)).await.unwrap();
        for _ in 0..10 {
            assert!(v.verify(&unknown_key_token(&p)).await.is_err());
        }
        assert_eq!(p.jwks_fetches.load(Ordering::SeqCst), 1, "a flood of made-up key ids can't hammer the provider");
    }

    #[tokio::test]
    async fn an_outage_at_startup_fails_requests_at_once_after_the_first_try() {
        // Nothing listens at the issuer, so every fetch would fail.
        let dead = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let v =
            OidcVerifier::new(OidcSettings { issuer: format!("http://{dead}"), audience: TEST_AUDIENCE.into(), allow_http: true }).unwrap();
        let token = format!("{}.{}.sig", URL_SAFE_NO_PAD.encode(r#"{"alg":"RS256","kid":"k"}"#), URL_SAFE_NO_PAD.encode("{}"));
        assert!(matches!(v.verify(&token).await, Err(AuthError::Provider(_))));
        let began = Instant::now();
        for _ in 0..20 {
            let Err(AuthError::Provider(m)) = v.verify(&token).await else { panic!("expected a provider error") };
            assert!(m.contains("isn't answering"), "{m}");
        }
        assert!(began.elapsed() < Duration::from_millis(500), "the 20 later requests each tried the provider again");
    }
}
