//! Quiet background prefetching of metadata and artwork within cache limits.
//!
//! Expands preloading beyond "Up next" so opening featured titles, Continue Watching items, or leading
//! Home catalog items feels instant: metadata is warmed into SQLite + the in-memory `details` LRU, and
//! posters/backdrops/logos/upcoming episode stills are warmed into the bounded `ArtworkStore` without
//! evicting foreground artwork or saturating add-ons.

use crate::artwork::{ArtworkStore, PREFETCH_MAX_ARTWORK_BYTES};
use crate::cache::Lru;
use crate::catalog::{META_TTL_HOURS, first_that_knows};
use crate::{AppCore, HomeView, Installed, ResumeHint};
use chrono::Duration as ChronoDuration;
use nimbus_domain::{MediaDetails, MediaId, MediaSummary, MediaType};
use nimbus_local_store::Store;
use nimbus_provider_api::Resource;
use nimbus_security::SafeHttpClient;
use parking_lot::{Mutex, RwLock};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{Semaphore, watch};

/// Keep background prefetch polite so interactive user actions always have priority.
const MAX_CONCURRENT_PREFETCHES: usize = 2;
/// How many titles Home queues for background metadata prefetch per wave.
const PREFETCH_CONTINUE_LIMIT: usize = 6;
const PREFETCH_ROWS: usize = 3;
const PREFETCH_ROW_ITEMS: usize = 4;
const PREFETCH_HOME_TITLES: usize = 12;
/// Maximum artwork URLs queued per wave (still bounded by `ArtworkCache`'s soft ceiling).
const PREFETCH_ART_PER_WAVE: usize = 20;
const PREFETCH_EPISODE_THUMBS: usize = 4;
/// Don't re-queue the same title or artwork URL for background prefetch within these windows.
const META_COOLDOWN: Duration = Duration::from_secs(30 * 60);
const ART_COOLDOWN: Duration = Duration::from_secs(15 * 60);
const MAX_TRACKED_META: usize = 256;
const MAX_TRACKED_ART: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MetaTarget {
    pub media_type: MediaType,
    pub id: MediaId,
    pub provider_hint: Option<String>,
    /// For a Continue Watching series, the episode currently in progress so its thumbnail is warmed too.
    pub focus_video_id: Option<String>,
}

pub(crate) struct Prefetcher {
    gate: Arc<Semaphore>,
    recent_meta: Mutex<HashMap<String, Instant>>,
    recent_art: Mutex<HashMap<String, Instant>>,
}

impl Default for Prefetcher {
    fn default() -> Self {
        Self {
            gate: Arc::new(Semaphore::new(MAX_CONCURRENT_PREFETCHES)),
            recent_meta: Mutex::new(HashMap::new()),
            recent_art: Mutex::new(HashMap::new()),
        }
    }
}

impl Prefetcher {
    fn claim(map: &Mutex<HashMap<String, Instant>>, key: String, cooldown: Duration, max_entries: usize) -> bool {
        let now = Instant::now();
        let mut g = map.lock();
        if g.get(&key).is_some_and(|at| now.saturating_duration_since(*at) < cooldown) {
            return false;
        }
        if g.len() >= max_entries {
            g.retain(|_, at| now.saturating_duration_since(*at) < cooldown);
            if g.len() >= max_entries {
                g.clear();
            }
        }
        g.insert(key, now);
        true
    }

    fn claim_meta(&self, key: String) -> bool {
        Self::claim(&self.recent_meta, key, META_COOLDOWN, MAX_TRACKED_META)
    }

    fn claim_art(&self, url: String) -> bool {
        Self::claim(&self.recent_art, url, ART_COOLDOWN, MAX_TRACKED_ART)
    }
}

