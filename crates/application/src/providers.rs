use crate::{AppCore, AppError, AppEvent, AppResult, ErrorCode, Installed, ProviderInfo, ProviderPreview};
use nimbus_custom_provider::CustomProvider;
use nimbus_provider_api::{MediaProvider, ProviderError, ProviderManifest, ProviderProtocol};
use nimbus_stremio::StremioProvider;
use std::sync::Arc;

/// Normalise what the user pasted: trim, accept `stremio://` install links,
/// default to https.
pub(crate) fn normalize_input(raw: &str) -> AppResult<String> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(AppError::invalid("Enter an add-on URL"));
    }
    if let Some(rest) = s.strip_prefix("stremio://") {
        return Ok(format!("https://{rest}"));
    }
    if s.contains("://") {
        return Ok(s.to_owned());
    }
    Ok(format!("https://{s}"))
}

fn protocol_name(p: ProviderProtocol) -> &'static str {
    match p {
        ProviderProtocol::Stremio => "stremio",
        ProviderProtocol::NimbusV1 => "nimbusV1",
    }
}

impl AppCore {
    pub(crate) fn reload_providers(&self) -> AppResult<()> {
        let rows = self.store.lock().map_err(|_| AppError::new(ErrorCode::Storage, "lock"))?.providers()?;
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
        if let Ok(mut p) = self.providers.write() {
            *p = list;
        }
        Ok(())
    }

    pub fn list_providers(&self) -> Vec<ProviderInfo> {
        self.providers
            .read()
            .map(|p| {
                p.iter()
                    .map(|i| ProviderInfo {
                        manifest: i.provider.manifest().clone(),
                        manifest_url: i.manifest_url.clone(),
                        enabled: i.enabled,
                        health: self.requests.health(i.provider.provider_id()),
                    })
                    .collect()
            })
            .unwrap_or_default()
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
        let already_installed = self.providers.read().map(|l| l.iter().any(|i| i.provider.provider_id() == id)).unwrap_or(false);
        Ok(ProviderPreview { manifest: p.manifest().clone(), manifest_url, already_installed })
    }

    pub async fn install_provider(&self, url: &str) -> AppResult<ProviderInfo> {
        let (p, manifest_url) = self.load_provider(url).await?;
        let m = p.manifest().clone();
        let (id, proto, json, mu) =
            (m.id.clone(), protocol_name(m.protocol), serde_json::to_string(&m).expect("manifest serializes"), manifest_url.clone());
        self.db(move |s| s.upsert_provider(&id, proto, &mu, &json)).await?;
        self.reload_providers()?;
        self.emit(AppEvent::ProvidersChanged);
        let enabled = self.list_providers().iter().find(|i| i.manifest.id == m.id).map(|i| i.enabled).unwrap_or(true);
        let health = self.requests.health(&m.id);
        Ok(ProviderInfo { manifest: m, manifest_url, enabled, health })
    }

    /// Re-fetch an installed provider's manifest.
    pub async fn refresh_provider(&self, provider_id: &str) -> AppResult<ProviderInfo> {
        let url = self
            .list_providers()
            .into_iter()
            .find(|p| p.manifest.id == provider_id)
            .ok_or_else(|| AppError::not_found("That add-on isn't installed"))?
            .manifest_url;
        // Re-fetching the manifest doubles as a health check, so it is timed like any other request.
        let started = std::time::Instant::now();
        let fetched = self.install_provider(&url).await;
        self.requests.record(
            provider_id,
            "manifest",
            started.elapsed().as_millis() as u64,
            fetched.as_ref().err().map(|e| e.message.clone()),
        );
        let info = fetched?;
        if info.manifest.id != provider_id {
            return Err(AppError::new(ErrorCode::Provider, "The add-on now reports a different id; remove it and install it again"));
        }
        Ok(info)
    }

    pub async fn remove_provider(&self, provider_id: &str) -> AppResult<()> {
        let id = provider_id.to_owned();
        self.db(move |s| s.remove_provider(&id)).await?;
        self.reload_providers()?;
        self.emit(AppEvent::ProvidersChanged);
        Ok(())
    }

    pub async fn set_provider_enabled(&self, provider_id: &str, enabled: bool) -> AppResult<()> {
        let id = provider_id.to_owned();
        if !self.db(move |s| s.set_provider_enabled(&id, enabled)).await? {
            return Err(AppError::not_found("That add-on isn't installed"));
        }
        self.reload_providers()?;
        self.emit(AppEvent::ProvidersChanged);
        Ok(())
    }

    pub async fn move_provider(&self, provider_id: &str, up: bool) -> AppResult<()> {
        let id = provider_id.to_owned();
        self.db(move |s| s.move_provider(&id, up)).await?;
        self.reload_providers()?;
        self.emit(AppEvent::ProvidersChanged);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn input_normalisation() {
        assert_eq!(normalize_input(" stremio://a.b/manifest.json ").unwrap(), "https://a.b/manifest.json");
        assert_eq!(normalize_input("a.b/x").unwrap(), "https://a.b/x");
        assert_eq!(normalize_input("http://127.0.0.1:7878/stremio/manifest.json").unwrap(), "http://127.0.0.1:7878/stremio/manifest.json");
        assert!(normalize_input("  ").is_err());
    }
}
