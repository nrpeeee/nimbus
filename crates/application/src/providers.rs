use crate::{AppCore, AppError, AppEvent, AppResult, ErrorCode, Installed, ProviderInfo, ProviderPreview, ProviderTrust};
use nimbus_custom_provider::CustomProvider;
use nimbus_provider_api::{MediaProvider, ProviderError, ProviderManifest, ProviderProtocol};
use nimbus_stremio::StremioProvider;
use std::sync::Arc;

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
    match p {
        ProviderProtocol::Stremio => "stremio",
        ProviderProtocol::NimbusV1 => "nimbusV1",
    }
}

impl AppCore {
    pub(crate) fn reload_providers(&self) -> AppResult<()> {
        let rows = self.store.lock().providers()?;
        let mut list = Vec::new();
        for r in rows {
            let manifest: ProviderManifest = match serde_json::from_str(&r.manifest_json) {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!(provider = %r.provider_id, "stored manifest unreadable: {e}");
                    continue;
                }
            };
            let provider: Result<Arc<dyn MediaProvider>, ProviderError> = match manifest.protocol {
                ProviderProtocol::Stremio => {
                    StremioProvider::from_cached(self.http.clone(), &r.manifest_url, manifest).map(|p| Arc::new(p) as _)
                }
                ProviderProtocol::NimbusV1 => {
                    CustomProvider::from_cached(self.http.clone(), &r.manifest_url, manifest).map(|p| Arc::new(p) as _)
                }
            };
            let provider =
                provider.map(|inner| Arc::new(crate::health::Timed { inner, log: self.requests.clone() }) as Arc<dyn MediaProvider>);
            match provider {
                Ok(provider) => list.push(Installed { provider, manifest_url: r.manifest_url, enabled: r.enabled }),
                // e.g. a local add-on whose approval was later revoked: keep it
                // out of the registry until it's allowed again.
                Err(e) => tracing::warn!(provider = %r.provider_id, "provider not loaded: {e}"),
            }
        }
        {
            let mut p = self.providers.write();
            *p = list;
        }
        Ok(())
    }

    fn trust(&self, manifest_url: &str) -> ProviderTrust {
        trust_of(manifest_url, &self.policy.read().unwrap_or_else(|e| e.into_inner()))
    }

    pub fn list_providers(&self) -> Vec<ProviderInfo> {
        self.providers
            .read()
            .iter()
            .map(|i| ProviderInfo {
                manifest: i.provider.manifest().clone(),
                manifest_url: i.manifest_url.clone(),
                trust: self.trust(&i.manifest_url),
                enabled: i.enabled,
                health: self.requests.health(i.provider.provider_id()),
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
        let already_installed = self.providers.read().iter().any(|i| i.provider.provider_id() == id);
        let trust = self.trust(&manifest_url);
        Ok(ProviderPreview { manifest: p.manifest().clone(), manifest_url, trust, already_installed })
    }

    pub async fn install_provider(&self, url: &str) -> AppResult<ProviderInfo> {
        let (p, manifest_url) = self.load_provider(url).await?;
        self.save_provider(&p, manifest_url, true).await
    }

    /// Write a loaded add-on to the database and make it live. `default_enabled` is what the result says if the add-on
    /// can't be found in the list afterwards.
    async fn save_provider(&self, p: &Arc<dyn MediaProvider>, manifest_url: String, default_enabled: bool) -> AppResult<ProviderInfo> {
        let m = p.manifest().clone();
        let (id, proto, json, mu) =
            (m.id.clone(), protocol_name(m.protocol), serde_json::to_string(&m).expect("manifest serializes"), manifest_url.clone());
        self.db(move |s| s.upsert_provider(&id, proto, &mu, &json)).await?;
        self.reload_providers()?;
        self.emit(AppEvent::ProvidersChanged);
        self.push_vault_if_enabled().await;
        let enabled = self.list_providers().iter().find(|i| i.manifest.id == m.id).map(|i| i.enabled).unwrap_or(default_enabled);
        let health = self.requests.health(&m.id);
        let trust = self.trust(&manifest_url);
        Ok(ProviderInfo { manifest: m, manifest_url, trust, enabled, health })
    }

    /// Re-fetch an installed provider's manifest.
    pub async fn refresh_provider(&self, provider_id: &str) -> AppResult<ProviderInfo> {
        let existing = self
            .list_providers()
            .into_iter()
            .find(|p| p.manifest.id == provider_id)
            .ok_or_else(|| AppError::not_found("That add-on isn't installed"))?;
        // Re-fetching the manifest doubles as a health check, so it is timed like any other request.
        let started = std::time::Instant::now();
        let loaded = self.load_provider(&existing.manifest_url).await;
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
        self.save_provider(&p, manifest_url, existing.enabled).await
    }

    pub async fn remove_provider(&self, provider_id: &str) -> AppResult<()> {
        let id = provider_id.to_owned();
        self.db(move |s| s.remove_provider(&id)).await?;
        self.requests.clear_provider(provider_id);
        self.reload_providers()?;
        self.emit(AppEvent::ProvidersChanged);
        self.push_vault_if_enabled().await;
        Ok(())
    }

    pub async fn set_provider_enabled(&self, provider_id: &str, enabled: bool) -> AppResult<()> {
        let id = provider_id.to_owned();
        if !self.db(move |s| s.set_provider_enabled(&id, enabled)).await? {
            return Err(AppError::not_found("That add-on isn't installed"));
        }
        self.reload_providers()?;
        self.emit(AppEvent::ProvidersChanged);
        self.push_vault_if_enabled().await;
        Ok(())
    }

    pub async fn move_provider(&self, provider_id: &str, up: bool) -> AppResult<()> {
        let id = provider_id.to_owned();
        self.db(move |s| s.move_provider(&id, up)).await?;
        self.reload_providers()?;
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
}
