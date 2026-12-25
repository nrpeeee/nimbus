//! How add-ons are behaving: every request the app makes to one is timed and
//! remembered (in memory only, never sent anywhere), so the add-ons screen can
//! show which ones are slow or failing and the diagnostic report can list what
//! went wrong. Error text is redacted before it is stored, because the
//! messages can contain add-on URLs, and those can carry tokens.

use nimbus_domain::{MediaDetails, MediaId, MediaType, PlayableRef, StreamDescriptor, SubtitleDescriptor};
use nimbus_provider_api::{CatalogPage, CatalogRequest, MediaProvider, ProviderError, ProviderManifest};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::Instant;

/// Records kept in total; the oldest are dropped first.
const KEEP: usize = 400;
/// How many of an add-on's latest requests its health summary covers.
const WINDOW: usize = 30;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestRecord {
    pub provider_id: String,
    /// `catalog`, `meta`, `streams` or `subtitles`.
    pub kind: &'static str,
    pub ms: u64,
    /// `None` when the request succeeded.
    pub error: Option<String>,
    pub at: String,
}

/// A summary of an add-on's recent requests.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderHealth {
    pub requests: u32,
    pub failures: u32,
    pub average_ms: Option<u64>,
    pub slowest_ms: Option<u64>,
    pub last_ms: Option<u64>,
    pub last_error: Option<String>,
    pub last_at: Option<String>,
}

#[derive(Default)]
pub struct RequestLog {
    records: Mutex<VecDeque<RequestRecord>>,
}

impl RequestLog {
    pub fn record(&self, provider_id: &str, kind: &'static str, ms: u64, error: Option<String>) {
        let error = error.map(|e| {
            // A failure with no text still shows as one.
            let e = e.trim();
            let mut e = if e.is_empty() { "Unknown error".to_owned() } else { crate::diagnostics::redact(e) };
            if e.chars().count() > 200 {
                e = e.chars().take(200).collect::<String>() + "…";
            }
            e
        });
        let rec = RequestRecord { provider_id: provider_id.to_owned(), kind, ms, error, at: chrono::Utc::now().to_rfc3339() };
        {
            let mut q = self.records.lock();
            if q.len() >= KEEP {
                q.pop_front();
            }
            q.push_back(rec);
        }
    }

    /// Forget an add-on's requests (it was removed): a reinstall starts with a clean record.
    pub fn clear_provider(&self, provider_id: &str) {
        self.records.lock().retain(|r| r.provider_id != provider_id);
    }

    /// Newest first.
    pub fn recent(&self, limit: usize) -> Vec<RequestRecord> {
        self.records.lock().iter().rev().take(limit).cloned().collect()
    }

    pub fn health(&self, provider_id: &str) -> ProviderHealth {
        let q = self.records.lock();
        let mine: Vec<&RequestRecord> = q.iter().rev().filter(|r| r.provider_id == provider_id).take(WINDOW).collect();
        let Some(last) = mine.first() else { return ProviderHealth::default() };
        let total: u64 = mine.iter().fold(0u64, |acc, r| acc.saturating_add(r.ms));
        ProviderHealth {
            requests: mine.len() as u32,
            failures: mine.iter().filter(|r| r.error.is_some()).count() as u32,
            average_ms: Some(total / mine.len() as u64),
            slowest_ms: mine.iter().map(|r| r.ms).max(),
            last_ms: Some(last.ms),
            last_error: mine.iter().find_map(|r| r.error.clone()),
            last_at: Some(last.at.clone()),
        }
    }
}

/// Wraps a provider so each request is timed and logged.
pub(crate) struct Timed {
    pub inner: Arc<dyn MediaProvider>,
    pub log: Arc<RequestLog>,
}

impl Timed {
    fn note<T>(&self, kind: &'static str, started: Instant, r: &Result<T, ProviderError>) {
        self.log.record(self.inner.provider_id(), kind, started.elapsed().as_millis() as u64, r.as_ref().err().map(|e| e.to_string()));
    }
}

#[async_trait::async_trait]
impl MediaProvider for Timed {
    fn manifest(&self) -> &ProviderManifest {
        self.inner.manifest()
    }

    async fn get_catalog(&self, request: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
        let t = Instant::now();
        let r = self.inner.get_catalog(request).await;
        self.note("catalog", t, &r);
        r
    }

    async fn get_metadata(&self, media_type: MediaType, id: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
        let t = Instant::now();
        let r = self.inner.get_metadata(media_type, id).await;
        self.note("meta", t, &r);
        r
    }

    async fn get_streams(&self, target: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
        let t = Instant::now();
        let r = self.inner.get_streams(target).await;
        self.note("streams", t, &r);
        r
    }

    async fn get_streams_with_ids(
        &self,
        target: &PlayableRef,
        alternate_ids: &[MediaId],
    ) -> Result<Vec<StreamDescriptor>, ProviderError> {
        let t = Instant::now();
        let r = self.inner.get_streams_with_ids(target, alternate_ids).await;
        self.note("streams", t, &r);
        r
    }

    async fn get_subtitles(&self, target: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
        let t = Instant::now();
        let r = self.inner.get_subtitles(target).await;
        self.note("subtitles", t, &r);
        r
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn health_summarizes_recent_requests_and_hides_secrets() {
        let log = RequestLog::default();
        assert_eq!(log.health("a"), ProviderHealth::default());
        log.record("a", "streams", 100, None);
        log.record(
            "a",
            "streams",
            300,
            Some("GET https://addon.example/eyJ0b2tlbiI6InNlY3JldC1hcGkta2V5In0/stream.json?api_key=abc123 failed".into()),
        );
        log.record("b", "catalog", 50, None);
        let h = log.health("a");
        assert_eq!((h.requests, h.failures, h.average_ms, h.slowest_ms, h.last_ms), (2, 1, Some(200), Some(300), Some(300)));
        let err = h.last_error.unwrap();
        assert!(!err.contains("abc123") && !err.contains("eyJ0b2tlbi"), "{err}");
        assert_eq!(log.health("b").requests, 1);
        assert_eq!(log.recent(2).len(), 2);
        assert_eq!(log.recent(2)[0].provider_id, "b", "newest first");
        // A failure with no text still has one; removing an add-on forgets its records.
        log.record("c", "meta", 5, Some("  ".into()));
        assert_eq!(log.health("c").last_error.as_deref(), Some("Unknown error"));
        log.clear_provider("a");
        assert_eq!(log.health("a"), ProviderHealth::default());
        assert_eq!(log.health("b").requests, 1);
    }

    #[test]
    fn the_log_is_bounded() {
        let log = RequestLog::default();
        for i in 0..(KEEP + 50) {
            log.record("a", "meta", i as u64, None);
        }
        assert_eq!(log.recent(10_000).len(), KEEP);
        assert_eq!(log.health("a").requests as usize, WINDOW);
    }
}
