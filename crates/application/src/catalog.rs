use crate::{
    AppCore, AppError, AppEvent, AppResult, CatalogQuery, CatalogRow, DetailsView, DiscoverCatalog, ErrorCode, HomeView, LibraryView,
    ResumeHint, SearchGroup,
};
use chrono::{DateTime, Duration as ChronoDuration, NaiveDate, Utc};
use futures::future::join_all;
use futures::stream::{FuturesUnordered, StreamExt};
use nimbus_domain::{MediaDetails, MediaId, MediaSummary, MediaType};
use nimbus_provider_api::{CatalogPage, CatalogRequest, MediaProvider, Resource};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::watch;

const PROVIDER_TIMEOUT: Duration = Duration::from_secs(15);
/// How long Home holds saved rows back for one that has nothing saved, and how long a title's preferred add-on has
/// before the others are asked too.
const PATIENCE: Duration = Duration::from_millis(1500);
/// A catalog that just failed isn't asked again by Home for this long.
const FAILED_FOR: Duration = Duration::from_secs(60);
/// The most failures remembered at once.
const MAX_FAILED_CATALOGS: usize = 256;
const CATALOG_TTL_MIN: i64 = 30;
pub(crate) const META_TTL_HOURS: i64 = 6;

pub(crate) async fn timed<T>(fut: impl std::future::Future<Output = Result<T, nimbus_provider_api::ProviderError>>) -> AppResult<T> {
    match tokio::time::timeout(PROVIDER_TIMEOUT, fut).await {
        Ok(r) => r.map_err(AppError::from),
        Err(_) => Err(AppError::new(ErrorCode::Network, "The add-on took too long to respond")),
    }
}

/// `None` until the add-on has answered; the error is its message.
type Fetched = Option<Result<CatalogPage, String>>;

/// The catalogs Home is fetching behind what it already shows.
#[derive(Default)]
pub(crate) struct HomeFetches {
    busy: Mutex<HashMap<String, watch::Receiver<Fetched>>>,
    failed: Mutex<HashMap<String, (Instant, String)>>,
}

impl HomeFetches {
    /// Remember a failure, dropping those too old to matter so that keys of removed add-ons don't pile up.
    fn note_failed(&self, key: String, error: String) {
        let mut failed = self.failed.lock();
        failed.retain(|_, (at, _)| at.elapsed() < FAILED_FOR);
        if failed.len() >= MAX_FAILED_CATALOGS {
            failed.clear();
        }
        failed.insert(key, (Instant::now(), error));
    }
}

/// A Home row's page: `None` when nothing is saved and the add-on hasn't answered in time. The flag means the page is
/// an old copy because the add-on couldn't be reached.
type HomePage = Option<(Result<CatalogPage, String>, bool)>;

/// A catalog page kept from earlier, and whether it is still fresh.
type SavedPage = (CatalogPage, bool);

/// How many titles' details are kept in memory (the next episode and the runtime are read from them when playing).
pub(crate) const REMEMBERED_DETAILS: usize = 200;

fn catalog_key(provider: &str, req: &CatalogRequest) -> String {
    format!("catalog|{}|{}|{}|{}|{}", provider, req.media_type, req.catalog_id, req.genre.as_deref().unwrap_or(""), req.skip)
}

/// Ask the first add-on about a title, and the rest as well once it has said no, failed or taken [`PATIENCE`]. The
/// first that knows it wins, so one dead add-on doesn't hold the page up.
pub(crate) async fn first_that_knows(
    providers: Vec<Arc<dyn MediaProvider>>,
    media_type: MediaType,
    id: &MediaId,
) -> (Option<MediaDetails>, Option<AppError>) {
    let ask = |p: Arc<dyn MediaProvider>| async move { timed(p.get_metadata(media_type, id)).await };
    let mut waiting = providers.into_iter();
    let mut asked = FuturesUnordered::new();
    asked.extend(waiting.next().map(ask));
    let patience = tokio::time::sleep(PATIENCE);
    tokio::pin!(patience);
    let mut last_err = None;
    loop {
        tokio::select! {
            answer = asked.next() => match answer {
                Some(Ok(Some(d))) => return (Some(d), None),
                Some(other) => {
                    last_err = other.err().or(last_err);
                    asked.extend(waiting.by_ref().map(ask));
                }
                None => return (None, last_err),
            },
            () = &mut patience, if waiting.len() > 0 => asked.extend(waiting.by_ref().map(ask)),
        }
    }
}

impl AppCore {
    fn provider(&self, id: &str) -> AppResult<Arc<dyn MediaProvider>> {
        self.enabled_providers()
            .into_iter()
            .find(|p| p.provider_id() == id)
            .ok_or_else(|| AppError::not_found("That add-on isn't installed or is disabled"))
    }