/// Choose a small, deduplicated set of titles and summary posters from Home to prefetch quietly:
/// Continue Watching first, then the leading items of the first few visible rows.
pub(crate) fn select_home_targets(view: &HomeView) -> (Vec<MetaTarget>, Vec<String>) {
    let mut titles = Vec::new();
    let mut seen_titles = HashSet::new();
    let mut artwork = Vec::new();
    let mut seen_art = HashSet::new();

    let mut push_art = |url: Option<&str>| {
        if artwork.len() < PREFETCH_ART_PER_WAVE
            && let Some(u) = url.filter(|u| !u.is_empty())
            && seen_art.insert(u.to_owned())
        {
            artwork.push(u.to_owned());
        }
    };

    let mut push_title = |s: &MediaSummary, focus_video_id: Option<String>| {
        push_art(s.poster.as_deref());
        if titles.len() < PREFETCH_HOME_TITLES && seen_titles.insert((s.media_type, s.id.clone())) {
            titles.push(MetaTarget {
                media_type: s.media_type,
                id: s.id.clone(),
                provider_hint: (!s.provider_id.is_empty()).then(|| s.provider_id.clone()),
                focus_video_id,
            });
        }
    };

    for entry in view.continue_watching.iter().take(PREFETCH_CONTINUE_LIMIT) {
        let vid = (!entry.progress.key.video_id.is_empty()).then(|| entry.progress.key.video_id.clone());
        push_title(&entry.summary, vid);
    }

    for row in view.rows.iter().filter(|r| !r.hidden).take(PREFETCH_ROWS) {
        for item in row.items.iter().take(PREFETCH_ROW_ITEMS) {
            push_title(item, None);
        }
    }

    (titles, artwork)
}

/// Choose artwork URLs worth warming for an open (or prefetched) title: backdrop, logo, poster, and
/// a handful of upcoming episode thumbnails starting from the resume point.
pub(crate) fn select_details_artwork(details: &MediaDetails, focus_video_id: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |url: Option<&str>| {
        if let Some(u) = url.filter(|u| !u.is_empty())
            && seen.insert(u.to_owned())
        {
            out.push(u.to_owned());
        }
    };

    push(details.background.as_deref());
    push(details.logo.as_deref());
    push(details.poster.as_deref());

    if !details.videos.is_empty() {
        let start = focus_video_id.and_then(|vid| details.videos.iter().position(|v| v.id == vid)).unwrap_or(0);
        for v in details.videos.iter().skip(start).take(PREFETCH_EPISODE_THUMBS) {
            push(v.thumbnail.as_deref());
        }
    }

    out
}

#[derive(Clone)]
struct PrefetchCtx {
    store: Arc<Mutex<Store>>,
    providers: Arc<RwLock<Vec<Installed>>>,
    details: Arc<Mutex<Lru<MediaId, Arc<MediaDetails>>>>,
    http: SafeHttpClient,
    artwork: Arc<ArtworkStore>,
    prefetch: Arc<Prefetcher>,
    online: watch::Receiver<bool>,
}

impl PrefetchCtx {
    fn is_online(&self) -> bool {
        *self.online.borrow()
    }

    async fn warm_artwork(&self, urls: Vec<String>) {
        for url in urls {
            if !self.is_online() || !self.artwork.cache.lock().has_prefetch_headroom() {
                break;
            }
            if self.artwork.cache.lock().contains_fresh(&url) || self.artwork.cache.lock().recently_failed(&url) {
                continue;
            }
            if !self.prefetch.claim_art(url.clone()) {
                continue;
            }
            let Ok(_permit) = self.prefetch.gate.clone().acquire_owned().await else { return };
            if !self.is_online() || !self.artwork.cache.lock().has_prefetch_headroom() {
                break;
            }
            let _ = self.artwork.fetch(&self.http, &url, PREFETCH_MAX_ARTWORK_BYTES, true).await;
        }
    }

