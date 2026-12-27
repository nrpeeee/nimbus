//! Artwork (posters, backdrops, logos) fetched on the UI's behalf, so it goes through the same network policy as
//! every other add-on-supplied URL instead of the web view fetching whatever an add-on points it at.
//!
//! Fetched images are kept in a bounded in-memory LRU cache (capped by both total bytes and entry count) so
//! background prefetching and repeated views avoid re-fetching over the network while staying within memory limits.

use crate::{AppCore, AppError, AppResult, ErrorCode};
use nimbus_security::SafeHttpClient;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

/// Larger than any poster or backdrop; smaller than something an add-on could use to burn memory.
pub(crate) const MAX_ARTWORK_BYTES: usize = 8 * 1024 * 1024;
/// Background prefetch skips oversized single images so one giant asset cannot crowd out dozens of posters.
pub(crate) const PREFETCH_MAX_ARTWORK_BYTES: usize = 2 * 1024 * 1024;
/// Total in-memory artwork budget across prefetched and recently viewed images.
pub(crate) const ARTWORK_CACHE_MAX_BYTES: usize = 32 * 1024 * 1024;
/// Maximum number of cached artwork entries.
pub(crate) const ARTWORK_CACHE_MAX_ENTRIES: usize = 128;
/// Background prefetch stops adding once the cache reaches this share of its budget, so it never evicts
/// images the user is actively viewing.
const PREFETCH_HIGH_WATER_NUM: usize = 4;
const PREFETCH_HIGH_WATER_DEN: usize = 5; // 80%
const ARTWORK_TTL: Duration = Duration::from_secs(30 * 60);
const FAIL_COOLDOWN: Duration = Duration::from_secs(5 * 60);
const MAX_FAILED_URLS: usize = 256;

/// An image the UI may show.
#[derive(Debug, Clone)]
pub struct Artwork {
    pub content_type: String,
    pub bytes: Vec<u8>,
}

#[derive(Clone)]
struct CachedArtwork {
    content_type: String,
    bytes: Arc<[u8]>,
    used: u64,
    expires: Instant,
}

impl CachedArtwork {
    fn to_artwork(&self) -> Artwork {
        Artwork { content_type: self.content_type.clone(), bytes: self.bytes.to_vec() }
    }
}

pub(crate) struct ArtworkCache {
    entries: HashMap<String, CachedArtwork>,
    failed: HashMap<String, Instant>,
    total_bytes: usize,
    max_bytes: usize,
    max_entries: usize,
    tick: u64,
}

impl ArtworkCache {
    pub(crate) fn new(max_bytes: usize, max_entries: usize) -> Self {
        Self {
            entries: HashMap::new(),
            failed: HashMap::new(),
            total_bytes: 0,
            max_bytes: max_bytes.max(1),
            max_entries: max_entries.max(1),
            tick: 0,
        }
    }

    fn next_tick(&mut self) -> u64 {
        self.tick = self.tick.wrapping_add(1);
        self.tick
    }

    fn purge_expired(&mut self, now: Instant) {
        let mut removed_bytes = 0usize;
        self.entries.retain(|_, v| {
            if now < v.expires {
                true
            } else {
                removed_bytes += v.bytes.len();
                false
            }
        });
        self.total_bytes = self.total_bytes.saturating_sub(removed_bytes);
        self.failed.retain(|_, at| now.saturating_duration_since(*at) < FAIL_COOLDOWN);
    }