    /// One catalog page, cached; falls back to a stale copy when offline.
    async fn cached_catalog(&self, p: Arc<dyn MediaProvider>, req: CatalogRequest) -> (AppResult<CatalogPage>, bool) {
        let key = catalog_key(p.provider_id(), &req);
        let k = key.clone();
        if let Ok(Some(hit)) = self.db(move |s| s.cache_get(&k)).await
            && let Ok(page) = serde_json::from_str::<CatalogPage>(&hit)
        {
            for item in &page.items {
                self.record_alternate_ids(&item.id, &item.alternate_ids);
            }
            return (Ok(page), false);
        }
        match timed(p.get_catalog(&req)).await {
            Ok(page) => {
                for item in &page.items {
                    self.record_alternate_ids(&item.id, &item.alternate_ids);
                }
                let json = serde_json::to_string(&page).expect("serializes");
                let k = key.clone();
                let _ = self.db(move |s| s.cache_put(&k, &json, ChronoDuration::minutes(CATALOG_TTL_MIN))).await;
                (Ok(page), false)
            }
            Err(e) => {
                let k = key.clone();
                if let Ok(Some(stale)) = self.db(move |s| s.cache_get_stale(&k)).await
                    && let Ok(page) = serde_json::from_str::<CatalogPage>(&stale)
                {
                    return (Ok(page), true);
                }
                (Err(e), false)
            }
        }
    }

    /// The saved copy of a catalog page. Read and parsed on the blocking pool, parsed after letting go of the database.
    async fn saved_catalog(&self, key: &str) -> Option<SavedPage> {
        let (store, key) = (self.store.clone(), key.to_owned());
        let read = tokio::task::spawn_blocking(move || {
            let (json, fresh) = {
                let s = store.lock();
                match s.cache_get(&key).ok()? {
                    Some(json) => (json, true),
                    None => (s.cache_get_stale(&key).ok()??, false),
                }
            };
            Some((serde_json::from_str(&json).ok()?, fresh))
        });
        read.await.ok()?
    }

    /// Fetch a catalog page on its own task (joining one already under way), saving it and telling the screens when
    /// they are showing something else.
    fn fetch_catalog(
        &self,
        p: Arc<dyn MediaProvider>,
        req: CatalogRequest,
        key: String,
        shown: Option<CatalogPage>,
    ) -> watch::Receiver<Fetched> {
        let mut busy = self.home_fetches.busy.lock();
        if let Some(rx) = busy.get(&key) {
            return rx.clone();
        }
        let (tx, rx) = watch::channel(None);
        busy.insert(key.clone(), rx.clone());
        drop(busy);
        let (fetches, store, events) = (self.home_fetches.clone(), self.store.clone(), self.events.clone());
        tokio::spawn(async move {
            let began = Instant::now();
            let result = timed(p.get_catalog(&req)).await.map_err(|e| e.message);
            match &result {
                Ok(page) => {
                    fetches.failed.lock().remove(&key);
                    let json = serde_json::to_string(page).expect("serializes");
                    let k = key.clone();
                    let _ = AppCore::run_on(store, move |s| s.cache_put(&k, &json, ChronoDuration::minutes(CATALOG_TTL_MIN))).await;
                }
                Err(e) => {
                    fetches.note_failed(key.clone(), e.clone());
                }
            }
            // A screen is behind if it showed an older copy that this changes (or can't now be refreshed), or if it
            // gave up waiting.
            let behind = match &shown {
                Some(old) => result.as_ref().map_or(true, |new| serde_json::to_string(new).ok() != serde_json::to_string(old).ok()),
                None => began.elapsed() >= PATIENCE,
            };
            fetches.busy.lock().remove(&key);
            let _ = tx.send(Some(result));
            if behind {
                let _ = events.send(AppEvent::HomeChanged);
            }
        });
        rx
    }

    /// One Home row, given what is `saved` of it (see [`Self::saved_catalog`]).
    async fn home_catalog(
        &self,
        p: Arc<dyn MediaProvider>,
        req: CatalogRequest,
        key: String,
        saved: Option<SavedPage>,
        patience: Option<Duration>,
    ) -> HomePage {
        if let Some((page, true)) = saved {
            return Some((Ok(page), false));
        }
        let failed = self.home_fetches.failed.lock().get(&key).filter(|(at, _)| at.elapsed() < FAILED_FOR).map(|(_, e)| e.clone());
        if let Some((page, _)) = saved {
            if failed.is_none() {
                self.fetch_catalog(p, req, key, Some(page.clone()));
            }
            return Some((Ok(page), failed.is_some()));
        }
        if let Some(e) = failed {
            return Some((Err(e), false));
        }
        let mut rx = self.fetch_catalog(p, req, key, None);
        let answered = async { rx.wait_for(Option::is_some).await.ok().and_then(|r| r.clone()) };
        let result = match patience {
            Some(d) => tokio::time::timeout(d, answered).await.ok()?,
            None => answered.await,
        };
        result.map(|r| (r, false))
    }

