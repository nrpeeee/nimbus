use crate::catalog::timed;
use crate::settings::expand_language;
use crate::{
    AppCore, AppError, AppEvent, AppResult, ErrorCode, NextVideo, NowPlayingInfo, PlayerView, ProviderFailure, StreamsView, TorrentRequest,
};
use futures::future::join_all;
use nimbus_domain::{MediaSummary, PlayableRef, ProgressKey, StreamSource, SubtitleDescriptor};
use nimbus_playback::{ExternalSubtitle, MediaSource, PlaybackState, PlayerEvent, ProgressThrottle, Track, TrackKind};
use nimbus_provider_api::Resource;
use nimbus_security::SecurityError;
use nimbus_stream_resolver::{RankedStream, rank_streams};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const PROGRESS_INTERVAL: Duration = Duration::from_secs(10);
const MAX_SUBTITLES_PER_PLAY: usize = 24;
/// How long a complete source list is reused.
const STREAMS_VIEW_TTL: Duration = Duration::from_secs(60);
/// Once the sources are in, how much longer to wait for a slow subtitle add-on before showing them without it.
const SUBTITLES_GRACE: Duration = Duration::from_millis(1500);
/// How long a list with a failed add-on (or no sources) is reused: just long enough that a double click
/// or a second screen asking at the same moment doesn't send the add-ons another round of requests.
const STREAMS_FAILED_TTL: Duration = Duration::from_secs(5);

/// Local-only: the download speed this connection has recently sustained.
const SPEED_KEY: &str = "connection_speed";

/// The source that last played for a title, so Resume (and the next visit) starts from one that is known to work.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LastSource {
    id: String,
}

fn last_source_key(target: &PlayableRef) -> String {
    format!("last_source:{:?}|{}|{}", target.media_type, target.id.to_stremio(), target.video_id.as_deref().unwrap_or(""))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ConnectionSpeed {
    mbps: f64,
}

/// What it takes to give up on a source and try another.
/// The least time a source gets to start. Slow providers can take 25 to 45 seconds to open a stream (and longer to
/// jump to a resume point), so the real deadline also follows the "give up on a stalled connection" setting.
const MIN_START_DEADLINE: Duration = Duration::from_secs(25);
const STALLS_TO_SWITCH: usize = 3;
const STALL_WINDOW: Duration = Duration::from_secs(45);
const MAX_AUTO_SWITCHES: u8 = 2;
/// How long to wait before trying a source again after the connection dropped.
const RETRY_PAUSE: Duration = Duration::from_millis(1500);

/// Watches the current playback. Only plain web sources are watched; seeking and the first seconds of
/// playback are expected to buffer, so they don't count.
pub(crate) struct Trouble {
    active: bool,
    began: Instant,
    /// How long after `began` the source may take to start playing.
    deadline: Duration,
    reached_playing: bool,
    playing_since: Option<Instant>,
    stalls: VecDeque<Instant>,
    last_seek: Option<Instant>,
    size_bytes: Option<u64>,
    fired: bool,
    audio_checked: bool,
}

/// A link check that ran out of time says so in plain words, naming where it was waiting, instead of showing a long
/// address. Everything else keeps its usual message.
fn link_error(url: &str, e: SecurityError) -> AppError {
    match e {
        SecurityError::Timeout { .. } => {
            let host = url
                .split("://")
                .nth(1)
                .and_then(|rest| rest.split(['/', '?', ':']).next())
                .filter(|h| !h.is_empty())
                .unwrap_or("The source");
            AppError::new(ErrorCode::Network, format!("{host} took too long to answer. Try again in a moment, or pick another source."))
        }
        other => other.into(),
    }
}

/// How long a source may take to open and start: the user's connection time-out plus a margin for the jump to a resume
/// point, but never less than `MIN_START_DEADLINE`.
pub(crate) fn start_deadline(network_timeout_secs: u32) -> Duration {
    Duration::from_secs(u64::from(network_timeout_secs) + 10).max(MIN_START_DEADLINE)
}

impl Trouble {
    pub(crate) fn idle() -> Self {
        Self::new(false, None, MIN_START_DEADLINE)
    }
    fn new(active: bool, size_bytes: Option<u64>, deadline: Duration) -> Self {
        Self {
            active,
            began: Instant::now(),
            deadline,
            reached_playing: false,
            playing_since: None,
            stalls: VecDeque::new(),
            last_seek: None,
            size_bytes,
            fired: false,
            audio_checked: false,
        }
    }
}

/// Automatic switches since the user last chose a source themselves.
#[derive(Default)]
pub(crate) struct AutoSwitch {
    switches: u8,
    tried: HashSet<String>,
    /// Sources already given a second chance after the connection dropped mid-way.
    retried: HashSet<String>,
}

#[derive(Default)]
pub(crate) struct SpeedTracker {
    samples: VecDeque<f64>,
    last_saved: Option<Instant>,
}

static RE_HOURS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)\s*h").expect("static regex"));
static RE_MINUTES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)\s*m").expect("static regex"));