    pub(crate) fn get(&mut self, url: &str) -> Option<Artwork> {
        let now = Instant::now();
        if self.entries.get(url).is_some_and(|e| now >= e.expires) {
            if let Some(old) = self.entries.remove(url) {
                self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len());
            }
            return None;
        }
        let tick = self.next_tick();
        self.entries.get_mut(url).map(|e| {
            e.used = tick;
            e.to_artwork()
        })
    }

    pub(crate) fn contains_fresh(&self, url: &str) -> bool {
        let now = Instant::now();
        self.entries.get(url).is_some_and(|e| now < e.expires)
    }

    pub(crate) fn recently_failed(&self, url: &str) -> bool {
        let now = Instant::now();
        self.failed.get(url).is_some_and(|at| now.saturating_duration_since(*at) < FAIL_COOLDOWN)
    }

    pub(crate) fn note_failed(&mut self, url: String) {
        let now = Instant::now();
        if self.failed.len() >= MAX_FAILED_URLS {
            self.failed.retain(|_, at| now.saturating_duration_since(*at) < FAIL_COOLDOWN);
            if self.failed.len() >= MAX_FAILED_URLS {
                self.failed.clear();
            }
        }
        self.failed.insert(url, now);
    }

    fn high_water_bytes(&self) -> usize {
        (self.max_bytes * PREFETCH_HIGH_WATER_NUM / PREFETCH_HIGH_WATER_DEN).max(1)
    }

    fn high_water_entries(&self) -> usize {
        (self.max_entries * PREFETCH_HIGH_WATER_NUM / PREFETCH_HIGH_WATER_DEN).max(1)
    }

    /// Whether there is still room below the soft ceiling for background prefetching.
    pub(crate) fn has_prefetch_headroom(&mut self) -> bool {
        self.purge_expired(Instant::now());
        self.total_bytes < self.high_water_bytes() && self.entries.len() < self.high_water_entries()
    }

    /// Insert an image into the cache, evicting LRU entries as needed for foreground requests.
    /// When `background` is true, refuses to exceed the soft ceiling or evict existing entries.
    pub(crate) fn insert(&mut self, url: String, art: &Artwork, background: bool) -> bool {
        let now = Instant::now();
        self.purge_expired(now);
        let size = art.bytes.len();
        if size > self.max_bytes {
            return false;
        }
        if background {
            let existing_size = self.entries.get(&url).map_or(0, |e| e.bytes.len());
            let next_bytes = self.total_bytes.saturating_sub(existing_size) + size;
            let next_entries = if self.entries.contains_key(&url) { self.entries.len() } else { self.entries.len() + 1 };
            if next_bytes > self.high_water_bytes() || next_entries > self.high_water_entries() {
                return false;
            }
        }
        if let Some(old) = self.entries.remove(&url) {
            self.total_bytes = self.total_bytes.saturating_sub(old.bytes.len());
        }
        while (self.total_bytes + size > self.max_bytes || self.entries.len() >= self.max_entries) && !self.entries.is_empty() {
            let Some(oldest_key) = self.entries.iter().min_by_key(|(_, v)| v.used).map(|(k, _)| k.clone()) else {
                break;
            };
            if let Some(evicted) = self.entries.remove(&oldest_key) {
                self.total_bytes = self.total_bytes.saturating_sub(evicted.bytes.len());
            }
        }
        let tick = self.next_tick();
        self.failed.remove(&url);
        self.total_bytes += size;
        self.entries.insert(
            url,
            CachedArtwork {
                content_type: art.content_type.clone(),
                bytes: Arc::from(art.bytes.as_slice()),
                used: tick,
                expires: now + ARTWORK_TTL,
            },
        );
        true
    }

    #[cfg(test)]
    pub(crate) fn stats(&self) -> (usize, usize) {
        (self.entries.len(), self.total_bytes)
    }
}

type InflightArtwork = watch::Receiver<Option<Result<Artwork, AppError>>>;

/// Cleans up the leader's `inflight` entry on normal completion, panic, or future cancellation.
/// Always removes the map entry *before* dropping/notifying `tx` so woken followers and retries
/// never see a dead `watch::Receiver`.
struct InflightGuard<'a> {
    inflight: &'a Mutex<HashMap<String, InflightArtwork>>,
    url: String,
    tx: Option<watch::Sender<Option<AppResult<Artwork>>>>,
}

impl InflightGuard<'_> {
    fn complete(mut self, result: &AppResult<Artwork>) {
        self.inflight.lock().remove(&self.url);
        // Only if another request is waiting for it: the clone copies the whole image.
        if let Some(tx) = self.tx.take()
            && !tx.is_closed()
        {
            let _ = tx.send(Some(result.clone()));
        }
    }
}

impl Drop for InflightGuard<'_> {
    fn drop(&mut self) {
        if let Some(tx) = self.tx.take() {
            self.inflight.lock().remove(&self.url);
            drop(tx);
        }
    }
}

enum InflightSlot<'a> {
    Join(InflightArtwork),
    Leader(InflightGuard<'a>),
}

/// Bounded artwork cache plus in-flight request deduplication, shared between foreground UI fetches and background
/// prefetching.
pub(crate) struct ArtworkStore {
    pub(crate) cache: Mutex<ArtworkCache>,
    inflight: Mutex<HashMap<String, InflightArtwork>>,
}