    async fn warm_metadata(&self, targets: Vec<MetaTarget>) -> Vec<String> {
        let mut discovered_art = Vec::new();
        for target in targets {
            if !self.is_online() {
                break;
            }
            let cache_key = format!("meta|{}|{}", target.media_type, target.id);
            if !self.prefetch.claim_meta(cache_key.clone()) {
                continue;
            }
            // Already cached in memory? Just collect its artwork without touching SQLite or add-ons.
            if let Some(d) = self.details.lock().get(&target.id).cloned() {
                discovered_art.extend(select_details_artwork(&d, target.focus_video_id.as_deref()));
                continue;
            }
            // Already fresh in SQLite? Load into memory LRU and collect its artwork without network I/O.
            let k = cache_key.clone();
            if let Ok(Some(json)) = AppCore::run_on(self.store.clone(), move |s| s.cache_get(&k)).await
                && let Ok(d) = serde_json::from_str::<MediaDetails>(&json)
            {
                discovered_art.extend(select_details_artwork(&d, target.focus_video_id.as_deref()));
                self.details.lock().insert(d.id.clone(), Arc::new(d));
                continue;
            }

            let Ok(_permit) = self.prefetch.gate.clone().acquire_owned().await else { break };
            if !self.is_online() {
                break;
            }
            let mut providers: Vec<_> = self
                .providers
                .read()
                .iter()
                .filter(|i| i.usable() && i.provider.manifest().has_resource(Resource::Meta))
                .map(|i| i.provider.clone())
                .collect();
            if providers.is_empty() {
                break;
            }
            let hint = target.provider_hint.as_deref();
            providers.sort_by_key(|p| Some(p.provider_id()) != hint);
            let (found, _) = first_that_knows(providers, target.media_type, &target.id).await;
            if let Some(d) = found {
                let json = serde_json::to_string(&d).expect("serializes");
                let k = cache_key.clone();
                let _ = AppCore::run_on(self.store.clone(), move |s| s.cache_put(&k, &json, ChronoDuration::hours(META_TTL_HOURS))).await;
                discovered_art.extend(select_details_artwork(&d, target.focus_video_id.as_deref()));
                self.details.lock().insert(d.id.clone(), Arc::new(d));
            }
        }
        discovered_art
    }
}

impl AppCore {
    fn prefetch_ctx(&self) -> PrefetchCtx {
        PrefetchCtx {
            store: self.store.clone(),
            providers: self.providers.clone(),
            details: self.details.clone(),
            http: self.http.clone(),
            artwork: self.artwork.clone(),
            prefetch: self.prefetch.clone(),
            online: self.online.subscribe(),
        }
    }

    /// Quietly warm metadata and artwork for the leading items of Home (Continue Watching and top rows).
    pub(crate) fn prefetch_home(&self, view: &HomeView) {
        if !*self.online.borrow() {
            return;
        }
        let (titles, summary_art) = select_home_targets(view);
        if titles.is_empty() && summary_art.is_empty() {
            return;
        }
        let ctx = self.prefetch_ctx();
        tokio::spawn(async move {
            ctx.warm_artwork(summary_art).await;
            let detail_art = ctx.warm_metadata(titles).await;
            let capped: Vec<String> = detail_art.into_iter().take(PREFETCH_ART_PER_WAVE).collect();
            ctx.warm_artwork(capped).await;
        });
    }

