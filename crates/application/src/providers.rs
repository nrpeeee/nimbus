use crate::{
    AppCore, AppError, AppEvent, AppResult, ErrorCode, Installed, JellyfinCredentials, ProviderInfo, ProviderPreview, ProviderTrust,
    SecretStore,
};
use nimbus_custom_provider::CustomProvider;
use nimbus_domain::{MediaDetails, MediaId, MediaType, PlayableRef, StreamDescriptor, SubtitleDescriptor};
use nimbus_jellyfin_adapter::{JellyfinAuth, JellyfinProvider, authenticate_by_name, authenticate_with_api_key, normalize_server_url};
use nimbus_local_store::{ProviderRow, Store};
use nimbus_provider_api::{CatalogPage, CatalogRequest, MediaProvider, ProviderError, ProviderManifest, ProviderProtocol};
use nimbus_security::SafeHttpClient;
use nimbus_stremio::StremioProvider;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// OS credential-store key holding a provider's API token (never written to SQLite, logs, or sync).
pub fn provider_secret_key(provider_id: &str) -> String {
    format!("provider.secret.{provider_id}")
}

/// Enough for a Jellyfin server's `/System/Info/Public`.
const PUBLIC_INFO_LIMIT: usize = 64 * 1024;

/// Local-only non-secret Jellyfin metadata (currently `user_id`) stored in `user_preferences` with `sync = false`.
fn jellyfin_meta_key(provider_id: &str) -> String {
    format!("jellyfin.meta.{provider_id}")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct JellyfinMeta {
    user_id: String,
}

/// Normalize what the user pasted: trim, accept `stremio://` install links,
/// default to https.
pub(crate) fn normalize_input(raw: &str) -> AppResult<String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(AppError::invalid("Enter an add-on URL"));
    }
    if s.len() >= 10 && s.is_char_boundary(10) && s[..10].eq_ignore_ascii_case("stremio://") {
        let rest = &s[10..];
        // A link to an add-on on this machine can't be https: nothing there speaks TLS.
        let host = rest.split(['/', '?', ':', '#']).next().unwrap_or("");
        let local = host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || rest.starts_with("[::1]");
        return Ok(format!("{}://{rest}", if local { "http" } else { "https" }));
    }
    if s.contains("://") {
        return Ok(s.to_owned());
    }
    Ok(format!("https://{s}"))
}

/// `policy` allows only public addresses unless the user approved one, so an address it would refuse without those
/// approvals is a local one.
fn trust_of(manifest_url: &str, policy: &nimbus_security::NetworkPolicy) -> ProviderTrust {
    let Ok(url) = url::Url::parse(manifest_url) else { return ProviderTrust::Unencrypted };
    let host = url.host_str().unwrap_or_default();
    let approved = policy.approved().iter().any(|a| {
        a.host == host.trim_matches(['[', ']']).trim_end_matches('.').to_ascii_lowercase()
            && a.port.is_none_or(|p| Some(p) == url.port_or_known_default())
    });
    if approved || nimbus_security::NetworkPolicy::default().check_parsed(&url).is_err() {
        ProviderTrust::Local
    } else if url.scheme() == "https" {
        ProviderTrust::Encrypted
    } else {
        ProviderTrust::Unencrypted
    }
}

fn protocol_name(p: ProviderProtocol) -> &'static str {
    p.as_str()
}

fn trust_for(protocol: ProviderProtocol, manifest_url: &str, policy: &nimbus_security::NetworkPolicy) -> ProviderTrust {
    if protocol == ProviderProtocol::Jellyfin { ProviderTrust::Personal } else { trust_of(manifest_url, policy) }
}

/// What rebuilding the add-on list needs, so it can move to a blocking thread.
struct ProviderLoader {
    store: Arc<Mutex<Store>>,
    secrets: Option<Arc<dyn SecretStore>>,
    http: SafeHttpClient,
    requests: Arc<crate::health::RequestLog>,
    providers: Arc<RwLock<Vec<Installed>>>,
}

/// Stands in for an add-on that couldn't be loaded, so that it keeps its place in the list.
struct Unavailable(ProviderManifest);

impl Unavailable {
    fn refuse<T>(&self) -> Result<T, ProviderError> {
        Err(ProviderError::Unsupported("requests until it can be loaded".into()))
    }
}

#[async_trait::async_trait]
impl MediaProvider for Unavailable {
    fn manifest(&self) -> &ProviderManifest {
        &self.0
    }
    async fn get_catalog(&self, _: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
        self.refuse()
    }
    async fn get_metadata(&self, _: MediaType, _: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
        self.refuse()
    }
    async fn get_streams(&self, _: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
        self.refuse()
    }
    async fn get_subtitles(&self, _: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
        self.refuse()
    }
}

/// The `host` or `host:port` to allow for the add-on at `url`.
fn address_of(url: &str) -> Option<String> {
    let url = url::Url::parse(url).ok()?;
    let host = url.host_str()?;
    Some(url.port().map_or_else(|| host.to_owned(), |p| format!("{host}:{p}")))
}