impl Default for ArtworkStore {
    fn default() -> Self {
        Self::with_limits(ARTWORK_CACHE_MAX_BYTES, ARTWORK_CACHE_MAX_ENTRIES)
    }
}

impl ArtworkStore {
    pub(crate) fn with_limits(max_bytes: usize, max_entries: usize) -> Self {
        Self { cache: Mutex::new(ArtworkCache::new(max_bytes, max_entries)), inflight: Mutex::new(HashMap::new()) }
    }

    pub(crate) async fn fetch(&self, http: &SafeHttpClient, url: &str, max_bytes: usize, background: bool) -> AppResult<Artwork> {
        if let Some(hit) = self.cache.lock().get(url) {
            return Ok(hit);
        }
        if background {
            let mut cache = self.cache.lock();
            if cache.recently_failed(url) || !cache.has_prefetch_headroom() {
                return Err(AppError::new(ErrorCode::Provider, "Artwork prefetch skipped"));
            }
        }

        // Join an in-flight request for the same URL rather than fetching twice.
        let slot = {
            let mut inflight = self.inflight.lock();
            if let Some(rx) = inflight.get(url) {
                InflightSlot::Join(rx.clone())
            } else {
                let (tx, rx) = watch::channel(None);
                inflight.insert(url.to_owned(), rx);
                InflightSlot::Leader(InflightGuard { inflight: &self.inflight, url: url.to_owned(), tx: Some(tx) })
            }
        };

        let guard = match slot {
            InflightSlot::Join(mut rx) => {
                if let Ok(done) = rx.wait_for(Option::is_some).await
                    && let Some(res) = done.as_ref()
                {
                    return res.clone();
                }
                return Err(AppError::new(ErrorCode::Network, "Artwork fetch was cancelled"));
            }
            InflightSlot::Leader(guard) => guard,
        };

        let result = fetch_image_once(http, url, max_bytes).await;
        match &result {
            Ok(art) => {
                self.cache.lock().insert(url.to_owned(), art, background);
            }
            Err(_) if background => {
                self.cache.lock().note_failed(url.to_owned());
            }
            Err(_) => {}
        }
        guard.complete(&result);
        result
    }
}

async fn fetch_image_once(http: &SafeHttpClient, url: &str, max_bytes: usize) -> AppResult<Artwork> {
    let fetched = http.fetch(url, max_bytes).await?;
    let content_type = fetched.content_type.unwrap_or_default().split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    if !content_type.starts_with("image/") {
        return Err(AppError::new(ErrorCode::Provider, "That address didn't return an image"));
    }
    if fetched.bytes.is_empty() {
        return Err(AppError::new(ErrorCode::Provider, "That address returned an empty image"));
    }
    Ok(Artwork { content_type, bytes: fetched.bytes })
}

