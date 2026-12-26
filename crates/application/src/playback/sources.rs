//! Finding sources: asking every add-on, ranking the answers, and remembering them by id so `play` can find them
//! (the UI never hands back a URL).

use super::*;
use crate::ProviderTrust;
use nimbus_domain::MediaId;
use nimbus_provider_api::{ProviderManifest, ProviderProtocol};

/// Wait for `primary`. `secondary` runs alongside it and is used if it finishes by then (or within `grace` after);
/// otherwise carry on without it.
pub(super) async fn primary_then_grace<A, B>(
    primary: impl std::future::Future<Output = A>,
    secondary: impl std::future::Future<Output = B>,
    grace: Duration,
) -> (A, Option<B>) {
    tokio::pin!(primary);
    let mut secondary = Box::pin(secondary);
    let mut done: Option<B> = None;
    let a = loop {
        tokio::select! {
            r = &mut primary => break r,
            b = &mut secondary, if done.is_none() => done = Some(b),
        }
    };
    if done.is_none() {
        done = tokio::time::timeout(grace, &mut secondary).await.ok();
    }
    (a, done)
}

/// A turn at looking up one target's sources (see `AppCore::streams_locks`). Lookups for the same target share a lock;
/// the last one to finish removes it, so the map only ever holds lookups that are under way.
struct LookupSlot<'a> {
    core: &'a AppCore,
    key: String,
    lock: Arc<tokio::sync::Mutex<()>>,
}

impl<'a> LookupSlot<'a> {
    fn take(core: &'a AppCore, key: &str) -> Self {
        let lock = core.streams_locks.lock().entry(key.to_owned()).or_default().clone();
        Self { core, key: key.to_owned(), lock }
    }
}

impl Drop for LookupSlot<'_> {
    fn drop(&mut self) {
        let mut locks = self.core.streams_locks.lock();
        // Nobody else can pick the lock up while the map is locked: two references are the map's and this one.
        if Arc::strong_count(&self.lock) == 2 {
            locks.remove(&self.key);
        }
    }
}

/// Choose the best `PlayableRef` for `manifest`: keep `target` if the provider accepts its ID, otherwise pick the
/// first known alternate ID the provider declares support for (preserving season/episode suffixes for series).
fn best_target_for_provider(manifest: &ProviderManifest, target: &PlayableRef, alt_ids: &[MediaId]) -> PlayableRef {
    let raw_target = match manifest.protocol {
        ProviderProtocol::Stremio => target.id.to_stremio(),
        ProviderProtocol::NimbusV1 | ProviderProtocol::Jellyfin => target.id.to_string(),
    };
    if manifest.supports(Resource::Stream, target.media_type, Some(&raw_target)) {
        return target.clone();
    }
    for alt in alt_ids {
        let raw_alt = match manifest.protocol {
            ProviderProtocol::Stremio => alt.to_stremio(),
            ProviderProtocol::NimbusV1 | ProviderProtocol::Jellyfin => alt.to_string(),
        };
        if manifest.supports(Resource::Stream, target.media_type, Some(&raw_alt)) {
            let video_id = target.video_id.as_deref().map(|vid| rewrite_episode_video_id(vid, alt));
            return PlayableRef { media_type: target.media_type, id: alt.clone(), video_id };
        }
    }
    target.clone()
}

/// If `video_id` has a Stremio-style `:season:episode` suffix, swap the prefix to `new_id`'s Stremio form.
fn rewrite_episode_video_id(video_id: &str, new_id: &MediaId) -> String {
    let mut parts = video_id.rsplitn(3, ':');
    if let (Some(ep), Some(season), Some(_prefix)) = (parts.next(), parts.next(), parts.next())
        && ep.parse::<u32>().is_ok()
        && season.parse::<u32>().is_ok()
    {
        return format!("{}:{season}:{ep}", new_id.to_stremio());
    }
    video_id.to_owned()
}