    /// Quietly warm backdrop, logo, poster and upcoming episode thumbnails when a title is opened.
    pub(crate) fn prefetch_details_artwork(&self, details: &MediaDetails, resume: Option<&ResumeHint>) {
        if !*self.online.borrow() {
            return;
        }
        let urls = select_details_artwork(details, resume.and_then(|r| r.video_id.as_deref()));
        if urls.is_empty() {
            return;
        }
        let ctx = self.prefetch_ctx();
        tokio::spawn(async move {
            ctx.warm_artwork(urls).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CatalogRow;
    use async_trait::async_trait;
    use nimbus_domain::{PlayableRef, PlaybackProgress, PosterShape, ProgressKey, StreamDescriptor, SubtitleDescriptor, Video};
    use nimbus_local_store::WatchEntry;
    use nimbus_provider_api::{
        CatalogDef, CatalogPage, CatalogRequest, MediaProvider, ProviderError, ProviderManifest, ProviderProtocol, ResourceDef,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn summary(id: &str, poster: Option<&str>) -> MediaSummary {
        MediaSummary {
            id: MediaId::new("t", id).unwrap(),
            media_type: MediaType::Movie,
            name: id.into(),
            poster: poster.map(str::to_owned),
            poster_shape: PosterShape::Poster,
            release_info: None,
            rating: None,
            genres: vec![],
            description: None,
            provider_id: "p".into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        }
    }

    #[test]
    fn select_home_targets_prioritizes_continue_watching_skips_hidden_rows_and_caps_volume() {
        let cw = vec![WatchEntry {
            summary: summary("cw1", Some("https://img.test/cw1.jpg")),
            progress: PlaybackProgress {
                key: ProgressKey { media_id: MediaId::new("t", "cw1").unwrap(), video_id: "ep2".into() },
                position_ms: 1000,
                duration_ms: 5000,
                completed: false,
                updated_at: chrono::Utc::now(),
                revision: 1,
            },
            video_title: None,
        }];
        let hidden_row = CatalogRow {
            provider_id: "p".into(),
            provider_name: "P".into(),
            catalog_id: "hid".into(),
            media_type: MediaType::Movie,
            title: "Hidden".into(),
            items: vec![summary("secret", Some("https://img.test/secret.jpg"))],
            error: None,
            stale: false,
            key: "p/movie/hid".into(),
            hidden: true,
        };
        let visible_row = CatalogRow {
            provider_id: "p".into(),
            provider_name: "P".into(),
            catalog_id: "top".into(),
            media_type: MediaType::Movie,
            title: "Top".into(),
            items: (1..=10).map(|i| summary(&format!("m{i}"), Some(&format!("https://img.test/m{i}.jpg")))).collect(),
            error: None,
            stale: false,
            key: "p/movie/top".into(),
            hidden: false,
        };
        let home = HomeView { continue_watching: cw, rows: vec![hidden_row, visible_row] };
        let (titles, art) = select_home_targets(&home);
        assert_eq!(titles.len(), 5, "1 continue watching + first 4 from the visible row");
        assert_eq!(titles[0].id.value(), "cw1");
        assert_eq!(titles[0].focus_video_id.as_deref(), Some("ep2"));
        assert!(!titles.iter().any(|t| t.id.value() == "secret"), "hidden row skipped");
        assert_eq!(art.len(), 5);
    }

    #[test]
    fn select_details_artwork_starts_from_focus_episode_and_deduplicates() {
        let videos: Vec<Video> = (1..=8)
            .map(|n| Video {
                id: format!("ep{n}"),
                title: format!("Ep {n}"),
                season: Some(1),
                episode: Some(n),
                released: None,
                thumbnail: Some(format!("https://img.test/ep{n}.jpg")),
                overview: None,
            })
            .collect();
        let d = MediaDetails {
            id: MediaId::new("t", "s1").unwrap(),
            media_type: MediaType::Series,
            name: "Show".into(),
            poster: Some("https://img.test/poster.jpg".into()),
            poster_shape: PosterShape::Poster,
            background: Some("https://img.test/bg.jpg".into()),
            logo: Some("https://img.test/poster.jpg".into()), // duplicate of poster
            description: None,
            release_info: None,
            runtime: None,
            rating: None,
            genres: vec![],
            cast: vec![],
            directors: vec![],
            videos,
            provider_id: "p".into(),
            alternate_ids: vec![],
        };
        let urls = select_details_artwork(&d, Some("ep3"));
        assert_eq!(
            urls,
            vec![
                "https://img.test/bg.jpg",
                "https://img.test/poster.jpg",
                "https://img.test/ep3.jpg",
                "https://img.test/ep4.jpg",
                "https://img.test/ep5.jpg",
                "https://img.test/ep6.jpg",
            ]
        );
    }

    struct CountingAddon {
        manifest: ProviderManifest,
        poster_url: String,
        bg_url: String,
        meta_calls: Arc<AtomicUsize>,
    }

    #[async_trait]
    impl MediaProvider for CountingAddon {
        fn manifest(&self) -> &ProviderManifest {
            &self.manifest
        }
        async fn get_catalog(&self, _: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
            Ok(CatalogPage { items: vec![summary("1", Some(&self.poster_url))], has_more: false })
        }
        async fn get_metadata(&self, _: MediaType, id: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
            self.meta_calls.fetch_add(1, Ordering::SeqCst);
            Ok(Some(MediaDetails {
                id: id.clone(),
                media_type: MediaType::Movie,
                name: "Prefetched Movie".into(),
                poster: Some(self.poster_url.clone()),
                poster_shape: PosterShape::Poster,
                background: Some(self.bg_url.clone()),
                logo: None,
                description: Some("Warm from background".into()),
                release_info: Some("2026".into()),
                runtime: None,
                rating: None,
                genres: vec![],
                cast: vec![],
                directors: vec![],
                videos: vec![],
                provider_id: self.manifest.id.clone(),
                alternate_ids: vec![],
            }))
        }
        async fn get_streams(&self, _: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
            Ok(vec![])
        }
        async fn get_subtitles(&self, _: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
            Ok(vec![])
        }
    }

    async fn spawn_image_server() -> (std::net::SocketAddr, Arc<AtomicUsize>) {
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let body = [0x89u8, b'P', b'N', b'G', 1, 2, 3, 4];
            while let Ok((mut sock, _)) = listener.accept().await {
                let h = h.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 1024];
                    let _ = sock.read(&mut buf).await;
                    h.fetch_add(1, Ordering::SeqCst);
                    let header = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: image/png\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = sock.write_all(header.as_bytes()).await;
                    let _ = sock.write_all(&body).await;
                    let _ = sock.shutdown().await;
                });
            }
        });
        (addr, hits)
    }

    fn install_counting(core: &AppCore, poster_url: String, bg_url: String, meta_calls: Arc<AtomicUsize>) {
        let manifest = ProviderManifest {
            id: "p".into(),
            version: "1".into(),
            name: "P".into(),
            description: None,
            logo: None,
            protocol: ProviderProtocol::NimbusV1,
            types: vec![MediaType::Movie],
            resources: vec![ResourceDef { resource: Resource::Meta, types: vec![MediaType::Movie], id_prefixes: None }],
            catalogs: vec![CatalogDef {
                id: "top".into(),
                media_type: MediaType::Movie,
                name: "Top".into(),
                supports_search: false,
                search_only: false,
                supports_skip: false,
                genres: vec![],
                genre_required: false,
            }],
            expiring_urls: false,
            requires_auth: false,
        };
        let provider = Arc::new(CountingAddon { manifest, poster_url, bg_url, meta_calls });
        core.providers.write().push(Installed { provider, manifest_url: "p".into(), enabled: true, problem: None });
    }

    #[tokio::test]
    async fn home_quietly_prefetches_metadata_and_artwork_for_instant_cache_hits() {
        let (addr, img_hits) = spawn_image_server().await;
        let core = crate::profiles::tests::core().await;
        core.approve_host(&addr.to_string()).await.unwrap();
        let poster_url = format!("http://{addr}/img/poster.png");
        let bg_url = format!("http://{addr}/img/bg.png");
        let meta_calls = Arc::new(AtomicUsize::new(0));
        install_counting(&core, poster_url.clone(), bg_url.clone(), meta_calls.clone());

        let home = core.home().await.unwrap();
        assert_eq!(home.rows.len(), 1);

        // Wait briefly for the background prefetcher to populate metadata + poster + backdrop.
        for _ in 0..200 {
            if meta_calls.load(Ordering::SeqCst) >= 1 && img_hits.load(Ordering::SeqCst) >= 2 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(meta_calls.load(Ordering::SeqCst), 1, "metadata prefetched once");
        assert_eq!(img_hits.load(Ordering::SeqCst), 2, "poster and backdrop prefetched once each");

        // Now foreground details() and fetch_artwork() hit cache with zero extra requests.
        let view = core.details(MediaType::Movie, &MediaId::new("t", "1").unwrap(), Some("p")).await.unwrap();
        assert_eq!(view.details.name, "Prefetched Movie");
        assert_eq!(meta_calls.load(Ordering::SeqCst), 1, "details served from cache");

        let p = core.fetch_artwork(&poster_url).await.unwrap();
        let b = core.fetch_artwork(&bg_url).await.unwrap();
        assert_eq!(p.content_type, "image/png");
        assert_eq!(b.content_type, "image/png");
        assert_eq!(img_hits.load(Ordering::SeqCst), 2, "artwork served from cache");
    }

    #[tokio::test]
    async fn offline_mode_skips_background_prefetch() {
        let (addr, img_hits) = spawn_image_server().await;
        let core = crate::profiles::tests::core().await;
        core.approve_host(&addr.to_string()).await.unwrap();
        let poster_url = format!("http://{addr}/img/poster.png");
        let bg_url = format!("http://{addr}/img/bg.png");
        let meta_calls = Arc::new(AtomicUsize::new(0));
        install_counting(&core, poster_url, bg_url, meta_calls.clone());

        // Mark offline before triggering prefetch.
        core.network_changed(false);
        let home = core.home().await.unwrap();
        assert_eq!(home.rows.len(), 1);
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(meta_calls.load(Ordering::SeqCst), 0, "no metadata prefetched while offline");
        assert_eq!(img_hits.load(Ordering::SeqCst), 0, "no artwork prefetched while offline");
    }
}