    pub async fn home(&self) -> AppResult<HomeView> {
        let mut wanted = Vec::new();
        for p in self.enabled_providers() {
            for c in p.manifest().catalogs.iter().filter(|c| !c.search_only && (!c.genre_required || !c.genres.is_empty())) {
                let req = CatalogRequest {
                    catalog_id: c.id.clone(),
                    media_type: c.media_type,
                    search: None,
                    genre: c.genre_required.then(|| c.genres[0].clone()),
                    skip: 0,
                };
                let key = catalog_key(p.provider_id(), &req);
                wanted.push((p.clone(), c.name.clone(), req, key));
            }
        }
        let settings = self.settings().await?;
        // In the user's order, each row once. Rows the saved order doesn't mention (a new add-on, say) keep their usual
        // order and come after the listed ones.
        let mut wanted: Vec<_> = wanted
            .into_iter()
            .map(|w| {
                let key = format!("{}/{}/{}", w.0.provider_id(), w.2.media_type.as_str(), w.2.catalog_id);
                (key, w)
            })
            .collect();
        let mut seen = HashSet::new();
        wanted.retain(|(key, _)| seen.insert(key.clone()));
        let order = &settings.home_row_order;
        wanted.sort_by_cached_key(|(key, _)| order.iter().position(|k| k == key).unwrap_or(order.len()));
        // With saved rows to show, the others aren't waited for long; with none, there is nothing to show until they
        // answer.
        let saved = join_all(wanted.iter().map(|(_, (.., key))| self.saved_catalog(key))).await;
        let patience = saved.iter().any(Option::is_some).then_some(PATIENCE);
        let hidden_keys = &settings.home_rows_hidden;
        let jobs = wanted.into_iter().zip(saved).map(|((row_key, (p, title, req, key)), saved)| async move {
            let (result, stale) = self.home_catalog(p.clone(), req.clone(), key, saved, patience).await?;
            let m = p.manifest();
            let (items, error) = match result {
                Ok(page) => (page.items, None),
                Err(e) => (vec![], Some(e)),
            };
            Some(CatalogRow {
                provider_id: m.id.clone(),
                provider_name: m.name.clone(),
                catalog_id: req.catalog_id,
                media_type: req.media_type,
                title,
                items,
                error,
                stale,
                hidden: hidden_keys.contains(&row_key),
                key: row_key,
            })
        });
        // The local list doesn't wait for the add-ons' answers.
        let show_continue = settings.home_show_continue;
        let (rows, continue_watching) = tokio::join!(join_all(jobs), async {
            if show_continue { self.pdb(|s| s.continue_watching(20)).await } else { Ok(Vec::new()) }
        });
        let view = HomeView { continue_watching: continue_watching?, rows: rows.into_iter().flatten().collect() };
        self.prefetch_home(&view);
        Ok(view)
    }