/// Minutes from a runtime such as "142 min", "2h 22min" or "1h"; a bare number is minutes.
/// Wait for `primary`. `secondary` runs alongside it and is used if it finishes by then (or within `grace` after);
/// otherwise carry on without it.
async fn primary_then_grace<A, B>(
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

fn runtime_minutes(s: &str) -> Option<u32> {
    let s = s.to_ascii_lowercase();
    let h = RE_HOURS.captures(&s).and_then(|c| c[1].parse::<u32>().ok());
    let m = RE_MINUTES.captures(&s).and_then(|c| c[1].parse::<u32>().ok());
    // Saturating: the string comes from an add-on, and "99999999h" must not overflow.
    let total = if h.is_none() && m.is_none() {
        s.trim().parse::<u32>().ok()?
    } else {
        h.unwrap_or(0).saturating_mul(60).saturating_add(m.unwrap_or(0))
    };
    (total > 0 && total < 1_000).then_some(total)
}

pub(crate) struct StreamCacheEntry {
    pub target: PlayableRef,
    /// Shared: `play` copies the entry out, and a copy of the source itself is not needed for that.
    pub ranked: Arc<RankedStream>,
    /// One list shared by every source of a lookup: up to 100 subtitles, cloned per source otherwise.
    pub extra_subtitles: Arc<Vec<SubtitleDescriptor>>,
    pub video_title: Option<String>,
}

pub(crate) struct NowPlaying {
    pub summary: MediaSummary,
    pub target: PlayableRef,
    pub video_title: Option<String>,
    pub stream_id: String,
    pub stream_label: String,
    pub provider_name: String,
    pub binge_group: Option<String>,
    pub next_video: Option<NextVideo>,
    pub throttle: ProgressThrottle,
    pub position_ms: i64,
    pub duration_ms: i64,
}

fn stream_label(r: &RankedStream) -> String {
    let mut parts = Vec::new();
    if let Some(res) = r.quality.resolution {
        parts.push(res.label().to_owned());
    }
    if r.quality.dolby_vision {
        parts.push("DV".into());
    } else if r.quality.hdr {
        parts.push("HDR".into());
    }
    if parts.is_empty() {
        parts.push(r.stream.name.clone().unwrap_or_else(|| "Source".into()).replace('\n', " "));
    }
    parts.join(" ")
}

impl AppCore {
    fn video_title(&self, target: &PlayableRef) -> Option<String> {
        let vid = target.video_id.as_ref()?;
        let d = self.details.lock().ok()?;
        let v = d.get(&target.id)?.videos.iter().find(|v| &v.id == vid)?.clone();
        Some(match (v.season, v.episode) {
            (Some(s), Some(e)) => format!("S{s}:E{e} · {}", v.title),
            _ => v.title,
        })
    }

    /// The episode after `target`, from the cached details.
    fn next_video(&self, target: &PlayableRef) -> Option<NextVideo> {
        let vid = target.video_id.as_ref()?;
        let d = self.details.lock().ok()?;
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
        let lock = {
            let mut locks = self.streams_locks.lock().unwrap_or_else(|e| e.into_inner());
            if locks.len() > 200 {
                locks.clear();
            }
            locks.entry(view_key.clone()).or_default().clone()
        };
        let _one_at_a_time = lock.lock().await;
        let cached = self
            .streams_view
            .lock()
            .ok()
            .and_then(|c| c.get(&view_key).filter(|(at, ttl, _)| at.elapsed() < *ttl).map(|(_, _, v)| v.clone()));
        if let Some(view) = cached {
            // The per-source entries `play` looks up may have been evicted meanwhile.
            self.remember_streams(&target, &view);
            return Ok(view);
        }
        let providers = self.enabled_providers();
        let stream_jobs = providers.iter().filter(|p| p.manifest().has_resource(Resource::Stream)).map(|p| {
            let (p, t) = (p.clone(), target.clone());
            async move {
                let asked = Instant::now();
                let result = timed(p.get_streams(&t)).await;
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
        let extra_subtitles: Vec<SubtitleDescriptor> = sub_results.into_iter().flatten().take(100).collect();
        let mut ranking = settings.ranking();
        ranking.avoid_codecs = self.codec_troubles();
        if settings.torrent_enabled && all.iter().any(|s| matches!(s.source, StreamSource::Torrent { .. })) {
            self.ensure_torrent().await; // first use only; later lookups find it running
        }
        ranking.capabilities.torrent = self.torrent_backend().is_some() && settings.torrent_enabled;
        ranking.connection_mbps =
            self.db(|s| s.get_pref::<ConnectionSpeed>(SPEED_KEY)).await.ok().flatten().map(|v| v.mbps).filter(|m| *m >= 0.5);
        ranking.runtime_minutes =
            self.details.lock().ok().and_then(|d| d.get(&target.id).and_then(|m| m.runtime.as_deref().and_then(runtime_minutes)));
        let mut ranked = rank_streams(all, &ranking);

        // Refuse destinations the network policy blocks before the user clicks.
        let policy = self.policy.read().map(|p| p.clone()).unwrap_or_default();
        for r in ranked.iter_mut() {
            if let StreamSource::Url { url } = &r.stream.source
                && let Err(e) = policy.check_url(url)
            {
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
        // A complete answer is reused for a minute; one with a failure (or nothing) only briefly, so a
        // deliberate retry a few seconds later asks again.
        let ttl = if view.failures.is_empty() && !view.streams.is_empty() { STREAMS_VIEW_TTL } else { STREAMS_FAILED_TTL };
        if let Ok(mut c) = self.streams_view.lock() {
            if c.len() > 50 {
                c.clear();
            }
            c.insert(view_key, (Instant::now(), ttl, view.clone()));
        }
        tracing::debug!(id = %raw, count = view.streams.len(), failures = view.failures.len(), "streams resolved");
        Ok(view)
    }

    /// Remember each source by id so `play` can find it (the UI never hands back a URL).
    fn remember_streams(&self, target: &PlayableRef, view: &StreamsView) {
        let video_title = self.video_title(target);
        if let Ok(mut cache) = self.streams.lock() {
            if cache.len() > 1_000 {
                cache.clear();
            }
            let extras = Arc::new(view.extra_subtitles.clone());
            for r in &view.streams {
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

    /// Play a source previously returned by [`AppCore::streams`].
    pub async fn play(&self, stream_id: &str, from_start: bool) -> AppResult<PlayerView> {
        // The user chose this one themselves: start counting automatic switches afresh.
        if let Ok(mut a) = self.auto_switch.lock() {
            *a = AutoSwitch::default();
        }
        self.play_inner(stream_id, from_start, None).await
    }

    /// `start_override` (ms) replaces the saved resume point, for switching source mid-episode.
    async fn play_inner(&self, stream_id: &str, from_start: bool, start_override: Option<i64>) -> AppResult<PlayerView> {
        let (target, ranked, extra, video_title) = {
            let cache = self.streams.lock().map_err(|_| AppError::new(ErrorCode::Player, "lock"))?;
            let e = cache.get(stream_id).ok_or_else(|| AppError::not_found("That source is no longer available; reload the sources"))?;
            (e.target.clone(), e.ranked.clone(), e.extra_subtitles.clone(), e.video_title.clone())
        };
        if !ranked.playable {
            return Err(AppError::new(
                ErrorCode::Blocked,
                ranked.unsupported_reason.clone().unwrap_or_else(|| "This source can't be played".into()),
            ));
        }
        // One read of the settings for the whole start-up: the link check, the torrent choices and the player tuning
        // all use it, and every read is a database round trip.
        let settings = self.settings().await?;
        // Whatever was streaming before (a torrent's data) is done with.
        self.close_torrent().await;
        let (play_url, play_headers) = match &ranked.stream.source {
            StreamSource::Url { url } => {
                let headers: Vec<(String, String)> = ranked.stream.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect();
                // Follow and validate redirects ourselves; the player gets the final URL.
                let checked = Instant::now();
                // Some providers resolve the real address on demand and need well over 20 s when busy, so the check gets
                // the same allowance as a source gets to start (the connection time-out setting plus a margin).
                let link_timeout = start_deadline(settings.network_timeout_secs);
                let final_url =
                    self.http.resolve_playback_url_within(url, &headers, Some(link_timeout)).await.map_err(|e| link_error(url, e))?;
                tracing::info!(ms = checked.elapsed().as_millis() as u64, "play: link checked");
                (final_url.to_string(), ranked.stream.headers.clone())
            }
            StreamSource::Torrent { info_hash, file_idx, trackers } => {
                self.ensure_torrent().await;
                let backend = self
                    .torrent_backend()
                    .ok_or_else(|| AppError::new(ErrorCode::Player, "Torrent streaming isn't available in this build"))?;
                if !settings.torrent_enabled {
                    return Err(AppError::new(ErrorCode::Player, "Torrent streaming is turned off in Settings"));
                }
                let opened = backend
                    .open(TorrentRequest {
                        info_hash: info_hash.clone(),
                        file_idx: *file_idx,
                        trackers: trackers.clone(),
                        profile: settings.torrent_profile,
                    })
                    .await
                    .map_err(|m| AppError::new(ErrorCode::Player, m))?;
                // The engine serves this on loopback itself, so the network policy (which is about add-on-supplied URLs) doesn't apply.
                (opened.url, Vec::new())
            }
            _ => return Err(AppError::new(ErrorCode::Player, "This source can't be played")),
        };

        let policy = self.policy.read().map(|p| p.clone()).unwrap_or_default();
        let provider_names: std::collections::HashMap<String, String> =
            self.enabled_providers().iter().map(|p| (p.provider_id().to_owned(), p.manifest().name.clone())).collect();
        let subtitles: Vec<ExternalSubtitle> = ranked
            .stream
            .subtitles
            .iter()
            .chain(extra.iter())
            .filter(|_| settings.addon_subtitles)
            .filter(|s| policy.check_url(&s.url).is_ok())
            .take(MAX_SUBTITLES_PER_PLAY)
            .map(|s| ExternalSubtitle {
                url: s.url.clone(),
                lang: s.lang.clone(),
                // Label the track with where it came from, so several subtitles
                // in one language can be told apart.
                title: s.label.clone().or_else(|| provider_names.get(&s.provider_id).cloned()),
            })
            .collect();

        let summary = self
            .summary_for(if target.video_id.is_some() { nimbus_domain::MediaType::Series } else { target.media_type }, &target.id)
            .await?;
        let key = ProgressKey { media_id: target.id.clone(), video_id: target.video_id.clone().unwrap_or_default() };
        let start_ms = if from_start {
            None
        } else if let Some(at) = start_override {
            Some(at)
        } else {
            let k = key.clone();
            self.pdb(move |s| s.get_progress(&k)).await?.and_then(|p| p.resume_position_ms())
        };
        let title = match &video_title {
            Some(v) => format!("{} — {v}", summary.name),
            None => summary.name.clone(),
        };
        let source = MediaSource {
            url: play_url,
            headers: play_headers,
            title,
            start_ms,
            subtitles,
            audio_languages: settings.audio_languages.iter().flat_map(|l| expand_language(l)).collect(),
            subtitle_languages: settings.subtitle_languages.iter().flat_map(|l| expand_language(l)).collect(),
            tuning: settings.tuning(),
            dolby_vision: ranked.quality.dolby_vision,
        };

        // Save where the previous session got to before replacing it.
        self.flush_progress(false).await;

        let label = stream_label(&ranked);
        let next_video = self.next_video(&target);
        *self.now_playing.lock().map_err(|_| AppError::new(ErrorCode::Player, "lock"))? = Some(NowPlaying {
            summary,
            target,
            video_title,
            stream_id: stream_id.to_owned(),
            stream_label: label,
            provider_name: ranked.stream.provider_name.clone(),
            binge_group: ranked.stream.binge_group.clone(),
            next_video,
            throttle: ProgressThrottle::new(PROGRESS_INTERVAL),
            position_ms: start_ms.unwrap_or(0),
            duration_ms: 0,
        });

        if let Ok(mut t) = self.trouble.lock() {
            *t = Trouble::new(
                matches!(ranked.stream.source, StreamSource::Url { .. }),
                ranked.quality.size_bytes,
                start_deadline(settings.network_timeout_secs),
            );
        }
        self.forget_subtitle_language();
        self.compat_reset();
        let player = self.player.clone();
        let handed_over = Instant::now();
        let r = tokio::task::spawn_blocking(move || player.prepare(source))
            .await
            .map_err(|e| AppError::new(ErrorCode::Player, e.to_string()))?;
        tracing::info!(ms = handed_over.elapsed().as_millis() as u64, "play: player started loading");
        if let Err(e) = r {
            if let Ok(mut np) = self.now_playing.lock() {
                *np = None;
            }
            self.close_torrent().await;
            return Err(e.into());
        }
        Ok(self.player_view())
    }

    pub fn player_view(&self) -> PlayerView {
        let now_playing = self.now_playing.lock().ok().and_then(|np| {
            np.as_ref().map(|n| NowPlayingInfo {
                summary: n.summary.clone(),
                binge_group: n.binge_group.clone(),
                next_video: n.next_video.clone(),
                video_id: n.target.video_id.clone(),
                video_title: n.video_title.clone(),
                stream_id: n.stream_id.clone(),
                stream_label: n.stream_label.clone(),
                provider_name: n.provider_name.clone(),
            })
        });
        PlayerView { snapshot: self.player.snapshot(), now_playing }
    }

    /// Persist the current position. `ended` marks the item finished.
    pub(crate) async fn flush_progress(&self, ended: bool) {
        let job = self.now_playing.lock().ok().and_then(|mut np| {
            let n = np.as_mut()?;
            let (pos, dur) = if ended && n.duration_ms > 0 { (n.duration_ms, n.duration_ms) } else { (n.position_ms, n.duration_ms) };
            if dur <= 0 || pos <= 0 {
                return None;
            }
            n.throttle.mark(pos, Instant::now());
            Some((n.summary.clone(), n.target.video_id.clone().unwrap_or_default(), n.video_title.clone(), pos, dur))
        });
        if let Some((summary, vid, vtitle, pos, dur)) = job {
            let watched_percent = self.settings().await.map_or(nimbus_domain::DEFAULT_WATCHED_PERCENT, |s| s.watched_percent);
            match self.pdb(move |s| s.save_progress_at(&summary, &vid, vtitle.as_deref(), pos, dur, watched_percent)).await {
                Ok(_) => {
                    self.emit(AppEvent::LibraryChanged);
                    self.sync_poke();
                }
                Err(e) => tracing::warn!("progress not saved: {e}"),
            }
        }
    }

    pub async fn stop(&self) -> AppResult<()> {
        self.flush_progress(false).await;
        let player = self.player.clone();
        tokio::task::spawn_blocking(move || player.stop()).await.map_err(|e| AppError::new(ErrorCode::Player, e.to_string()))??;
        if let Ok(mut np) = self.now_playing.lock() {
            *np = None;
        }
        self.close_torrent().await;
        Ok(())
    }

    pub fn pause(&self) -> AppResult<()> {
        Ok(self.player.pause()?)
    }
    pub fn resume_playback(&self) -> AppResult<()> {
        Ok(self.player.play()?)
    }
    pub fn seek(&self, position_ms: i64) -> AppResult<()> {
        if let Ok(mut t) = self.trouble.lock() {
            t.last_seek = Some(Instant::now());
        }
        Ok(self.player.seek(position_ms)?)
    }
    pub fn select_audio_track(&self, id: i64) -> AppResult<()> {
        Ok(self.player.select_audio_track(id)?)
    }
    pub fn select_subtitle_track(&self, id: Option<i64>) -> AppResult<()> {
        Ok(self.player.select_subtitle_track(id)?)
    }
    pub fn set_subtitle_delay(&self, ms: i64) -> AppResult<()> {
        if ms.abs() > 600_000 {
            return Err(AppError::invalid("Subtitle delay is limited to ±10 minutes"));
        }
        self.player.set_subtitle_delay(ms)?;
        self.note_manual_delay(ms);
        Ok(())
    }
    /// Shift the sound against the picture. Limited to ±1 minute; real offsets are fractions of a second.
    pub fn set_audio_delay(&self, ms: i64) -> AppResult<()> {
        if ms.abs() > 60_000 {
            return Err(AppError::invalid("Audio delay is limited to ±1 minute"));
        }
        Ok(self.player.set_audio_delay(ms)?)
    }

    /// The audio outputs this device offers (asks the audio system, so it runs off the async threads).
    pub async fn audio_devices(&self) -> Vec<nimbus_playback::AudioDevice> {
        let player = self.player.clone();
        tokio::task::spawn_blocking(move || player.audio_devices()).await.unwrap_or_default()
    }

    pub fn set_volume(&self, v: f64) -> AppResult<()> {
        Ok(self.player.set_volume(v)?)
    }
    pub fn set_muted(&self, m: bool) -> AppResult<()> {
        Ok(self.player.set_muted(m)?)
    }
}

impl AppCore {
    /// Fold a state change into the trouble watch. Returns why to switch source, if now is the time.
    fn note_state(&self, state: PlaybackState) -> Option<&'static str> {
        let mut t = self.trouble.lock().ok()?;
        if !t.active || t.fired {
            return None;
        }
        let now = Instant::now();
        match state {
            PlaybackState::Playing | PlaybackState::Paused => {
                if !t.reached_playing {
                    t.reached_playing = true;
                    t.playing_since = Some(now);
                }
            }
            PlaybackState::Failed => {
                t.fired = true;
                return Some("couldn't be played");
            }
            PlaybackState::Buffering if t.reached_playing => {
                // The first seconds and the seconds after a seek are expected to buffer.
                let settled = t.playing_since.is_some_and(|p| now.duration_since(p) > Duration::from_secs(6))
                    && t.last_seek.is_none_or(|s| now.duration_since(s) > Duration::from_secs(8));
                if settled {
                    t.stalls.push_back(now);
                    while t.stalls.front().is_some_and(|s| now.duration_since(*s) > STALL_WINDOW) {
                        t.stalls.pop_front();
                    }
                    if t.stalls.len() >= STALLS_TO_SWITCH {
                        t.fired = true;
                        return Some("kept stalling");
                    }
                }
            }
            _ => {}
        }
        None
    }

    /// True until the audio of the current source has been checked against the user's languages.
    fn audio_check_pending(&self) -> bool {
        self.trouble.lock().is_ok_and(|t| t.active && !t.fired && !t.audio_checked)
    }

    /// A source whose audio tracks are all tagged with languages, none of them yours, is the wrong one.
    fn note_tracks(&self, tracks: &[Track], preferred: &[String]) -> Option<&'static str> {
        let audio: Vec<&Track> = tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
        if audio.is_empty() {
            return None; // not known yet
        }
        let mut t = self.trouble.lock().ok()?;
        if !t.active || t.fired || t.audio_checked {
            return None;
        }
        // The track list only exists once the stream has opened. A slow server can spend most of the deadline just
        // opening, so give the jump to the resume point and the first picture a fresh full window.
        t.began = Instant::now();
        t.audio_checked = true;
        if preferred.is_empty() {
            return None;
        }
        let wanted: Vec<String> = preferred.iter().flat_map(|l| expand_language(l)).collect();
        let tag = |a: &Track| a.lang.as_deref().map(str::to_ascii_lowercase).filter(|l| !l.is_empty() && l != "und" && l != "zxx");
        let all_tagged = audio.iter().all(|a| tag(a).is_some());
        let any_wanted = audio.iter().filter_map(|a| tag(a)).any(|l| wanted.iter().any(|w| l == *w || l.starts_with(&format!("{w}-"))));
        if all_tagged && !any_wanted {
            t.fired = true;
            return Some("has no audio in your language");
        }
        None
    }

    /// Once a second: a source that hasn't started playing in time counts as trouble.
    fn watchdog(&self) -> Option<&'static str> {
        let mut t = self.trouble.lock().ok()?;
        if t.active && !t.fired && !t.reached_playing && t.began.elapsed() > t.deadline {
            t.fired = true;
            return Some("didn't start in time");
        }
        None
    }

    /// Learn the connection's speed: samples taken while the buffer is low (so the download is running
    /// flat out), one every second. Returns a median to save about every 30 s.
    fn note_speed(&self, bytes_per_sec: i64, buffered_ms: i64) -> Option<f64> {
        if bytes_per_sec < 100_000 || buffered_ms > 20_000 {
            return None; // idle, or the buffer is full and nothing is being fetched
        }
        let mut t = self.speed.lock().ok()?;
        t.samples.push_back(bytes_per_sec as f64 * 8.0 / 1_000_000.0);
        if t.samples.len() > 12 {
            t.samples.pop_front();
        }
        if t.samples.len() < 8 || t.last_saved.is_some_and(|s| s.elapsed() < Duration::from_secs(30)) {
            return None;
        }
        t.last_saved = Some(Instant::now());
        let mut v: Vec<f64> = t.samples.iter().copied().collect();
        v.sort_by(f64::total_cmp);
        // A high sample, not the median: the point is what a source can deliver, not a dip.
        Some(v[(v.len() * 9 / 10).min(v.len() - 1)])
    }

    async fn save_speed(&self, session_median: f64) {
        let prev = self.db(|s| s.get_pref::<ConnectionSpeed>(SPEED_KEY)).await.ok().flatten();
        // Rises quickly when a source does better and falls slowly, so one slow server doesn't drag the
        // estimate down for every other one.
        let mbps = match prev {
            Some(p) if p.mbps > 0.0 => {
                let weight = if session_median > p.mbps { 0.6 } else { 0.15 };
                p.mbps * (1.0 - weight) + session_median * weight
            }
            _ => session_median,
        };
        let _ = self.db(move |s| s.set_pref(SPEED_KEY, &ConnectionSpeed { mbps }, false)).await;
    }

    /// The best other plain web source for the same title, not tried yet. After stalls it prefers a smaller file.
    fn next_alternative(
        &self,
        target: &PlayableRef,
        tried: &HashSet<String>,
        smaller_than: Option<u64>,
        audio_languages: &[String],
    ) -> Option<(String, String)> {
        let cache = self.streams.lock().ok()?;
        let mut alts: Vec<&StreamCacheEntry> = cache
            .values()
            .filter(|e| {
                e.target == *target
                    && e.ranked.playable
                    && matches!(e.ranked.stream.source, StreamSource::Url { .. })
                    && !tried.contains(&e.ranked.id)
                    // not a release labelled for another language, with none of yours
                    && !(!e.ranked.quality.languages.is_empty()
                        && !e.ranked.quality.multi_audio
                        && !audio_languages.is_empty()
                        && !audio_languages.iter().any(|l| e.ranked.quality.languages.contains(l)))
            })
            .collect();
        alts.sort_by_key(|e| std::cmp::Reverse(e.ranked.score));
        let pick = match smaller_than {
            Some(cur) => alts.iter().find(|e| e.ranked.quality.size_bytes.is_some_and(|s| s < cur)).or(alts.first()),
            None => alts.first(),
        };
        pick.map(|e| (e.ranked.id.clone(), stream_label(&e.ranked)))
    }

    /// The connection dropped after playback had been going: try the same source once more, after a short pause,
    /// before giving up on it. A source that never started is a different story (a dead link or an unsupported file),
    /// so that goes straight to switching. Returns whether a retry was made.
    async fn retry_same_source(&self) -> bool {
        let Ok(settings) = self.settings().await else { return false };
        if !settings.auto_switch_source || !self.trouble.lock().is_ok_and(|t| t.reached_playing) {
            return false;
        }
        let Some((id, position_ms)) = self.now_playing.lock().ok().and_then(|np| np.as_ref().map(|n| (n.stream_id.clone(), n.position_ms)))
        else {
            return false;
        };
        {
            let Ok(mut a) = self.auto_switch.lock() else { return false };
            if !a.retried.insert(id.clone()) {
                return false; // already had its second chance
            }
        }
        tracing::info!(position_ms, "playback failed part-way: retrying the same source once");
        tokio::time::sleep(RETRY_PAUSE).await;
        match self.play_inner(&id, false, Some((position_ms - 2_000).max(0))).await {
            Ok(_) => {
                self.emit(AppEvent::Notice { message: "The connection dropped, so Nimbus reconnected and carried on.".into() });
                true
            }
            Err(e) => {
                tracing::info!(error = %e.message, "retry didn't start; switching instead");
                false
            }
        }
    }

    /// Move to the next-best source, keeping the position, and tell the user.
    /// Remember (or, with `None`, forget) which source works for a title.
    async fn set_last_source(&self, target: &PlayableRef, id: Option<String>) {
        let key = last_source_key(target);
        let id = id.unwrap_or_default();
        // Every resume reaches "playing" again, and this is asked every time; only a change is worth a write.
        if let Ok(mut last) = self.last_source_note.lock() {
            if last.as_ref().is_some_and(|(k, v)| *k == key && *v == id) {
                return;
            }
            *last = Some((key.clone(), id.clone()));
        }
        if self.db(move |s| s.set_pref(&key, &LastSource { id }, false)).await.is_err()
            && let Ok(mut last) = self.last_source_note.lock()
        {
            *last = None; // the write didn't land, so let the next event try again
        }
    }

    /// Another profile may have a different source in mind, so what was noted for this one doesn't apply.
    pub(crate) fn forget_last_source_note(&self) {
        if let Ok(mut last) = self.last_source_note.lock() {
            *last = None;
        }
    }

    async fn note_source_worked(&self) {
        let cur = self.now_playing.lock().ok().and_then(|np| np.as_ref().map(|n| (n.target.clone(), n.stream_id.clone())));
        if let Some((target, id)) = cur {
            self.set_last_source(&target, Some(id)).await;
        }
    }

    async fn switch_source(&self, reason: &'static str) {
        let Ok(settings) = self.settings().await else { return };
        if !settings.auto_switch_source {
            return;
        }
        let current =
            self.now_playing.lock().ok().and_then(|np| np.as_ref().map(|n| (n.stream_id.clone(), n.target.clone(), n.position_ms)));
        let Some((current_id, target, position_ms)) = current else { return };
        self.set_last_source(&target, None).await; // this one let us down; don't prefer it next time
        let size = self.trouble.lock().ok().and_then(|t| t.size_bytes);
        let next = {
            let Ok(mut a) = self.auto_switch.lock() else { return };
            if a.switches >= MAX_AUTO_SWITCHES {
                None
            } else {
                a.tried.insert(current_id);
                let found = self.next_alternative(
                    &target,
                    &a.tried,
                    (reason == "kept stalling").then_some(size).flatten(),
                    &settings.audio_languages,
                );
                if found.is_some() {
                    a.switches += 1;
                }
                found
            }
        };
        let Some((next_id, label)) = next else {
            self.emit(AppEvent::Notice { message: format!("This source {reason}, and there's no other one to switch to.") });
            return;
        };
        tracing::info!(reason, to = %label, "switching to another source");
        // A couple of seconds back, so nothing is missed around the switch.
        match self.play_inner(&next_id, false, Some((position_ms - 2_000).max(0))).await {
            Ok(_) => self.emit(AppEvent::Notice { message: format!("That source {reason}, so Nimbus switched to another ({label}).") }),
            Err(e) => self.emit(AppEvent::Notice { message: format!("That source {reason}, and switching failed: {}", e.message) }),
        }
    }
}

/// Consumes player events: keeps `now_playing` current, persists progress on a
/// throttle and on pause/stop/end, and forwards events to the UI. Runs off the
/// player's thread so playback never waits on the database.
pub(crate) fn spawn_event_pump(core: Arc<AppCore>, mut rx: mpsc::UnboundedReceiver<PlayerEvent>) {
    let weak = Arc::downgrade(&core);
    drop(core);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        loop {
            let ev = tokio::select! {
                ev = rx.recv() => match ev {
                    Some(ev) => ev,
                    None => break,
                },
                _ = tick.tick() => {
                    let Some(core) = weak.upgrade() else { break };
                    if let Some(reason) = core.watchdog() {
                        core.switch_source(reason).await;
                    }
                    core.compat_tick().await;
                    continue;
                }
            };
            let Some(core) = weak.upgrade() else { break };
            let mut trouble = None;
            if let PlayerEvent::TracksChanged { tracks } = &ev {
                core.on_tracks_for_delay(tracks);
            }
            if matches!(&ev, PlayerEvent::StateChanged { state: PlaybackState::Playing }) {
                core.compat_mark_playing();
                core.note_source_worked().await;
            }
            match &ev {
                PlayerEvent::StateChanged { state } => trouble = core.note_state(*state),
                PlayerEvent::TracksChanged { tracks } if core.audio_check_pending() => {
                    if let Ok(prefs) = core.settings().await
                        && prefs.auto_switch_source
                    {
                        trouble = core.note_tracks(tracks, &prefs.audio_languages);
                    }
                }
                PlayerEvent::NetStats { bytes_per_sec, buffered_ms } => {
                    if let Some(median) = core.note_speed(*bytes_per_sec, *buffered_ms) {
                        core.save_speed(median).await;
                    }
                }
                _ => {}
            }
            match &ev {
                PlayerEvent::Position { position_ms, duration_ms } => {
                    let save = core
                        .now_playing
                        .lock()
                        .ok()
                        .and_then(|mut np| {
                            let n = np.as_mut()?;
                            n.position_ms = *position_ms;
                            if *duration_ms > 0 {
                                n.duration_ms = *duration_ms;
                            }
                            Some(n.throttle.on_position(*position_ms, n.duration_ms, Instant::now()))
                        })
                        .unwrap_or(false);
                    if save {
                        core.flush_progress(false).await;
                    }
                }
                PlayerEvent::StateChanged { state: PlaybackState::Paused } => core.flush_progress(false).await,
                PlayerEvent::StateChanged { state: PlaybackState::Ended } => {
                    if let Ok(mut np) = core.now_playing.lock()
                        && let Some(n) = np.as_mut()
                        && n.duration_ms <= 0
                    {
                        n.duration_ms = core.player.snapshot().duration_ms;
                    }
                    core.flush_progress(true).await;
                    if let Ok(mut np) = core.now_playing.lock() {
                        *np = None;
                    }
                    let player = core.player.clone();
                    let _ = tokio::task::spawn_blocking(move || player.stop()).await;
                    core.close_torrent().await;
                }
                PlayerEvent::Closed => {
                    let _ = core.stop().await;
                }
                _ => {}
            }
            core.emit(AppEvent::Player { event: ev });
            if let Some(reason) = trouble {
                // A drop part-way through gets one quiet retry; everything else (or a second failure) moves on.
                if !(reason == "couldn't be played" && core.retry_same_source().await) {
                    core.switch_source(reason).await;
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_link_check_that_timed_out_is_explained_in_plain_words() {
        let timed_out = SecurityError::Timeout { url: "https://pengu.uk/direct/x/video.mkv?token=secret".into() };
        let e = link_error("https://pengu.uk/direct/x/video.mkv?token=secret", timed_out);
        assert!(e.message.starts_with("pengu.uk took too long to answer"), "{}", e.message);
        assert!(!e.message.contains("token") && !e.message.contains("video.mkv"), "no address in the message: {}", e.message);
        // Other failures keep their own wording.
        let blocked = link_error("https://x.example/v", SecurityError::HttpStatus { status: 404, url: "u".into() });
        assert!(blocked.message.contains("404"), "{}", blocked.message);
    }

    #[test]
    fn a_source_gets_the_connection_timeout_plus_a_margin_to_start() {
        // The default 30 s timeout gives 40 s: a provider that needs ~27 s to open a stream is no longer abandoned at 25 s.
        assert_eq!(start_deadline(30), Duration::from_secs(40));
        assert!(start_deadline(30) > Duration::from_secs(27));
        // A short timeout never drops below the floor; a long one is respected.
        assert_eq!(start_deadline(5), Duration::from_secs(25));
        assert_eq!(start_deadline(120), Duration::from_secs(130));
    }
    use super::{link_error, primary_then_grace, runtime_minutes, start_deadline};
    use nimbus_security::SecurityError;
    use std::time::{Duration, Instant};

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

    #[test]
    fn runtimes() {
        assert_eq!(runtime_minutes("142 min"), Some(142));
        assert_eq!(runtime_minutes("2h 22min"), Some(142));
        assert_eq!(runtime_minutes("1h"), Some(60));
        assert_eq!(runtime_minutes("45"), Some(45));
        assert_eq!(runtime_minutes("soon"), None);
    }
}