impl AppCore {
    fn video_title(&self, target: &PlayableRef) -> Option<String> {
        let vid = target.video_id.as_ref()?;
        let d = self.details.lock();
        let v = d.get(&target.id)?.videos.iter().find(|v| &v.id == vid)?.clone();
        Some(match (v.season, v.episode) {
            (Some(s), Some(e)) => format!("S{s}:E{e} · {}", v.title),
            _ => v.title,
        })
    }

    /// The episode after `target`, from the cached details.
    pub(super) fn next_video(&self, target: &PlayableRef) -> Option<NextVideo> {
        let vid = target.video_id.as_ref()?;
        let d = self.details.lock();
        let videos = &d.get(&target.id)?.videos;
        let i = videos.iter().position(|v| &v.id == vid)?;
        let n = videos.get(i + 1)?;
        Some(NextVideo { id: n.id.clone(), title: n.title.clone(), season: n.season, episode: n.episode })
    }

    /// Ask every capable provider for sources, rank them, and remember them so
    /// the UI can refer to a source by id (the UI never hands back a URL).
    pub async fn streams(&self, target: PlayableRef) -> AppResult<StreamsView> {
        let raw = target.video_id.clone().unwrap_or_else(|| target.id.to_stremio());
        let view_key = format!("{:?}|{}|{}", target.media_type, target.id.to_stremio(), target.video_id.as_deref().unwrap_or(""));
        // Identical lookups queue here: the first asks the add-ons, the rest reuse its answer.
        let slot = LookupSlot::take(self, &view_key);
        let _one_at_a_time = slot.lock.lock().await;
        let cached = self.streams_view.lock().get(&view_key).cloned();
        if let Some(view) = cached {
            // The per-source entries `play` looks up may have been evicted meanwhile.
            self.remember_streams(&target, &view);
            return Ok(view.sanitized_for_client());
        }
        let providers = self.enabled_providers();
        let alt_ids = self.known_alternate_ids(&target.id);
        let stream_jobs = providers.iter().filter(|p| p.manifest().has_resource(Resource::Stream)).map(|p| {
            let (p, t, alts) = (p.clone(), target.clone(), alt_ids.clone());
            async move {
                let asked = Instant::now();
                let query_target = best_target_for_provider(p.manifest(), &t, &alts);
                let result = timed(p.get_streams_with_ids(&query_target, &alts)).await;
                (p.manifest().clone(), result, asked.elapsed())
            }
        });
        let settings = self.settings().await?;
        let sub_jobs = providers.iter().filter(|p| settings.addon_subtitles && p.manifest().has_resource(Resource::Subtitles)).map(|p| {
            let (p, t) = (p.clone(), target.clone());
            async move { timed(p.get_subtitles(&t)).await.unwrap_or_default() }
        });
        let lookup_started = Instant::now();
        // Sources are what the person is waiting for; subtitles are a bonus. One add-on's subtitle lookups sometimes take
        // ten seconds, which used to hold the whole list up, so after the sources arrive a slow subtitle lookup only
        // gets a moment more.
        let (stream_results, sub_results) = primary_then_grace(join_all(stream_jobs), join_all(sub_jobs), SUBTITLES_GRACE).await;
        if sub_results.is_none() {
            tracing::info!("sources: subtitle lookup was slow; showing the sources without it");
        }
        let sub_results = sub_results.unwrap_or_default();
        tracing::info!(ms = lookup_started.elapsed().as_millis() as u64, "sources: all add-ons answered");

        let mut all = Vec::new();
        let mut failures = Vec::new();
        for (m, r, took) in stream_results {
            tracing::info!(add_on = %m.name, ms = took.as_millis() as u64, ok = r.is_ok(), "sources: add-on answered");
            match r {
                Ok(s) => all.extend(s),
                Err(e) => failures.push(ProviderFailure { provider_id: m.id, provider_name: m.name, message: e.message }),
            }
        }
        // The same subtitle file offered by several add-ons counts once, before the cap.
        let mut seen_subtitle_urls = HashSet::new();
        let extra_subtitles: Vec<SubtitleDescriptor> =
            sub_results.into_iter().flatten().filter(|s| seen_subtitle_urls.insert(s.url.clone())).take(100).collect();
        let mut ranking = settings.ranking();
        ranking.personal_provider_ids = self
            .list_providers()
            .into_iter()
            .filter(|p| matches!(p.trust, ProviderTrust::Personal | ProviderTrust::Local))
            .map(|p| p.manifest.id)
            .collect();
        ranking.avoid_codecs = self.codec_troubles_async().await;
        ranking.audio_capabilities = self.audio_capabilities();
        if settings.torrent_enabled && all.iter().any(|s| matches!(s.source, StreamSource::Torrent { .. })) {
            self.ensure_torrent().await; // first use only; later lookups find it running
        }
        let torrent_backend = self.torrent_backend().filter(|_| settings.torrent_enabled);
        ranking.capabilities.torrent = torrent_backend.is_some();
        if let Some(b) = torrent_backend {
            ranking.free_disk_bytes = tokio::task::spawn_blocking(move || b.free_disk_bytes()).await.ok().flatten();
        }
        ranking.connection_mbps =
            self.db(|s| s.get_pref::<ConnectionSpeed>(SPEED_KEY)).await.ok().flatten().map(|v| v.mbps).filter(|m| *m >= 0.5);
        ranking.runtime_minutes = self.details.lock().get(&target.id).and_then(|m| m.runtime.as_deref().and_then(runtime_minutes));
        let mut ranked = rank_streams(all, &ranking);

        // Refuse destinations the network policy blocks before the user clicks, and surface torrent engine
        // startup errors (such as a disconnected VPN adapter) instead of a generic unsupported message.
        let policy = self.policy.read().map(|p| p.clone()).unwrap_or_default();
        let torrent_err = if settings.torrent_enabled && !ranking.capabilities.torrent { self.torrent_start_error() } else { None };
        for r in ranked.iter_mut() {
            match &r.stream.source {
                StreamSource::Url { url } => {
                    if let Err(e) = policy.check_url(url) {
                        let e = AppError::from(e);
                        r.playable = false;
                        r.unsupported_reason = Some(match e.code {
                            ErrorCode::LocalNeedsApproval => {
                                format!("On a local address ({}); allow it under Settings → Network to play", e.host.unwrap_or_default())
                            }
                            _ => format!("Blocked: {}", e.message),
                        });
                    }
                }
                StreamSource::Torrent { .. } if !r.playable => {
                    if let Some(reason) = &torrent_err {
                        r.unsupported_reason = Some(reason.clone());
                    }
                }
                _ => {}
            }
        }
        ranked.sort_by_key(|r| std::cmp::Reverse(r.playable)); // stable: keeps score order within each group
        // The source that worked last time goes first, so Resume doesn't re-roll the dice on a slow host.
        let last = self
            .db({
                let key = last_source_key(&target);
                move |s| s.get_pref::<LastSource>(&key)
            })
            .await
            .ok()
            .flatten();
        if let Some(last) = last
            && let Some(i) = ranked.iter().position(|r| r.id == last.id && r.playable)
            && i > 0
        {
            let mut r = ranked.remove(i);
            r.reasons.push("Played last time".into());
            ranked.insert(0, r);
        }

        let view = StreamsView { streams: ranked, failures, extra_subtitles };
        self.remember_streams(&target, &view);
        // A complete answer is reused for a minute; one with a failure, a blocked torrent engine
        // (e.g., disconnected VPN), or nothing only briefly so reconnecting retries promptly.
        let ttl = if view.failures.is_empty() && !view.streams.is_empty() && torrent_err.is_none() {
            STREAMS_VIEW_TTL
        } else {
            STREAMS_FAILED_TTL
        };
        let sanitized = view.sanitized_for_client();
        self.streams_view.lock().insert_until(view_key, view, Instant::now() + ttl);
        tracing::debug!(id = %raw, count = sanitized.streams.len(), failures = sanitized.failures.len(), "streams resolved");
        Ok(sanitized)
    }