    pub fn discover_catalogs(&self) -> Vec<DiscoverCatalog> {
        self.enabled_providers()
            .iter()
            .flat_map(|p| {
                let m = p.manifest();
                m.catalogs
                    .iter()
                    .filter(|c| !c.search_only)
                    .map(|c| DiscoverCatalog { provider_id: m.id.clone(), provider_name: m.name.clone(), catalog: c.clone() })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub async fn catalog_page(&self, q: CatalogQuery) -> AppResult<CatalogPage> {
        let p = self.provider(&q.provider_id)?;
        let req = CatalogRequest {
            catalog_id: q.catalog_id,
            media_type: q.media_type,
            search: None,
            genre: q.genre.filter(|g| !g.is_empty()),
            skip: q.skip,
        };
        self.cached_catalog(p, req).await.0
    }

    pub async fn search(&self, query: &str) -> AppResult<Vec<SearchGroup>> {
        let q = query.trim();
        if q.is_empty() {
            return Ok(vec![]);
        }
        if q.chars().count() > 200 {
            return Err(AppError::invalid("Search is too long"));
        }
        let mut jobs = Vec::new();
        for p in self.enabled_providers() {
            for c in p.manifest().catalogs.iter().filter(|c| c.supports_search) {
                let req =
                    CatalogRequest { catalog_id: c.id.clone(), media_type: c.media_type, search: Some(q.to_owned()), genre: None, skip: 0 };
                let (p, name) = (p.clone(), c.name.clone());
                jobs.push(async move {
                    let r = timed(p.get_catalog(&req)).await;
                    let m = p.manifest();
                    let (items, error) = match r {
                        Ok(page) => (page.items, None),
                        Err(e) => (vec![], Some(e.message)),
                    };
                    SearchGroup {
                        provider_id: m.id.clone(),
                        provider_name: m.name.clone(),
                        catalog_name: name,
                        media_type: req.media_type,
                        items,
                        error,
                    }
                });
            }
        }
        let mut groups = join_all(jobs).await;
        crate::search_dedup::dedup_search_groups(&mut groups);
        for g in &groups {
            for item in &g.items {
                self.record_alternate_ids(&item.id, &item.alternate_ids);
            }
        }
        Ok(groups)
    }

    /// Details from the first provider that knows the title, preferring the one
    /// it was found through. Falls back to cache when every provider fails.
    pub async fn details(&self, media_type: MediaType, id: &MediaId, provider_hint: Option<&str>) -> AppResult<DetailsView> {
        let key = format!("meta|{media_type}|{id}");
        let k = key.clone();
        let cached: Option<MediaDetails> = self.db(move |s| s.cache_get(&k)).await?.and_then(|j| serde_json::from_str(&j).ok());
        let (details, offline) = match cached {
            Some(d) => (d, false),
            None => {
                let mut providers: Vec<_> =
                    self.enabled_providers().into_iter().filter(|p| p.manifest().has_resource(Resource::Meta)).collect();
                providers.sort_by_key(|p| Some(p.provider_id()) != provider_hint);
                let (found, last_err) = first_that_knows(providers, media_type, id).await;
                match found {
                    Some(d) => {
                        let json = serde_json::to_string(&d).expect("serializes");
                        let _ = self.db(move |s| s.cache_put(&key, &json, ChronoDuration::hours(META_TTL_HOURS))).await;
                        (d, false)
                    }
                    None => {
                        let k = key.clone();
                        let stale: Option<MediaDetails> =
                            self.db(move |s| s.cache_get_stale(&k)).await?.and_then(|j| serde_json::from_str(&j).ok());
                        match stale {
                            Some(d) => (d, true),
                            None => {
                                // Last resort: the library snapshot, so saved titles open offline.
                                match self.saved_summary(id).await? {
                                    Some(sum) => (summary_to_details(sum), true),
                                    None => {
                                        return Err(last_err
                                            .unwrap_or_else(|| AppError::not_found("No installed add-on has details for this title")));
                                    }
                                }
                            }
                        }
                    }
                }
            }
        };
        self.record_alternate_ids(&details.id, &details.alternate_ids);
        let details = Arc::new(details);
        self.details.lock().insert(details.id.clone(), details.clone());
        let id2 = details.id.clone();
        let (favorite, progress) = self.pdb(move |s| Ok((s.is_favorite(&id2)?, s.progress_for_media(&id2)?))).await?;
        let resume = resume_hint(&details, &progress, Utc::now());
        if !offline {
            self.prefetch_details_artwork(&details, resume.as_ref());
        }
        Ok(DetailsView { details, favorite, progress, resume, offline })
    }

    pub(crate) async fn summary_for(&self, media_type: MediaType, id: &MediaId) -> AppResult<MediaSummary> {
        let known = self.details.lock().get(id).map(|d| d.summary());
        if let Some(s) = known {
            return Ok(s);
        }
        if let Some(s) = self.saved_summary(id).await? {
            return Ok(s);
        }
        Ok(self.details(media_type, id, None).await?.details.summary())
    }

    /// What a library kept about a title: the profile's own, then the main one.
    async fn saved_summary(&self, id: &MediaId) -> AppResult<Option<MediaSummary>> {
        let id2 = id.clone();
        if let Some(s) = self.pdb(move |s| s.get_media(&id2)).await? {
            return Ok(Some(s));
        }
        let id2 = id.clone();
        self.db(move |s| s.get_media(&id2)).await
    }

    pub async fn set_favorite(&self, media_type: MediaType, id: &MediaId, favorite: bool) -> AppResult<bool> {
        let summary = self.summary_for(media_type, id).await?;
        self.pdb(move |s| s.set_favorite(&summary, favorite)).await?;
        self.emit(AppEvent::LibraryChanged);
        self.sync_poke();
        Ok(favorite)
    }

    pub async fn library(&self) -> AppResult<LibraryView> {
        self.pdb(|s| Ok(LibraryView { favorites: s.favorites()?, continue_watching: s.continue_watching(50)?, history: s.history(200)? }))
            .await
    }

    /// Mark a movie, or one episode of a series, watched or unwatched.
    pub async fn set_watched(&self, media_type: MediaType, id: &MediaId, video_id: Option<String>, watched: bool) -> AppResult<()> {
        let summary = self.summary_for(media_type, id).await?;
        let video_id = video_id.unwrap_or_default();
        self.pdb(move |s| s.set_watched(&summary, &video_id, watched).map(|_| ())).await?;
        self.emit(AppEvent::LibraryChanged);
        self.sync_poke();
        Ok(())
    }

    /// Correct where a title (or one episode) was left, for when the saved position is wrong. Needs an existing
    /// progress record, because the length comes from it; the position is kept within the length.
    pub async fn set_position(&self, media_type: MediaType, id: &MediaId, video_id: Option<String>, position_ms: i64) -> AppResult<()> {
        let summary = self.summary_for(media_type, id).await?;
        let video_id = video_id.unwrap_or_default();
        let watched_percent = self.settings().await.map_or(nimbus_domain::DEFAULT_WATCHED_PERCENT, |s| s.watched_percent);
        let key = nimbus_domain::ProgressKey { media_id: id.clone(), video_id: video_id.clone() };
        let saved = self
            .pdb(move |s| {
                let Some(p) = s.get_progress(&key)? else { return Ok(None) };
                let at = position_ms.clamp(0, p.duration_ms);
                s.save_progress_at(&summary, &video_id, None, at, p.duration_ms, watched_percent).map(Some)
            })
            .await?;
        if saved.is_none() {
            return Err(AppError::not_found("Nothing is saved for this yet, so there is no length to correct against."));
        }
        self.emit(AppEvent::LibraryChanged);
        self.sync_poke();
        Ok(())
    }

    /// Take a title out of the history (all of its episodes, or just `video_id`).
    pub async fn remove_from_history(&self, media_type: MediaType, id: &MediaId, video_id: Option<String>) -> AppResult<()> {
        let summary = self.summary_for(media_type, id).await?;
        self.pdb(move |s| s.clear_history(&summary, video_id.as_deref()).map(|_| ())).await?;
        self.emit(AppEvent::LibraryChanged);
        self.sync_poke();
        Ok(())
    }

    pub async fn hide_from_continue_watching(&self, id: &MediaId) -> AppResult<()> {
        let id = id.clone();
        self.pdb(move |s| s.hide_from_continue_watching(&id)).await?;
        self.emit(AppEvent::LibraryChanged);
        self.sync_poke();
        Ok(())
    }
}

fn summary_to_details(s: MediaSummary) -> MediaDetails {
    MediaDetails {
        id: s.id,
        media_type: s.media_type,
        name: s.name,
        poster: s.poster,
        poster_shape: s.poster_shape,
        background: None,
        logo: None,
        description: s.description,
        release_info: s.release_info,
        runtime: None,
        rating: s.rating,
        genres: s.genres,
        cast: vec![],
        directors: vec![],
        videos: vec![],
        provider_id: s.provider_id,
        alternate_ids: s.alternate_ids,
    }
}

/// The special episodes, which belong to no season.
fn is_special(v: &nimbus_domain::Video) -> bool {
    v.season == Some(0)
}

/// Whether the release date is still to come. With no date, or one that can't be read, it counts as out.
fn is_unaired(v: &nimbus_domain::Video, now: DateTime<Utc>) -> bool {
    let Some(released) = v.released.as_deref().map(str::trim) else { return false };
    match DateTime::parse_from_rfc3339(released) {
        Ok(at) => at > now,
        Err(_) => released.get(..10).and_then(|d| d.parse::<NaiveDate>().ok()).is_some_and(|d| d > now.date_naive()),
    }
}

/// The episode to watch after `video_id`: the next one that is out. Specials lead only to specials, and the seasons
/// only to the seasons.
pub(crate) fn episode_after<'a>(
    videos: &'a [nimbus_domain::Video],
    video_id: &str,
    now: DateTime<Utc>,
) -> Option<&'a nimbus_domain::Video> {
    let i = videos.iter().position(|v| v.id == video_id)?;
    videos[i + 1..].iter().find(|v| is_special(v) == is_special(&videos[i]) && !is_unaired(v, now))
}

/// Movies: resume if started. Series: resume the latest unfinished episode, or
/// move on to the episode after the latest finished one. When the specials are finished, that is the seasons' own.
fn resume_hint(d: &MediaDetails, progress: &[nimbus_domain::PlaybackProgress], now: DateTime<Utc>) -> Option<ResumeHint> {
    let latest = progress.first()?; // sorted newest first
    if d.videos.is_empty() {
        return (!latest.completed && latest.resume_position_ms().is_some()).then(|| ResumeHint {
            video_id: None,
            label: "Resume".into(),
            position_ms: latest.position_ms,
            duration_ms: latest.duration_ms,
        });
    }
    let video_of = |p: &nimbus_domain::PlaybackProgress| d.videos.iter().find(|v| v.id == p.key.video_id);
    let mut latest = latest;
    let mut v = video_of(latest)?;
    if latest.completed && is_special(v) && episode_after(&d.videos, &v.id, now).is_none() {
        (latest, v) = progress.iter().find_map(|p| video_of(p).filter(|v| !is_special(v)).map(|v| (p, v)))?;
    }
    let ep_label = |v: &nimbus_domain::Video| match (v.season, v.episode) {
        (Some(s), Some(e)) => format!("S{s}:E{e}"),
        _ => v.title.clone(),
    };
    if latest.completed {
        let next = episode_after(&d.videos, &v.id, now)?;
        Some(ResumeHint { video_id: Some(next.id.clone()), label: format!("Play {}", ep_label(next)), position_ms: 0, duration_ms: 0 })
    } else {
        // Like a movie: only a real resume point (past the first seconds) is a "Resume"; otherwise start the episode.
        Some(match latest.resume_position_ms() {
            Some(position_ms) => ResumeHint {
                video_id: Some(v.id.clone()),
                label: format!("Resume {}", ep_label(v)),
                position_ms,
                duration_ms: latest.duration_ms,
            },
            None => ResumeHint { video_id: Some(v.id.clone()), label: format!("Play {}", ep_label(v)), position_ms: 0, duration_ms: 0 },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Installed;
    use async_trait::async_trait;
    use nimbus_domain::{PlayableRef, StreamDescriptor, SubtitleDescriptor};
    use nimbus_provider_api::{CatalogDef, ProviderError, ProviderManifest, ProviderProtocol, ResourceDef};

    fn episode(id: &str, season: u32, episode: u32, released: Option<&str>) -> nimbus_domain::Video {
        nimbus_domain::Video {
            id: id.into(),
            title: id.into(),
            season: Some(season),
            episode: Some(episode),
            released: released.map(Into::into),
            thumbnail: None,
            overview: None,
        }
    }

    fn now() -> DateTime<Utc> {
        "2026-12-27T12:00:00Z".parse().unwrap()
    }

    #[test]
    fn the_next_episode_is_one_that_is_out_and_of_the_same_kind() {
        let videos = [
            episode("sp1", 0, 1, None),
            episode("sp2", 0, 2, None),
            episode("s1e1", 1, 1, Some("2026-12-01T00:00:00.000Z")),
            episode("s1e2", 1, 2, Some("2026-12-27")),
            episode("s1e3", 1, 3, Some("soon")),
            episode("s1e4", 1, 4, Some("2026-12-27T20:00:00.000Z")),
            episode("s1e5", 1, 5, Some("2027-01-03")),
        ];
        let after = |id| episode_after(&videos, id, now()).map(|v| v.id.as_str());
        assert_eq!(after("sp1"), Some("sp2"));
        assert_eq!(after("sp2"), None, "not the first episode of the series");
        assert_eq!(after("s1e1"), Some("s1e2"), "out today");
        assert_eq!(after("s1e2"), Some("s1e3"), "an unreadable date doesn't hide it");
        assert_eq!(after("s1e3"), None, "the rest isn't out yet");
        assert_eq!(after("gone"), None);
        // Some add-ons list the specials last.
        let specials_last = [episode("s1e1", 1, 1, None), episode("sp1", 0, 1, None)];
        assert!(episode_after(&specials_last, "s1e1", now()).is_none());
    }

    #[test]
    fn after_the_last_special_the_series_goes_on_where_it_was() {
        let mut d = summary_to_details(title("show"));
        d.videos = vec![episode("sp1", 0, 1, None), episode("s1e1", 1, 1, None), episode("s1e2", 1, 2, None), episode("s1e3", 1, 3, None)];
        let watched = |id: &str| nimbus_domain::PlaybackProgress {
            key: nimbus_domain::ProgressKey { media_id: d.id.clone(), video_id: id.into() },
            position_ms: 100,
            duration_ms: 100,
            completed: true,
            updated_at: now(),
            revision: 1,
        };
        let hint = |p: &[_]| resume_hint(&d, p, now()).and_then(|h| h.video_id);
        assert_eq!(hint(&[watched("sp1"), watched("s1e2")]).as_deref(), Some("s1e3"));
        assert_eq!(hint(&[watched("sp1")]), None, "nothing else watched: starts from the beginning as always");
        assert_eq!(hint(&[watched("s1e3"), watched("s1e2")]), None);
    }

    /// An add-on with one catalog and one title, that answers or never does.
    struct Addon {
        manifest: ProviderManifest,
        alive: bool,
    }

    fn title(id: &str) -> MediaSummary {
        MediaSummary {
            id: MediaId::new("t", id).unwrap(),
            media_type: MediaType::Movie,
            name: id.into(),
            poster: None,
            poster_shape: Default::default(),
            release_info: None,
            rating: None,
            genres: vec![],
            description: None,
            provider_id: "t".into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        }
    }

    impl Addon {
        fn install(core: &AppCore, name: &str, alive: bool) {
            let manifest = ProviderManifest {
                id: name.into(),
                version: "1".into(),
                name: name.into(),
                description: None,
                logo: None,
                protocol: ProviderProtocol::NimbusV1,
                types: vec![MediaType::Movie],
                resources: vec![ResourceDef { resource: Resource::Meta, types: vec![MediaType::Movie], id_prefixes: None }],
                catalogs: vec![CatalogDef {
                    id: "all".into(),
                    media_type: MediaType::Movie,
                    name: name.into(),
                    supports_search: false,
                    search_only: false,
                    supports_skip: false,
                    genres: vec![],
                    genre_required: false,
                }],
                expiring_urls: false,
                requires_auth: false,
            };
            let provider = Arc::new(Addon { manifest, alive });
            core.providers.write().push(Installed { provider, manifest_url: name.into(), enabled: true, problem: None });
        }

        async fn answer(&self) {
            if !self.alive {
                std::future::pending::<()>().await;
            }
        }
    }

    #[async_trait]
    impl MediaProvider for Addon {
        fn manifest(&self) -> &ProviderManifest {
            &self.manifest
        }
        async fn get_catalog(&self, _: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
            self.answer().await;
            Ok(CatalogPage { items: vec![title("new")], has_more: false })
        }
        async fn get_metadata(&self, _: MediaType, _: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
            self.answer().await;
            let s = title("found");
            Ok(Some(crate::catalog::summary_to_details(s)))
        }
        async fn get_streams(&self, _: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
            Ok(vec![])
        }
        async fn get_subtitles(&self, _: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
            Ok(vec![])
        }
    }

    const PROMPTLY: Duration = Duration::from_secs(6);

    #[test]
    fn remembered_failures_are_bounded_and_expire() {
        let fetches = HomeFetches::default();
        for i in 0..1_000 {
            fetches.note_failed(format!("catalog|{i}"), "down".into());
        }
        assert!(fetches.failed.lock().len() <= MAX_FAILED_CATALOGS);
        assert!(fetches.failed.lock().contains_key("catalog|999"), "the newest is kept");

        // Too old to hold a catalog back any more (skipped on a machine that started under a minute ago).
        if let Some(old) = Instant::now().checked_sub(FAILED_FOR) {
            fetches.failed.lock().insert("stale".into(), (old, "down".into()));
            fetches.note_failed("new".into(), "down".into());
            assert!(!fetches.failed.lock().contains_key("stale"));
        }
    }

    #[tokio::test]
    async fn saved_home_rows_are_not_held_back_by_a_dead_addon() {
        let core = crate::profiles::tests::core().await;
        Addon::install(&core, "alive", true);
        Addon::install(&core, "dead", false);
        let old = serde_json::to_string(&CatalogPage { items: vec![title("old")], has_more: false }).unwrap();
        let key = "catalog|alive|movie|all||0";
        core.db(move |s| s.cache_put(key, &old, ChronoDuration::minutes(-1))).await.unwrap();
        let mut events = core.subscribe();

        let home = tokio::time::timeout(PROMPTLY, core.home()).await.expect("not the add-on's 15 s").unwrap();
        assert_eq!(home.rows.len(), 1, "the dead add-on has nothing to show yet");
        assert!(!home.rows[0].stale);

        // The newer copy was fetched behind it, and said so.
        assert!(matches!(tokio::time::timeout(PROMPTLY, events.recv()).await, Ok(Ok(AppEvent::HomeChanged))));
        let home = core.home().await.unwrap();
        assert_eq!(home.rows[0].items[0].name, "new");
    }

    #[tokio::test]
    async fn each_home_row_shows_its_own_saved_copy() {
        let core = crate::profiles::tests::core().await;
        let save = |name: &str, json: String, minutes: i64| {
            let key = format!("catalog|{name}|movie|all||0");
            core.db(move |s| s.cache_put(&key, &json, ChronoDuration::minutes(minutes)))
        };
        let page = |name: &str| serde_json::to_string(&CatalogPage { items: vec![title(name)], has_more: false }).unwrap();
        for name in ["unsaved", "fresh", "damaged", "expired"] {
            Addon::install(&core, name, true);
        }
        save("fresh", page("saved fresh"), 5).await.unwrap();
        save("damaged", "{not json".into(), 5).await.unwrap();
        save("expired", page("saved expired"), -1).await.unwrap();

        let home = core.home().await.unwrap();
        let shown: Vec<_> = home.rows.iter().map(|r| (r.provider_id.as_str(), r.items[0].name.as_str())).collect();
        // A row with nothing usable saved is fetched; the others show what they have.
        assert_eq!(shown, [("unsaved", "new"), ("fresh", "saved fresh"), ("damaged", "new"), ("expired", "saved expired")]);
    }

    #[tokio::test]
    async fn details_do_not_wait_for_a_dead_first_addon() {
        let core = crate::profiles::tests::core().await;
        Addon::install(&core, "dead", false);
        Addon::install(&core, "alive", true);
        let id = MediaId::new("t", "1").unwrap();
        let view = tokio::time::timeout(PROMPTLY, core.details(MediaType::Movie, &id, Some("dead"))).await.expect("not 15 s").unwrap();
        assert_eq!(view.details.name, "found");
    }

    #[tokio::test]
    async fn an_opened_page_is_shared_with_the_cache_not_copied() {
        let core = crate::profiles::tests::core().await;
        Addon::install(&core, "alive", true);
        let id = MediaId::new("t", "1").unwrap();
        let view = core.details(MediaType::Movie, &id, None).await.unwrap();
        let kept = core.details.lock().get(&view.details.id).cloned().unwrap();
        assert!(Arc::ptr_eq(&kept, &view.details));
        // The screens still get a plain details object, and the summary made from the cached page is the same one.
        let sent = serde_json::to_value(&view).unwrap();
        assert_eq!(sent["details"], serde_json::to_value(&*kept).unwrap());
        assert_eq!(core.summary_for(MediaType::Movie, &view.details.id).await.unwrap(), view.details.summary());
    }

    struct SearchAddon {
        manifest: ProviderManifest,
        results: Vec<MediaSummary>,
    }

    #[async_trait]
    impl MediaProvider for SearchAddon {
        fn manifest(&self) -> &ProviderManifest {
            &self.manifest
        }
        async fn get_catalog(&self, _: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
            Ok(CatalogPage { items: self.results.clone(), has_more: false })
        }
        async fn get_metadata(&self, _: MediaType, _: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
            Ok(None)
        }
        async fn get_streams(&self, _: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
            Ok(vec![])
        }
        async fn get_subtitles(&self, _: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
            Ok(vec![])
        }
    }

    #[tokio::test]
    async fn search_deduplicates_matching_titles_across_id_systems() {
        let core = crate::profiles::tests::core().await;
        let install_search = |name: &str, results: Vec<MediaSummary>| {
            let manifest = ProviderManifest {
                id: name.into(),
                version: "1".into(),
                name: name.into(),
                description: None,
                logo: None,
                protocol: ProviderProtocol::NimbusV1,
                types: vec![MediaType::Movie],
                resources: vec![],
                catalogs: vec![CatalogDef {
                    id: "search".into(),
                    media_type: MediaType::Movie,
                    name: "Search".into(),
                    supports_search: true,
                    search_only: true,
                    supports_skip: false,
                    genres: vec![],
                    genre_required: false,
                }],
                expiring_urls: false,
                requires_auth: false,
            };
            let provider = Arc::new(SearchAddon { manifest, results });
            core.providers.write().push(Installed { provider, manifest_url: name.into(), enabled: true, problem: None });
        };

        let make = |id: &str, name: &str, year: Option<&str>, provider: &str| MediaSummary {
            id: MediaId::from_stremio(id).unwrap(),
            media_type: MediaType::Movie,
            name: name.into(),
            poster: None,
            poster_shape: Default::default(),
            release_info: year.map(str::to_owned),
            rating: None,
            genres: vec![],
            description: None,
            provider_id: provider.into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        };

        let mut tmdb_item = make("tmdb:603", "The Matrix", Some("1999"), "tmdb");
        tmdb_item.rating = Some(8.7);
        install_search("cinemeta", vec![make("tt0133093", "The Matrix", Some("1999"), "cinemeta")]);
        install_search("tmdb", vec![tmdb_item, make("tmdb:604", "The Matrix Reloaded", Some("2003"), "tmdb")]);
        install_search("tvdb", vec![make("tvdb:169", "The Matrix", Some("1999"), "tvdb")]);

        let groups = core.search("matrix").await.unwrap();
        assert_eq!(groups.len(), 2, "tvdb group was merged away while tmdb keeps Reloaded");
        assert_eq!(groups[0].items.len(), 1);
        assert_eq!(groups[0].items[0].id.to_stremio(), "tt0133093");
        assert_eq!(groups[0].items[0].rating, Some(8.7));
        assert_eq!(groups[0].items[0].alternate_ids.len(), 2);
        assert_eq!(groups[1].items.len(), 1);
        assert_eq!(groups[1].items[0].id.to_stremio(), "tmdb:604");
    }
}