/// What can still be said about an add-on whose stored manifest can't be read.
fn placeholder_manifest(row: &ProviderRow) -> ProviderManifest {
    let host = url::Url::parse(&row.manifest_url).ok().and_then(|u| u.host_str().map(str::to_owned));
    ProviderManifest {
        id: row.provider_id.clone(),
        version: "?".into(),
        name: host.unwrap_or_else(|| row.provider_id.clone()),
        description: None,
        logo: None,
        protocol: row.protocol.parse().unwrap_or(ProviderProtocol::Stremio),
        types: vec![],
        resources: vec![],
        catalogs: vec![],
        expiring_urls: false,
        requires_auth: false,
    }
}

impl ProviderLoader {
    /// Rebuild the list. Says whether an add-on stopped or started being loadable.
    fn reload(&self) -> AppResult<bool> {
        let (rows, device_id) = {
            let st = self.store.lock();
            (st.providers()?, st.device_id()?)
        };
        let mut list = Vec::new();
        for r in rows {
            let (provider, problem) = match self.load(&r, &device_id) {
                Ok(inner) => (Arc::new(crate::health::Timed { inner, log: self.requests.clone() }) as Arc<dyn MediaProvider>, None),
                Err((manifest, e)) => {
                    tracing::warn!(provider = %r.provider_id, "add-on not loaded: {}", e.message);
                    (Arc::new(Unavailable(*manifest)) as _, Some(e))
                }
            };
            list.push(Installed { provider, manifest_url: r.manifest_url, enabled: r.enabled, problem });
        }
        let broken = |l: &[Installed]| -> Vec<(String, ErrorCode)> {
            l.iter().filter_map(|i| i.problem.as_ref().map(|e| (i.provider.provider_id().to_owned(), e.code))).collect()
        };
        let mut p = self.providers.write();
        let changed = broken(&p) != broken(&list);
        *p = list;
        Ok(changed)
    }

    /// One stored add-on, or what is known of it and why it can't be used.
    fn load(&self, r: &ProviderRow, device_id: &str) -> Result<Arc<dyn MediaProvider>, (Box<ProviderManifest>, AppError)> {
        let manifest: ProviderManifest = serde_json::from_str(&r.manifest_json).map_err(|e| {
            tracing::warn!(provider = %r.provider_id, "stored manifest unreadable: {e}");
            (Box::new(placeholder_manifest(r)), AppError::new(ErrorCode::Storage, "Its saved details can't be read"))
        })?;
        let known = Box::new(manifest.clone());
        let loaded = match manifest.protocol {
            ProviderProtocol::Stremio => {
                StremioProvider::from_cached(self.http.clone(), &r.manifest_url, manifest).map(|p| Arc::new(p) as _).map_err(AppError::from)
            }
            ProviderProtocol::NimbusV1 => {
                CustomProvider::from_cached(self.http.clone(), &r.manifest_url, manifest).map(|p| Arc::new(p) as _).map_err(AppError::from)
            }
            ProviderProtocol::Jellyfin => self.jellyfin_sign_in(&r.provider_id).and_then(|(token, user_id)| {
                JellyfinProvider::from_cached(self.http.clone(), &r.manifest_url, token, user_id, device_id, manifest)
                    .map(|p| Arc::new(p) as _)
                    .map_err(AppError::from)
            }),
        };
        loaded.map_err(|mut e| {
            if e.code == ErrorCode::LocalNeedsApproval {
                // With its port, so that allowing it allows no more than this add-on needs.
                e.host = address_of(&r.manifest_url).or(e.host);
            }
            (known, e)
        })
    }

    /// The saved token and user id of a Jellyfin server.
    fn jellyfin_sign_in(&self, provider_id: &str) -> AppResult<(String, String)> {
        // Also the case for a moment at startup, until the shell has handed over the credential store.
        let secrets = self.secrets.as_ref().ok_or_else(|| AppError::invalid("Secure credential storage isn't available"))?;
        let token = secrets.get(&provider_secret_key(provider_id)).map_err(|e| {
            tracing::warn!(provider = %provider_id, "could not read Jellyfin token from SecretStore: {e}");
            AppError::new(ErrorCode::Storage, "Its saved sign-in can't be read from this device's credential storage")
        })?;
        let user_id = self
            .store
            .lock()
            .get_pref::<JellyfinMeta>(&jellyfin_meta_key(provider_id))
            .ok()
            .flatten()
            .map(|m| m.user_id)
            .unwrap_or_default();
        match token {
            Some(token) if !token.trim().is_empty() && !user_id.trim().is_empty() => Ok((token, user_id)),
            _ => Err(AppError::not_found("Its saved sign-in is missing. Connect the server again")),
        }
    }
}