impl AppCore {
    /// Fetch an artwork URL under the network policy: private, loopback and metadata addresses are refused unless the
    /// user approved that host, every redirect hop and DNS answer is checked, and only image responses are returned.
    /// Served from the bounded in-memory cache when already fetched or prefetched.
    pub async fn fetch_artwork(&self, url: &str) -> AppResult<Artwork> {
        self.artwork.fetch(&self.http, url, MAX_ARTWORK_BYTES, false).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn img(size: usize, byte: u8) -> Artwork {
        Artwork { content_type: "image/png".into(), bytes: vec![byte; size] }
    }

    #[test]
    fn artwork_cache_enforces_byte_and_entry_limits_with_lru() {
        let mut cache = ArtworkCache::new(100, 3);
        assert!(cache.insert("a".into(), &img(40, 1), false));
        assert!(cache.insert("b".into(), &img(40, 2), false));
        // Touch `a` so `b` becomes least recently used.
        assert!(cache.get("a").is_some());
        assert!(cache.insert("c".into(), &img(40, 3), false));
        assert_eq!(cache.stats(), (2, 80));
        assert!(cache.get("b").is_none(), "oldest entry evicted to stay under 100 bytes");
        assert!(cache.get("a").is_some() && cache.get("c").is_some());
    }

    #[test]
    fn background_prefetch_stops_at_high_water_and_never_evicts_foreground_entries() {
        // Max 100 bytes / 10 entries -> high water is 80 bytes / 8 entries.
        let mut cache = ArtworkCache::new(100, 10);
        assert!(cache.insert("user".into(), &img(50, 9), false));
        assert!(cache.insert("bg1".into(), &img(25, 1), true), "75 <= 80 fits under high water");
        assert!(!cache.insert("bg2".into(), &img(20, 2), true), "95 > 80 refused for background prefetch");
        assert!(cache.get("user").is_some(), "foreground item was never evicted");
        assert!(cache.get("bg1").is_some());
        assert!(cache.get("bg2").is_none());
    }

    #[test]
    fn failed_urls_enter_cooldown_for_background_prefetch() {
        let mut cache = ArtworkCache::new(100, 10);
        assert!(!cache.recently_failed("https://img.test/404.jpg"));
        cache.note_failed("https://img.test/404.jpg".into());
        assert!(cache.recently_failed("https://img.test/404.jpg"));
    }

    #[test]
    fn a_finished_fetch_hands_its_result_to_those_still_waiting() {
        let inflight = Mutex::new(HashMap::new());
        let (tx, rx) = watch::channel(None);
        inflight.lock().insert("u".to_owned(), rx.clone());
        let guard = InflightGuard { inflight: &inflight, url: "u".into(), tx: Some(tx) };
        guard.complete(&Ok(Artwork { content_type: "image/png".into(), bytes: vec![1, 2, 3] }));
        assert!(inflight.lock().is_empty());
        let got = rx.borrow().clone().expect("the waiting request has the result").unwrap();
        assert_eq!(got.bytes, [1, 2, 3]);
    }

    #[tokio::test]
    async fn cancelled_fetch_does_not_poison_url_for_subsequent_fetches() {
        use nimbus_security::NetworkPolicy;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;
        use tokio::sync::Notify;

        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let first_connected = Arc::new(Notify::new());
        let release_first = Arc::new(Notify::new());

        let fc = first_connected.clone();
        let rf = release_first.clone();
        let server = tokio::spawn(async move {
            // Request 1: accept and hold open until cancelled so the leader future is dropped mid-flight.
            let (mut s1, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 512];
            let _ = s1.read(&mut buf).await;
            fc.notify_one();
            // Request 2: serve a valid PNG immediately once the client retries.
            let (mut s2, _) = listener.accept().await.unwrap();
            let _ = s2.read(&mut buf).await;
            let body = b"\x89PNG";
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            s2.write_all(resp.as_bytes()).await.unwrap();
            s2.write_all(body).await.unwrap();
            rf.notified().await;
            drop(s1);
        });

        let policy = NetworkPolicy::from_strings(&[addr.to_string()]).0.shared();
        let http = SafeHttpClient::new(policy);
        let store = Arc::new(ArtworkStore::default());
        let url = format!("http://{addr}/poster.png");

        // Start leader fetch and wait until it has registered in `inflight` and hit the server.
        let s_leader = store.clone();
        let h_leader = http.clone();
        let u_leader = url.clone();
        let leader = tokio::spawn(async move { s_leader.fetch(&h_leader, &u_leader, MAX_ARTWORK_BYTES, false).await });
        first_connected.notified().await;
        assert!(store.inflight.lock().contains_key(&url));

        // Join a follower onto the same in-flight URL, then cancel (abort) the leader.
        let s_follower = store.clone();
        let h_follower = http.clone();
        let u_follower = url.clone();
        let follower = tokio::spawn(async move { s_follower.fetch(&h_follower, &u_follower, MAX_ARTWORK_BYTES, false).await });
        tokio::task::yield_now().await;
        leader.abort();
        let _ = leader.await;

        let follower_err = follower.await.unwrap().expect_err("follower must see cancellation error");
        assert_eq!(follower_err.code, ErrorCode::Network);
        assert!(!store.inflight.lock().contains_key(&url), "Drop guard must remove cancelled URL from inflight");

        // Subsequent fetch for the same URL must succeed cleanly instead of returning a poisoned cancellation error.
        let art = store.fetch(&http, &url, MAX_ARTWORK_BYTES, false).await.expect("retry after cancellation must succeed");
        assert_eq!(art.content_type, "image/png");
        assert_eq!(art.bytes, b"\x89PNG");

        release_first.notify_one();
        server.await.unwrap();
    }
}
