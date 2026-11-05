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
use std::time::{Duration, Instant};
use tokio::sync::Mutex;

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
    keys: Mutex<Option<Keys>>,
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
        Ok(Self { settings, http, keys: Mutex::new(None) })
    }

    async fn get_json<T: serde::de::DeserializeOwned>(&self, url: &str) -> Result<T, AuthError> {
        let res = self.http.get(url).send().await.map_err(|e| AuthError::Provider(e.without_url().to_string()))?;
        if !res.status().is_success() {
            return Err(AuthError::Provider(format!("{url} answered {}", res.status())));
        }
        res.json().await.map_err(|e| AuthError::Provider(format!("bad response from {url}: {}", e.without_url())))
    }

    async fn load(&self, guard: &mut Option<Keys>) -> Result<(), AuthError> {
        let (issuer, jwks_uri) = match guard.as_ref() {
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
        *guard = Some(Keys { issuer, jwks_uri, set, fetched: Instant::now() });
        Ok(())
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

    pub async fn verify(&self, token: &str) -> Result<Principal, AuthError> {
        let header = decode_header(token).map_err(|_| AuthError::Invalid("not a JWT".into()))?;
        if !ALLOWED.contains(&header.alg) {
            return Err(AuthError::Invalid(format!("algorithm {:?} not allowed", header.alg)));
        }
        let (issuer, key) = {
            let mut guard = self.keys.lock().await;
            if guard.is_none() {
                self.load(&mut guard).await?;
            }
            let found = guard.as_ref().and_then(|k| Self::pick(&k.set, header.kid.as_deref(), header.alg)).cloned();
            let found = match found {
                Some(k) => Some(k),
                None if guard.as_ref().is_some_and(|k| k.fetched.elapsed() >= REFRESH_COOLDOWN) => {
                    self.load(&mut guard).await?;
                    guard.as_ref().and_then(|k| Self::pick(&k.set, header.kid.as_deref(), header.alg)).cloned()
                }
                None => None,
            };
            let issuer = guard.as_ref().map(|k| k.issuer.clone()).unwrap_or_default();
            (issuer, found.ok_or_else(|| AuthError::Invalid("signing key not recognized".into()))?)
        };
        let decoding = DecodingKey::from_jwk(&key).map_err(|e| AuthError::Invalid(e.to_string()))?;
        let mut v = Validation::new(header.alg);
        v.set_issuer(&[issuer.as_str()]);
        v.set_audience(&[self.settings.audience.as_str()]);
        v.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        v.leeway = 30;
        let data = decode::<Claims>(token, &decoding, &v).map_err(|e| AuthError::Invalid(e.to_string()))?;
        let c = data.claims;
        if c.sub.is_empty() || c.sub.len() > 255 {
            return Err(AuthError::Invalid("bad subject".into()));
        }
        let display_name = c.name.or(c.preferred_username).or(c.email).map(|n| n.chars().take(100).collect());
        Ok(Principal { issuer, subject: c.sub, display_name })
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
