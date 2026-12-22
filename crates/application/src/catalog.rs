use crate::{
    AppCore, AppError, AppEvent, AppResult, CatalogQuery, CatalogRow, DetailsView, DiscoverCatalog, ErrorCode, HomeView, LibraryView,
    ResumeHint, SearchGroup,
};
use chrono::Duration as ChronoDuration;
use futures::future::join_all;
use nimbus_domain::{MediaDetails, MediaId, MediaSummary, MediaType};
use nimbus_provider_api::{CatalogPage, CatalogRequest, MediaProvider, Resource};
use std::sync::Arc;
use std::time::Duration;

const PROVIDER_TIMEOUT: Duration = Duration::from_secs(15);
const CATALOG_TTL_MIN: i64 = 30;
const META_TTL_HOURS: i64 = 6;

pub(crate) async fn timed<T>(fut: impl std::future::Future<Output = Result<T, nimbus_provider_api::ProviderError>>) -> AppResult<T> {
    match tokio::time::timeout(PROVIDER_TIMEOUT, fut).await {
        Ok(r) => r.map_err(AppError::from),
        Err(_) => Err(AppError::new(ErrorCode::Network, "The add-on took too long to respond")),
    }
}

/// How many titles' details are kept in memory (the next episode and the runtime are read from them when playing).
pub(crate) const REMEMBERED_DETAILS: usize = 200;

impl AppCore {
    fn provider(&self, id: &str) -> AppResult<Arc<dyn MediaProvider>> {
        self.enabled_providers()
            .into_iter()
            .find(|p| p.provider_id() == id)
            .ok_or_else(|| AppError::not_found("That add-on isn't installed or is disabled"))
    }

    /// One catalog page, cached; falls back to a stale copy when offline.
    async fn cached_catalog(&self, p: Arc<dyn MediaProvider>, req: CatalogRequest) -> (AppResult<CatalogPage>, bool) {
        let key = format!(
            "catalog|{}|{}|{}|{}|{}",
            p.provider_id(),
            req.media_type,
            req.catalog_id,
            req.genre.as_deref().unwrap_or(""),
            req.skip
        );
        let k = key.clone();
        if let Ok(Some(hit)) = self.db(move |s| s.cache_get(&k)).await
            && let Ok(page) = serde_json::from_str::<CatalogPage>(&hit)
        {
            return (Ok(page), false);
        }
        match timed(p.get_catalog(&req)).await {
            Ok(page) => {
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

    pub async fn home(&self) -> AppResult<HomeView> {
        let mut jobs = Vec::new();
        for p in self.enabled_providers() {
            for c in p.manifest().catalogs.iter().filter(|c| !c.search_only && (!c.genre_required || !c.genres.is_empty())) {
                let req = CatalogRequest {
                    catalog_id: c.id.clone(),
                    media_type: c.media_type,
                    search: None,
                    genre: c.genre_required.then(|| c.genres[0].clone()),
                    skip: 0,
                };
                let (p, title) = (p.clone(), c.name.clone());
                jobs.push(async move {
                    let (res, stale) = self.cached_catalog(p.clone(), req.clone()).await;
                    let m = p.manifest();
                    let (items, error) = match res {
                        Ok(page) => (page.items, None),
                        Err(e) => (vec![], Some(e.message)),
                    };
                    CatalogRow {
                        provider_id: m.id.clone(),
                        provider_name: m.name.clone(),
                        catalog_id: req.catalog_id,
                        media_type: req.media_type,
                        title,
                        items,
                        error,
                        stale,
                    }
                });
            }
        }
        // The local list doesn't wait for the add-ons' answers.
        let (rows, continue_watching) = tokio::join!(join_all(jobs), self.pdb(|s| s.continue_watching(20)));
        Ok(HomeView { continue_watching: continue_watching?, rows })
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
        // Several catalogs of one provider often return the same titles.
        let mut seen = std::collections::HashSet::new();
        for g in &mut groups {
            g.items.retain(|i| seen.insert((i.id.clone(), i.media_type)));
        }
        groups.retain(|g| !g.items.is_empty() || g.error.is_some());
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
                let mut found = None;
                let mut last_err = None;
                for p in providers {
                    match timed(p.get_metadata(media_type, id)).await {
                        Ok(Some(d)) => {
                            found = Some(d);
                            break;
                        }
                        Ok(None) => {}
                        Err(e) => last_err = Some(e),
                    }
                }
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
        self.details.lock().insert(details.id.clone(), details.clone());
        let id2 = details.id.clone();
        let (favorite, progress) = self.pdb(move |s| Ok((s.is_favorite(&id2)?, s.progress_for_media(&id2)?))).await?;
        let resume = resume_hint(&details, &progress);
        Ok(DetailsView { details, favorite, progress, resume, offline })
    }

    pub(crate) async fn summary_for(&self, media_type: MediaType, id: &MediaId) -> AppResult<MediaSummary> {
        if let Some(d) = self.details.lock().get(id).cloned() {
            return Ok(d.summary());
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
    }
}

/// Movies: resume if started. Series: resume the latest unfinished episode, or
/// move on to the episode after the latest finished one.
fn resume_hint(d: &MediaDetails, progress: &[nimbus_domain::PlaybackProgress]) -> Option<ResumeHint> {
    let latest = progress.first()?; // sorted newest first
    if d.videos.is_empty() {
        return (!latest.completed && latest.resume_position_ms().is_some()).then(|| ResumeHint {
            video_id: None,
            label: "Resume".into(),
            position_ms: latest.position_ms,
            duration_ms: latest.duration_ms,
        });
    }
    let idx = d.videos.iter().position(|v| v.id == latest.key.video_id)?;
    let ep_label = |v: &nimbus_domain::Video| match (v.season, v.episode) {
        (Some(s), Some(e)) => format!("S{s}:E{e}"),
        _ => v.title.clone(),
    };
    if latest.completed {
        let next = d.videos.get(idx + 1)?;
        Some(ResumeHint { video_id: Some(next.id.clone()), label: format!("Play {}", ep_label(next)), position_ms: 0, duration_ms: 0 })
    } else {
        let v = &d.videos[idx];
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