    /// Remember each source by id so `play` can find it (the UI never hands back a URL).
    fn remember_streams(&self, target: &PlayableRef, view: &StreamsView) {
        let video_title = self.video_title(target);
        {
            let mut cache = self.streams.lock();
            let extras = Arc::new(view.extra_subtitles.clone());
            // Best-ranked last, so they are the most recent in the cache and a lookup bigger than the cache loses the
            // worst ones, not the best.
            for r in view.streams.iter().rev() {
                // A source id comes from the provider and the address, so an entry for the same title already describes
                // this source: refresh what changed (subtitles, title) instead of copying the source again.
                if let Some(e) = cache.get_mut(&r.id)
                    && e.target == *target
                {
                    e.extra_subtitles = Arc::clone(&extras);
                    e.video_title.clone_from(&video_title);
                    continue;
                }
                cache.insert(
                    r.id.clone(),
                    StreamCacheEntry {
                        target: target.clone(),
                        ranked: Arc::new(r.clone()),
                        extra_subtitles: Arc::clone(&extras),
                        video_title: video_title.clone(),
                    },
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::primary_then_grace;
    use std::time::{Duration, Instant};

    #[tokio::test]
    async fn lookup_locks_are_cleaned_up_once_no_lookup_needs_them() {
        use super::{LookupSlot, PlayableRef};
        use nimbus_domain::{MediaId, MediaType};
        let core = crate::profiles::tests::core().await;
        let target =
            |n: u32| PlayableRef { media_type: MediaType::Movie, id: MediaId::new("nmock", &n.to_string()).unwrap(), video_id: None };
        // Lookups for the same title wait for each other through one shared lock...
        let same = futures::future::join_all((0..8).map(|_| core.streams(target(1)))).await;
        assert!(same.iter().all(|r| r.is_ok()));
        // ...and for many different titles at once.
        let many = futures::future::join_all((0..300).map(|n| core.streams(target(n)))).await;
        assert!(many.iter().all(|r| r.is_ok()));
        assert!(core.streams_locks.lock().is_empty(), "the map only holds lookups that are under way");
        // A lookup that's still waiting keeps its lock: only the last one out removes it.
        let slot = LookupSlot::take(&core, "k");
        let other = LookupSlot::take(&core, "k");
        drop(slot);
        assert!(core.streams_locks.lock().contains_key("k"), "still needed by the other lookup");
        drop(other);
        assert!(core.streams_locks.lock().is_empty());
    }

    async fn after<T>(ms: u64, v: T) -> T {
        tokio::time::sleep(Duration::from_millis(ms)).await;
        v
    }

    #[tokio::test]
    async fn a_slow_secondary_lookup_cannot_hold_the_primary_one_up() {
        let grace = Duration::from_millis(60);
        // The secondary finishes first, or just after: both are used.
        assert_eq!(primary_then_grace(after(30, "streams"), after(5, "subs"), grace).await, ("streams", Some("subs")));
        assert_eq!(primary_then_grace(after(5, "streams"), after(40, "subs"), grace).await, ("streams", Some("subs")));
        // The secondary takes far longer: the primary result comes back after about the grace period, not the full wait.
        let started = Instant::now();
        let (a, b) = primary_then_grace(after(5, "streams"), after(2_000, "subs"), grace).await;
        assert_eq!((a, b), ("streams", None));
        assert!(started.elapsed() < Duration::from_millis(900), "{:?}", started.elapsed());
        // A slow primary is never cut short.
        assert_eq!(primary_then_grace(after(120, "streams"), after(2_000, "subs"), grace).await.0, "streams");
    }
}