impl AppCore {
    /// Rebuild the add-on list from the database. Reads it (and the OS credential store) on the calling thread: from
    /// async code, use [`Self::reload_providers_async`].
    pub(crate) fn reload_providers(&self) -> AppResult<()> {
        self.provider_loader().reload().map(|_| ())
    }

    /// [`Self::reload_providers`] on the blocking pool.
    pub(crate) async fn reload_providers_async(&self) -> AppResult<()> {
        self.reload_providers_blocking().await.map(|_| ())
    }

    async fn reload_providers_blocking(&self) -> AppResult<bool> {
        let loader = self.provider_loader();
        tokio::task::spawn_blocking(move || loader.reload()).await.map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
    }

    /// Reload, and tell the UI if an add-on stopped or started being loadable.
    pub(crate) async fn reload_providers_noting_changes(&self) -> AppResult<()> {
        if self.reload_providers_blocking().await? {
            self.emit(AppEvent::ProvidersChanged);
        }
        Ok(())
    }

    fn provider_loader(&self) -> ProviderLoader {
        ProviderLoader {
            store: self.store.clone(),
            secrets: self.sync_platform_secrets(),
            http: self.http.clone(),
            requests: self.requests.clone(),
            providers: self.providers.clone(),
        }
    }

    pub(crate) fn trust_for_provider(&self, protocol: ProviderProtocol, manifest_url: &str) -> ProviderTrust {
        trust_for(protocol, manifest_url, &self.policy.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn list_providers(&self) -> Vec<ProviderInfo> {
        self.providers
            .read()
            .iter()
            .map(|i| {
                let m = i.provider.manifest().clone();
                let trust = self.trust_for_provider(m.protocol, &i.manifest_url);
                ProviderInfo {
                    manifest: m,
                    manifest_url: i.manifest_url.clone(),
                    trust,
                    enabled: i.enabled,
                    health: self.requests.health(i.provider.provider_id()),
                    problem: i.problem.clone(),
                }
            })
            .collect()
    }

    /// Fetch and validate a provider without installing it. Works out the
    /// protocol from the URL, trying the custom API and then Stremio when the
    /// URL doesn't say.
    pub(crate) async fn load_provider(&self, raw: &str) -> AppResult<(Arc<dyn MediaProvider>, String)> {
        let input = normalize_input(raw)?;
        let url = self.http.check_url(&input)?;
        let path = url.path().trim_end_matches('/');
        if path.ends_with("/manifest.json") {
            let p = StremioProvider::load(self.http.clone(), url.as_str()).await?;
            return Ok((Arc::new(p), url.to_string()));
        }
        if path.ends_with("/v1/manifest") {
            let p = CustomProvider::load(self.http.clone(), url.as_str()).await?;
            let mu = p.manifest_url().to_string();
            return Ok((Arc::new(p), mu));
        }
        match CustomProvider::load(self.http.clone(), url.as_str()).await {
            Ok(p) => {
                let mu = p.manifest_url().to_string();
                Ok((Arc::new(p), mu))
            }
            Err(ProviderError::Network(e))
                if !matches!(e, nimbus_security::SecurityError::HttpStatus { .. } | nimbus_security::SecurityError::Decode(_)) =>
            {
                Err(e.into())
            }
            Err(_) => {
                let mut m = url.clone();
                m.set_path(&format!("{path}/manifest.json"));
                let p = StremioProvider::load(self.http.clone(), m.as_str()).await.map_err(|e| match e {
                    ProviderError::Network(nimbus_security::SecurityError::HttpStatus { status: 404, .. }) => AppError::new(
                        ErrorCode::NotFound,
                        "No add-on manifest found at that address (tried /v1/manifest and /manifest.json)",
                    ),
                    other => other.into(),
                })?;
                Ok((Arc::new(p), m.to_string()))
            }
        }
    }

    pub async fn preview_provider(&self, url: &str) -> AppResult<ProviderPreview> {
        let (p, manifest_url) = self.load_provider(url).await?;
        let id = p.provider_id().to_owned();
        let incoming_key = nimbus_stremio::canonical_manifest_key(&manifest_url);
        // One that couldn't be loaded can be installed over, which repairs it.
        let already_installed = self.providers.read().iter().filter(|i| i.problem.is_none()).any(|i| {
            i.provider.provider_id() == id
                || (incoming_key.is_some() && nimbus_stremio::canonical_manifest_key(&i.manifest_url) == incoming_key)
        });
        let trust = self.trust_for_provider(p.manifest().protocol, &manifest_url);
        Ok(ProviderPreview { manifest: p.manifest().clone(), manifest_url, trust, already_installed })
    }

    pub async fn install_provider(&self, url: &str) -> AppResult<ProviderInfo> {
        let info = self.install_provider_unrecorded(url).await?;
        if info.manifest.protocol != ProviderProtocol::Jellyfin {
            self.record_vault_change(&info.manifest_url, Some(info.enabled)).await;
        }
        Ok(info)
    }

    /// Install without noting it as a change made here (for restoring from the vault).
    pub(crate) async fn install_provider_unrecorded(&self, url: &str) -> AppResult<ProviderInfo> {
        let (p, manifest_url) = self.load_provider(url).await?;
        self.save_provider(&p, manifest_url, true).await
    }

    /// A password or API key isn't sent to a plain `http://` address outside the home network until the user agreed.
    async fn check_jellyfin_encryption(&self, creds: &JellyfinCredentials) -> AppResult<()> {
        if creds.allow_unencrypted {
            return Ok(());
        }
        let mut url = normalize_server_url(&creds.server_url)?;
        if trust_of(url.as_str(), &self.policy.read().unwrap_or_else(|e| e.into_inner())) != ProviderTrust::Unencrypted {
            return Ok(());
        }
        // A name can still turn out to be on the home network. Asking the server for its public details, with no sign-in,
        // finds that out: the client then stops for approval, and an approved address isn't asked about here again.
        let base = url.path().trim_end_matches('/').to_owned();
        url.set_path(&format!("{base}/System/Info/Public"));
        if let Err(e) = self.http.get_json_with_headers::<serde::de::IgnoredAny>(url.as_str(), &[], PUBLIC_INFO_LIMIT).await {
            let e = AppError::from(e);
            if e.code == ErrorCode::LocalNeedsApproval {
                return Err(e);
            }
        }
        Err(AppError::new(
            ErrorCode::NotEncrypted,
            "This address isn't encrypted (http://), and it isn't on your home network. Anyone on the way to the server could read your \
             sign-in and what you watch. If your server supports it, use its https:// address.",
        ))
    }

    async fn authenticate_jellyfin(&self, creds: &JellyfinCredentials, device_id: &str) -> AppResult<JellyfinAuth> {
        self.check_jellyfin_encryption(creds).await?;
        let api_key = creds.api_key.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let username = creds.username.as_deref().map(str::trim).filter(|s| !s.is_empty());
        if let Some(key) = api_key {
            Ok(authenticate_with_api_key(&self.http, &creds.server_url, key, device_id).await?)
        } else if let Some(user) = username {
            Ok(authenticate_by_name(&self.http, &creds.server_url, user, creds.password.as_deref().unwrap_or(""), device_id).await?)
        } else {
            Err(AppError::invalid("Provide either an API key or a username and password"))
        }
    }

    /// Test connectivity and credentials against a Jellyfin server without persisting the token or provider.
    pub async fn provider_test_jellyfin(&self, creds: JellyfinCredentials) -> AppResult<ProviderPreview> {
        let device_id = self.db(|s| s.device_id()).await?;
        let auth = self.authenticate_jellyfin(&creds, &device_id).await?;
        let base_url = auth.base_url.to_string();
        let p = JellyfinProvider::connect(self.http.clone(), auth, &device_id).await?;
        let id = p.provider_id().to_owned();
        let already_installed = self.providers.read().iter().any(|i| i.problem.is_none() && i.provider.provider_id() == id);
        Ok(ProviderPreview { manifest: p.manifest().clone(), manifest_url: base_url, trust: ProviderTrust::Personal, already_installed })
    }

    /// Authenticate against a Jellyfin server, store its API token exclusively in the OS `SecretStore`
    /// (`provider.secret.<provider_id>`), and persist only the clean base URL and library manifest locally.
    pub async fn provider_add_jellyfin(&self, creds: JellyfinCredentials) -> AppResult<ProviderInfo> {
        let secrets =
            self.sync_platform_secrets().ok_or_else(|| AppError::invalid("Secure credential storage isn't available in this build"))?;
        let device_id = self.db(|s| s.device_id()).await?;
        let auth = self.authenticate_jellyfin(&creds, &device_id).await?;
        let token = auth.access_token.clone();
        let user_id = auth.user_id.clone();
        let base_url = auth.base_url.to_string();
        let p = JellyfinProvider::connect(self.http.clone(), auth, &device_id).await?;
        let provider_id = p.provider_id().to_owned();
        let secret_key = provider_secret_key(&provider_id);
        let meta_key = jellyfin_meta_key(&provider_id);

        // Save token exclusively in OS credential store (off async worker).
        let s = secrets.clone();
        let sk = secret_key.clone();
        let tok = token;
        tokio::task::spawn_blocking(move || s.set(&sk, &tok))
            .await
            .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
            .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't save Jellyfin token in credential store: {e}")))?;

        // Save non-secret user_id locally only (never synced).
        self.db(move |st| st.set_pref(&meta_key, &JellyfinMeta { user_id }, false)).await?;

        let arc: Arc<dyn MediaProvider> = Arc::new(p);
        self.save_provider(&arc, base_url, true).await
    }

    /// Write a loaded add-on to the database and make it live. `default_enabled` is what the result says if the add-on
    /// can't be found in the list afterwards.
    async fn save_provider(&self, p: &Arc<dyn MediaProvider>, manifest_url: String, default_enabled: bool) -> AppResult<ProviderInfo> {
        let m = p.manifest().clone();
        let (id, proto, json, mu) =
            (m.id.clone(), protocol_name(m.protocol), serde_json::to_string(&m).expect("manifest serializes"), manifest_url.clone());
        self.db(move |s| s.upsert_provider(&id, proto, &mu, &json)).await?;
        self.reload_providers_async().await?;
        self.emit(AppEvent::ProvidersChanged);
        let listed = self.list_providers().into_iter().find(|i| i.manifest.id == m.id);
        let enabled = listed.as_ref().map_or(default_enabled, |i| i.enabled);
        let problem = listed.and_then(|i| i.problem);
        let health = self.requests.health(&m.id);
        let trust = self.trust_for_provider(m.protocol, &manifest_url);
        Ok(ProviderInfo { manifest: m, manifest_url, trust, enabled, health, problem })
    }

    /// Re-fetch an installed provider's manifest. One that couldn't be loaded is loaded again first; if that works,
    /// it is done.
    pub async fn refresh_provider(&self, provider_id: &str) -> AppResult<ProviderInfo> {
        let find = || {
            let found = self.list_providers().into_iter().find(|p| p.manifest.id == provider_id);
            found.ok_or_else(|| AppError::not_found("That add-on isn't installed"))
        };
        let mut existing = find()?;
        if existing.problem.is_some() {
            self.reload_providers_noting_changes().await?;
            existing = find()?;
            match &existing.problem {
                None => return Ok(existing),
                // Only the user can fix a missing sign-in or approval. Anything else may be mended by a new manifest.
                Some(e) if existing.manifest.protocol == ProviderProtocol::Jellyfin || e.code == ErrorCode::LocalNeedsApproval => {
                    return Err(e.clone());
                }
                Some(_) => {}
            }
        }
        // Re-fetching the manifest doubles as a health check, so it is timed like any other request.
        let started = std::time::Instant::now();
        let loaded = if existing.manifest.protocol == ProviderProtocol::Jellyfin {
            let Some(secrets) = self.sync_platform_secrets() else {
                return Err(AppError::invalid("Secure credential storage isn't available in this build"));
            };
            let sk = provider_secret_key(provider_id);
            let token = tokio::task::spawn_blocking(move || secrets.get(&sk))
                .await
                .map_err(|e| AppError::new(ErrorCode::Storage, e.to_string()))?
                .map_err(|e| AppError::new(ErrorCode::Storage, e))?
                .ok_or_else(|| AppError::not_found("Jellyfin API token is missing; reconnect the server"))?;
            let device_id = self.db(|s| s.device_id()).await?;
            match authenticate_with_api_key(&self.http, &existing.manifest_url, &token, &device_id).await {
                Ok(auth) => {
                    let base_url = auth.base_url.to_string();
                    let user_id = auth.user_id.clone();
                    let meta_key = jellyfin_meta_key(provider_id);
                    let _ = self.db(move |st| st.set_pref(&meta_key, &JellyfinMeta { user_id }, false)).await;
                    JellyfinProvider::connect(self.http.clone(), auth, &device_id)
                        .await
                        .map(|p| (Arc::new(p) as Arc<dyn MediaProvider>, base_url))
                        .map_err(AppError::from)
                }
                Err(e) => Err(AppError::from(e)),
            }
        } else {
            self.load_provider(&existing.manifest_url).await
        };
        self.requests.record(
            provider_id,
            "manifest",
            started.elapsed().as_millis() as u64,
            loaded.as_ref().err().map(|e| e.message.clone()),
        );
        let (p, manifest_url) = loaded?;
        // Checked before anything is saved: an add-on that now answers with another id would otherwise be added as a
        // second add-on by the very request that is refused.
        if p.provider_id() != provider_id {
            return Err(AppError::new(ErrorCode::Provider, "The add-on now reports a different id; remove it and install it again"));
        }
        let info = self.save_provider(&p, manifest_url, existing.enabled).await?;
        // A refresh is not a new install: only a changed link is one.
        if info.manifest_url != existing.manifest_url && info.manifest.protocol != ProviderProtocol::Jellyfin {
            self.record_vault_change(&existing.manifest_url, None).await;
            self.record_vault_change(&info.manifest_url, Some(info.enabled)).await;
        }
        Ok(info)
    }

    pub async fn remove_provider(&self, provider_id: &str) -> AppResult<()> {
        let url = self
            .list_providers()
            .into_iter()
            .find(|p| p.manifest.id == provider_id && p.manifest.protocol != ProviderProtocol::Jellyfin)
            .map(|p| p.manifest_url);
        self.remove_provider_unrecorded(provider_id).await?;
        if let Some(url) = url {
            self.record_vault_change(&url, None).await;
        }
        Ok(())
    }

    pub(crate) async fn remove_provider_unrecorded(&self, provider_id: &str) -> AppResult<()> {
        let id = provider_id.to_owned();
        let meta_key = jellyfin_meta_key(provider_id);
        self.db(move |s| {
            let _ = s.delete_pref(&meta_key);
            s.remove_provider(&id)
        })
        .await?;
        if let Some(secrets) = self.sync_platform_secrets() {
            let sk = provider_secret_key(provider_id);
            let _ = tokio::task::spawn_blocking(move || secrets.delete(&sk)).await;
        }
        self.requests.clear_provider(provider_id);
        self.reload_providers_async().await?;
        self.emit(AppEvent::ProvidersChanged);
        Ok(())
    }

    pub async fn set_provider_enabled(&self, provider_id: &str, enabled: bool) -> AppResult<()> {
        self.set_provider_enabled_unrecorded(provider_id, enabled).await?;
        if let Some(p) = self.list_providers().into_iter().find(|p| p.manifest.id == provider_id)
            && p.manifest.protocol != ProviderProtocol::Jellyfin
        {
            self.record_vault_change(&p.manifest_url, Some(enabled)).await;
        }
        Ok(())
    }

    pub(crate) async fn set_provider_enabled_unrecorded(&self, provider_id: &str, enabled: bool) -> AppResult<()> {
        let id = provider_id.to_owned();
        if !self.db(move |s| s.set_provider_enabled(&id, enabled)).await? {
            return Err(AppError::not_found("That add-on isn't installed"));
        }
        self.reload_providers_async().await?;
        self.emit(AppEvent::ProvidersChanged);
        Ok(())
    }

    pub async fn move_provider(&self, provider_id: &str, up: bool) -> AppResult<()> {
        let id = provider_id.to_owned();
        self.db(move |s| s.move_provider(&id, up)).await?;
        self.reload_providers_async().await?;
        self.emit(AppEvent::ProvidersChanged);
        self.push_vault_if_enabled().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_says_how_an_addon_is_reached() {
        use nimbus_security::NetworkPolicy;
        let (policy, bad) = NetworkPolicy::from_strings(&["192.168.1.5:7000", "nas.example"]);
        assert!(bad.is_empty());
        let trust = |url: &str| trust_of(url, &policy);
        assert_eq!(trust("https://addon.example/manifest.json"), ProviderTrust::Encrypted);
        assert_eq!(trust("http://addon.example/manifest.json"), ProviderTrust::Unencrypted);
        assert_eq!(trust("http://192.168.1.5:7000/manifest.json"), ProviderTrust::Local);
        assert_eq!(trust("http://127.0.0.1:7000/manifest.json"), ProviderTrust::Local);
        assert_eq!(trust("http://nas.example/manifest.json"), ProviderTrust::Local, "approved by name");
        assert_eq!(trust("not a url"), ProviderTrust::Unencrypted);
    }

    #[tokio::test]
    async fn a_sign_in_is_not_sent_unencrypted_over_the_internet_without_asking() {
        let core = crate::profiles::tests::core().await;
        // A name that never exists, so nothing is sent anywhere.
        let creds = |url: &str, allow_unencrypted| JellyfinCredentials {
            server_url: url.into(),
            api_key: None,
            username: Some("alice".into()),
            password: Some("secret".into()),
            allow_unencrypted,
        };
        let code = async |url: &str, allow| core.provider_test_jellyfin(creds(url, allow)).await.unwrap_err().code;
        assert_eq!(code("http://jellyfin.invalid:8096", false).await, ErrorCode::NotEncrypted);
        assert_eq!(code("jellyfin.invalid", false).await, ErrorCode::NotEncrypted, "without a scheme it is http");
        // Agreed to, encrypted, or at home: on to the sign-in (which can't work here).
        assert_eq!(code("http://jellyfin.invalid:8096", true).await, ErrorCode::Network);
        assert_eq!(code("https://jellyfin.invalid", false).await, ErrorCode::Network);
        assert_eq!(code("http://192.168.1.50:8096", false).await, ErrorCode::LocalNeedsApproval);
    }

    #[test]
    fn input_normalization() {
        assert_eq!(normalize_input(" stremio://a.b/manifest.json ").unwrap(), "https://a.b/manifest.json");
        assert_eq!(normalize_input("a.b/x").unwrap(), "https://a.b/x");
        // The scheme is case-insensitive, and an add-on on this machine can't be https.
        assert_eq!(normalize_input("Stremio://a.b/manifest.json").unwrap(), "https://a.b/manifest.json");
        assert_eq!(normalize_input("stremio://127.0.0.1:7000/manifest.json").unwrap(), "http://127.0.0.1:7000/manifest.json");
        assert_eq!(normalize_input("stremio://localhost/manifest.json").unwrap(), "http://localhost/manifest.json");
        assert_eq!(
            normalize_input("stremio://localhost.example.com/manifest.json").unwrap(),
            "https://localhost.example.com/manifest.json"
        );
        assert_eq!(normalize_input("http://127.0.0.1:7878/stremio/manifest.json").unwrap(), "http://127.0.0.1:7878/stremio/manifest.json");
        assert!(normalize_input("  ").is_err());
    }

    /// A core with the fixture Stremio add-on installed, and that add-on's host and id.
    async fn core_with_local_addon() -> (Arc<AppCore>, String, String) {
        let addr = nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()).await.unwrap();
        let core = crate::profiles::tests::core().await;
        core.approve_host(&addr.to_string()).await.unwrap();
        let id = core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap().manifest.id;
        (core, addr.to_string(), id)
    }

    #[tokio::test]
    async fn an_addon_whose_address_is_no_longer_allowed_stays_listed_until_it_is_allowed_again() {
        let (core, host, id) = core_with_local_addon().await;
        let mut events = core.subscribe();
        core.set_approved_hosts(vec![]).await.unwrap();
        let listed = core.list_providers();
        assert_eq!(listed.len(), 1);
        let problem = listed[0].problem.as_ref().expect("a reason");
        assert_eq!((problem.code, problem.host.as_deref()), (ErrorCode::LocalNeedsApproval, Some(host.as_str())));
        assert!(core.enabled_providers().is_empty(), "it is never asked for anything");
        assert!(core.addons_backup().contains(&host), "a backup still has it");
        assert!(std::iter::from_fn(|| events.try_recv().ok()).any(|e| matches!(e, AppEvent::ProvidersChanged)));
        assert_eq!(core.refresh_provider(&id).await.unwrap_err().code, ErrorCode::LocalNeedsApproval);

        core.approve_host(&host).await.unwrap();
        assert!(core.list_providers()[0].problem.is_none(), "no restart needed");
        assert_eq!(core.enabled_providers().len(), 1);
        // Allowing something unrelated doesn't make every screen reload.
        while events.try_recv().is_ok() {}
        core.approve_host("192.168.77.77:1").await.unwrap();
        assert!(!std::iter::from_fn(|| events.try_recv().ok()).any(|e| matches!(e, AppEvent::ProvidersChanged)));
    }

    #[tokio::test]
    async fn an_addon_that_can_not_be_loaded_can_be_removed() {
        let (core, _, id) = core_with_local_addon().await;
        core.set_approved_hosts(vec![]).await.unwrap();
        core.remove_provider(&id).await.unwrap();
        assert!(core.list_providers().is_empty());
        assert!(core.db(|s| s.providers()).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_unreadable_saved_manifest_is_listed_and_fetched_again() {
        let (core, host, id) = core_with_local_addon().await;
        let (row_id, url) = (id.clone(), format!("http://{host}/stremio/manifest.json"));
        core.db(move |s| s.upsert_provider(&row_id, "stremio", &url, "{damaged")).await.unwrap();
        core.reload_providers().unwrap();
        let listed = core.list_providers();
        assert_eq!((listed[0].manifest.id.as_str(), listed[0].manifest.name.as_str()), (id.as_str(), "127.0.0.1"));
        assert_eq!(listed[0].problem.as_ref().unwrap().code, ErrorCode::Storage);
        assert!(core.refresh_provider(&id).await.unwrap().problem.is_none());
        assert_eq!(core.enabled_providers().len(), 1);
    }

    #[tokio::test]
    async fn jellyfin_token_lives_exclusively_in_secret_store_and_is_purged_on_remove() {
        use crate::SecretStore;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else { break };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    let req = String::from_utf8_lossy(&buf[..n]);
                    let first = req.lines().next().unwrap_or("");
                    let body = if first.starts_with("GET /System/Info ") {
                        r#"{"Id":"srv-iso","ServerName":"MyJelly","Version":"10.9.11"}"#
                    } else if first.starts_with("GET /Users/Me ") {
                        r#"{"Id":"u1","Name":"Alice"}"#
                    } else if first.starts_with("GET /Users/u1/Views ") {
                        r#"{"Items":[{"Id":"mov","Name":"Movies","CollectionType":"movies"}],"TotalRecordCount":1}"#
                    } else if first.contains("AnyProviderIdEquals=") && first.contains("Imdb.tt0133093") {
                        r#"{"Items":[{"Id":"jf-m1","Name":"The Matrix","Type":"Movie","ProviderIds":{"Imdb":"tt0133093","Tmdb":"603"},"MediaSources":[{"Id":"ms1","Container":"mkv","Size":10737418240,"MediaStreams":[{"Index":0,"Type":"Video","Codec":"hevc","Width":1920,"Height":1080},{"Index":1,"Type":"Subtitle","Codec":"subrip","Language":"eng","IsExternal":true,"IsTextSubtitleStream":true},{"Index":2,"Type":"Subtitle","Codec":"subrip","Language":"fra","IsExternal":true,"IsTextSubtitleStream":true,"DeliveryUrl":"https://thirdparty.example/sub.srt"}]}]}],"TotalRecordCount":1}"#
                    } else if first.starts_with("GET /Videos/jf-m1/stream") {
                        if req.contains("Token=\"super-secret-jellyfin-api-token-99999\"") {
                            let _ = socket.write_all(b"HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\nContent-Length: 4\r\nConnection: close\r\n\r\nDATA").await;
                        } else {
                            let _ = socket.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        }
                        return;
                    } else if first.starts_with("GET /Videos/jf-m1/ms1/Subtitles/1/0/Stream.srt") {
                        if req.contains("Token=\"super-secret-jellyfin-api-token-99999\"") {
                            let _ = socket
                                .write_all(
                                    b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 6\r\nConnection: close\r\n\r\nSUBSRT",
                                )
                                .await;
                        } else {
                            let _ = socket.write_all(b"HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
                        }
                        return;
                    } else {
                        let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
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

        let secrets = Arc::new(crate::MemorySecrets::default());
        let core = crate::profiles::tests::core().await;
        core.configure_sync(crate::SyncPlatform { device_name: "Test".into(), platform: "test".into(), secrets: secrets.clone() })
            .await
            .unwrap();

        let url = format!("http://{addr}");
        let secret_token = "super-secret-jellyfin-api-token-99999";

        // Unapproved LAN server fails with LocalNeedsApproval.
        let err = core
            .provider_add_jellyfin(JellyfinCredentials {
                server_url: url.clone(),
                api_key: Some(secret_token.into()),
                username: None,
                password: None,
                allow_unencrypted: false,
            })
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::LocalNeedsApproval);

        // Approve the host and connect.
        core.approve_host(&addr.to_string()).await.unwrap();
        let info = core
            .provider_add_jellyfin(JellyfinCredentials {
                server_url: url.clone(),
                api_key: Some(secret_token.into()),
                username: None,
                password: None,
                allow_unencrypted: false,
            })
            .await
            .unwrap();
        assert_eq!(info.trust, ProviderTrust::Personal);
        assert_eq!(info.manifest.protocol, ProviderProtocol::Jellyfin);
        assert!(!info.manifest_url.contains(secret_token));

        // Token MUST exist ONLY in SecretStore under `provider.secret.<provider_id>`.
        let sk = provider_secret_key(&info.manifest.id);
        assert_eq!(secrets.get(&sk).unwrap().as_deref(), Some(secret_token));

        // Token MUST NOT appear in SQLite provider_installs, user_preferences, or sync_outbox.
        let rows = core.db(|s| s.providers()).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert!(!rows[0].manifest_url.contains(secret_token));
        assert!(!rows[0].manifest_json.contains(secret_token));
        let outbox = core.db(|s| s.pending_outbox(50)).await.unwrap();
        for op in outbox {
            assert!(!op.payload.to_string().contains(secret_token), "token leaked into outbox: {:?}", op.payload);
        }

        // Cross-ID stream lookup by IMDb ID finds Jellyfin stream and boosts it (+30).
        let view = core
            .streams(nimbus_domain::PlayableRef {
                media_type: nimbus_domain::MediaType::Movie,
                id: nimbus_domain::MediaId::imdb("tt0133093").unwrap(),
                video_id: None,
            })
            .await
            .unwrap();
        assert_eq!(view.streams.len(), 1);
        assert_eq!(view.streams[0].stream.provider_id, info.manifest.id);
        assert!(view.streams[0].reasons.iter().any(|r| r.contains("personal media server (direct play)")), "{:?}", view.streams[0].reasons);
        // IPC StreamsView MUST strip auth headers and never contain the API secret anywhere.
        let view_json = serde_json::to_string(&view).unwrap();
        assert!(!view_json.contains(secret_token), "StreamsView IPC leaked Jellyfin token: {view_json}");
        assert!(view.streams[0].stream.headers.is_empty(), "StreamDescriptor.headers must be stripped in StreamsView");
        assert!(view.streams[0].stream.subtitles.iter().all(|s| s.headers.is_empty()));

        // Approved LAN Jellyfin server still streams and proxies same-origin subtitles normally via headers.
        let played = core.play(&view.streams[0].id, true).await.unwrap();
        assert!(played.now_playing.is_some());

        // Without its token it stays listed, to be connected again; once the token is back, trying again is enough.
        secrets.delete(&sk);
        core.reload_providers().unwrap();
        assert_eq!(core.list_providers()[0].problem.as_ref().unwrap().code, ErrorCode::NotFound);
        assert!(core.enabled_providers().is_empty());
        assert_eq!(core.refresh_provider(&info.manifest.id).await.unwrap_err().code, ErrorCode::NotFound);
        secrets.set(&sk, secret_token).unwrap();
        assert!(core.refresh_provider(&info.manifest.id).await.unwrap().problem.is_none());

        // Removing the provider purges the token from SecretStore.
        core.remove_provider(&info.manifest.id).await.unwrap();
        assert_eq!(secrets.get(&sk).unwrap(), None);
    }
}
