//! Finding sources and playing them: the source lookup (`sources`), starting and controlling playback (here), noticing
//! trouble and moving to another source (`recovery`), and the loop that handles the player's events (`events`).

mod events;
mod recovery;
mod sources;
mod subtitles;

use crate::catalog::timed;
use crate::settings::expand_language;
use crate::views::{EpisodeOutcome, EpisodeStart, UP_NEXT};
use crate::{
    AppCore, AppError, AppEvent, AppResult, ErrorCode, NextVideo, NowPlayingInfo, PlayerView, ProviderFailure, StreamsView, TorrentRequest,
};
use futures::future::join_all;
use nimbus_domain::{HttpHeader, MediaSummary, PlayableRef, ProgressKey, StreamSource, SubtitleDescriptor};
use nimbus_playback::{ExternalSubtitle, MediaSource, PlaybackState, PlayerEvent, ProgressThrottle, Track, TrackKind};
use nimbus_provider_api::Resource;
use nimbus_security::SecurityError;
use nimbus_stream_resolver::{RankedStream, rank_streams};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashSet, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const PROGRESS_INTERVAL: Duration = Duration::from_secs(10);
const MAX_SUBTITLES_PER_PLAY: usize = 24;
/// How long a source list is reused.
const STREAMS_VIEW_TTL: Duration = Duration::from_secs(60);
/// Shorter peer-discovery deadline used for torrent opens when untried fallback sources exist.
const FAST_TORRENT_OPEN_TIMEOUT: Duration = Duration::from_secs(15);
/// Once the sources are in, how much longer to wait for a slow subtitle add-on before showing them without it.
const SUBTITLES_GRACE: Duration = Duration::from_millis(1500);
/// How long a list with a failed add-on (or no sources) is reused: just long enough that a double click
/// or a second screen asking at the same moment doesn't send the add-ons another round of requests.
const STREAMS_FAILED_TTL: Duration = Duration::from_secs(5);
/// How many sources `play` can find by id. Every list shown refreshes its own, so one still on screen keeps working.
pub(crate) const REMEMBERED_SOURCES: usize = 1_000;
/// How many recent source lists are kept for reuse.
pub(crate) const REMEMBERED_SOURCE_LISTS: usize = 50;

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

pub(crate) use events::spawn_event_pump;
pub(crate) use recovery::{AutoSwitch, SpeedTracker, Trouble, start_deadline};
pub(crate) use subtitles::SubtitleLoad;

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

static RE_HOURS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)\s*h").expect("static regex"));
static RE_MINUTES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)\s*m").expect("static regex"));

/// Minutes from a runtime such as "142 min", "2h 22min" or "1h"; a bare number is minutes.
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
    /// The TV last reported being paused (it says so every couple of seconds).
    pub cast_paused: bool,
    /// When the TV last reported anything, to tell a cast that is under way.
    pub cast_seen: Option<Instant>,
    pub position_ms: i64,
    pub duration_ms: i64,
    /// The play request this belongs to (see `AppCore::play_generation`).
    pub generation: u64,
    /// The player session showing it (`MediaSource::session`).
    pub session: u64,
    /// What the player was given, for casting.
    pub cast: crate::CastTarget,
}

/// The id namespace of a link or magnet played straight from the palette.
const DIRECT_NAMESPACE: &str = "direct";

/// Normalize a BitTorrent v1 info hash (40 ASCII hex chars or 32 RFC 4648 base32 chars)
/// to 40 lowercase hex characters.
fn normalize_btih(s: &str) -> Option<String> {
    match s.len() {
        40 if s.bytes().all(|b| b.is_ascii_hexdigit()) => Some(s.to_ascii_lowercase()),
        32 => {
            use std::fmt::Write;
            let (mut bits, mut n) = (0u64, 0u32);
            let mut out = String::with_capacity(40);
            for b in s.bytes() {
                let v = match b {
                    b'A'..=b'Z' => b - b'A',
                    b'a'..=b'z' => b - b'a',
                    b'2'..=b'7' => b - b'2' + 26,
                    _ => return None,
                };
                bits = (bits << 5) | u64::from(v);
                n += 5;
                if n >= 8 {
                    n -= 8;
                    let _ = write!(&mut out, "{:02x}", (bits >> n) & 0xff);
                }
            }
            Some(out)
        }
        _ => None,
    }
}

/// Turn what was pasted into a source: an http(s) link, or a magnet with a valid info hash. Returns a name to show.
fn parse_direct(raw: &str) -> AppResult<(nimbus_domain::StreamDescriptor, String)> {
    let bad = || AppError::invalid("Paste a web link (http or https) or a magnet link");
    if raw.len() > 4096 {
        return Err(bad());
    }
    let u = url::Url::parse(raw).map_err(|_| bad())?;
    let (source, name) = match u.scheme() {
        "http" | "https" if u.host_str().is_some() => {
            let file = u.path_segments().and_then(|mut s| s.rfind(|p| !p.is_empty())).map(|p| p.to_owned());
            (StreamSource::Url { url: u.to_string() }, file.unwrap_or_else(|| u.host_str().unwrap_or("Link").to_owned()))
        }
        "magnet" => {
            let mut hash = None;
            let mut trackers = Vec::new();
            let mut dn = None;
            for (k, v) in u.query_pairs() {
                match k.as_ref() {
                    "xt" if hash.is_none() => {
                        hash = v.get(..9).filter(|p| p.eq_ignore_ascii_case("urn:btih:")).map(|_| v[9..].to_owned());
                    }
                    "tr" if trackers.len() < 20 => trackers.push(v.into_owned()),
                    "dn" if dn.is_none() => dn = Some(v.into_owned()),
                    _ => {}
                }
            }
            let hash = hash.as_deref().and_then(normalize_btih).ok_or_else(bad)?;
            (StreamSource::Torrent { info_hash: hash, file_idx: None, trackers }, dn.unwrap_or_else(|| "Magnet link".into()))
        }
        _ => return Err(bad()),
    };
    let name: String = name.chars().filter(|c| !c.is_control()).take(200).collect();
    let descriptor = nimbus_domain::StreamDescriptor {
        provider_id: DIRECT_NAMESPACE.into(),
        provider_name: "Pasted link".into(),
        source,
        name: Some(name.clone()),
        description: None,
        filename: Some(name.clone()),
        size_bytes: None,
        binge_group: None,
        headers: Vec::new(),
        expires: false,
        subtitles: Vec::new(),
    };
    Ok((descriptor, name))
}

fn direct_summary(target: &nimbus_domain::PlayableRef, ranked: &RankedStream) -> MediaSummary {
    MediaSummary {
        id: target.id.clone(),
        media_type: target.media_type,
        name: ranked.stream.name.clone().unwrap_or_else(|| "Pasted link".into()),
        poster: None,
        poster_shape: Default::default(),
        release_info: None,
        rating: None,
        genres: Vec::new(),
        description: None,
        provider_id: DIRECT_NAMESPACE.into(),
        alternate_ids: Vec::new(),
        epg_now: None,
        epg_next: None,
    }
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

/// How long a seek may take to show in the player's position, and how close counts as there.
const SEEK_ARRIVES_WITHIN: std::time::Duration = std::time::Duration::from_secs(5);
const SEEK_NEAR_MS: i64 = 3000;

/// Automatically revokes newly registered stream proxy sessions if `play_inner` returns early before committing them.
struct ProxySessionGuard<'a> {
    core: &'a AppCore,
    video_id: Option<u64>,
    subtitle_ids: Vec<u64>,
}

impl<'a> ProxySessionGuard<'a> {
    fn none(core: &'a AppCore) -> Self {
        Self { core, video_id: None, subtitle_ids: Vec::new() }
    }

    fn set(&mut self, id: u64) {
        if let Some(old) = self.video_id.replace(id) {
            self.core.revoke_proxy_session(old);
        }
    }

    fn add_subtitle(&mut self, id: u64) {
        self.subtitle_ids.push(id);
    }

    fn take(&mut self) -> (Option<u64>, Vec<u64>) {
        (self.video_id.take(), std::mem::take(&mut self.subtitle_ids))
    }
}

impl Drop for ProxySessionGuard<'_> {
    fn drop(&mut self) {
        if let Some(id) = self.video_id.take() {
            self.core.revoke_proxy_session(id);
        }
        for id in self.subtitle_ids.drain(..) {
            self.core.revoke_proxy_session(id);
        }
    }
}

impl AppCore {
    /// Play a source previously returned by [`AppCore::streams`].
    pub async fn play(&self, stream_id: &str, from_start: bool) -> AppResult<PlayerView> {
        self.play_from(stream_id, from_start, None).await
    }

    /// Like [`AppCore::play`], but `start_ms` (when given) replaces the saved resume point. This is how the
    /// player's quality picker moves to another source of the same title without losing the place.
    pub async fn play_from(&self, stream_id: &str, from_start: bool, start_ms: Option<i64>) -> AppResult<PlayerView> {
        let start_ms = start_ms.map(|ms| ms.max(0));
        // The user chose this one themselves: start counting automatic switches afresh.
        {
            let mut a = self.auto_switch.lock();
            *a = AutoSwitch::default();
        }
        // A newer choice wins over one still starting (or an automatic switch under way).
        let generation = self.new_play_request();
        let r = self.play_with_startup_fallback(stream_id, from_start, start_ms, generation).await;
        if r.is_err() {
            self.request_came_to_nothing(generation).await;
        }
        r
    }

    /// Play another episode of the series that is playing (`None`: the one after it), preferring a source from the
    /// same binge group, so it matches the current one in release and quality.
    pub async fn play_episode(&self, video_id: Option<String>) -> AppResult<EpisodeStart> {
        let (target, binge_group) = {
            let playing = self.now_playing.lock();
            let n = playing.as_ref().ok_or_else(|| AppError::not_found("Nothing is playing"))?;
            let video_id = video_id
                .or_else(|| n.next_video.as_ref().map(|v| v.id.clone()))
                .ok_or_else(|| AppError::not_found("There is no next episode"))?;
            (PlayableRef { video_id: Some(video_id), ..n.target.clone() }, n.binge_group.clone())
        };
        *self.auto_switch.lock() = AutoSwitch::default();
        // Claimed before the lookup, so that closing the player or choosing something else meanwhile wins.
        let generation = self.new_play_request();
        let found = tokio::select! {
            found = self.streams(target) => found,
            () = self.superseded(generation) => {
                return Ok(EpisodeStart { outcome: EpisodeOutcome::Superseded, player: self.player_view() });
            }
        };
        let pick = found.map(|view| {
            let playable = || view.streams.iter().filter(|s| s.playable);
            let same = binge_group.and_then(|g| playable().find(|s| s.stream.binge_group.as_ref() == Some(&g)));
            same.or_else(|| playable().next()).map(|s| s.id.clone())
        });
        let started = match pick {
            Ok(Some(id)) => self.play_with_startup_fallback(&id, false, None, generation).await.map(Some),
            Ok(None) => Ok(None),
            Err(e) => Err(e),
        };
        if !matches!(started, Ok(Some(_))) {
            self.request_came_to_nothing(generation).await;
        }
        Ok(match started? {
            Some(player) if self.is_current_request(generation) => EpisodeStart { outcome: EpisodeOutcome::Started, player },
            Some(player) => EpisodeStart { outcome: EpisodeOutcome::Superseded, player },
            None => EpisodeStart { outcome: EpisodeOutcome::NoSource, player: self.player_view() },
        })
    }

    /// Look up the next episode's sources ahead of time (they are kept for a minute), so that moving on to it doesn't
    /// wait on the add-ons. A failure shows when it is played.
    pub async fn prefetch_next_episode(&self) {
        let target = self.now_playing.lock().as_ref().and_then(|n| {
            let next = n.next_video.as_ref()?;
            Some(PlayableRef { video_id: Some(next.id.clone()), ..n.target.clone() })
        });
        if let Some(target) = target
            && let Err(e) = self.streams(target).await
        {
            tracing::debug!("next episode's sources not fetched ahead: {}", e.message);
        }
    }

    /// A request that started nothing: unless something newer came in, what was playing carries on, so it is the current
    /// request again (or it would no longer be retried or switched when it runs into trouble).
    pub(crate) async fn request_came_to_nothing(&self, generation: u64) {
        if !self.is_current_request(generation) {
            return;
        }
        let nothing_playing = match self.now_playing.lock().as_mut() {
            Some(n) => {
                n.generation = generation;
                false
            }
            None => true,
        };
        // Stopped (or ended) while this was starting: that left the torrent to whatever would play next.
        if nothing_playing {
            self.close_torrent().await;
        }
    }

    /// Count a new request to play (or stop). Whatever was asked for before gives way to it, at once.
    fn new_play_request(&self) -> u64 {
        let mut now = 0;
        self.play_generation.send_modify(|g| {
            *g += 1;
            now = *g;
        });
        now
    }

    fn is_current_session(&self, session: u64) -> bool {
        self.player_session.load(Ordering::SeqCst) == session
    }

    pub(crate) fn is_current_request(&self, generation: u64) -> bool {
        *self.play_generation.borrow() == generation
    }

    /// Resolves once something newer than `generation` has been asked for.
    async fn superseded(&self, generation: u64) {
        let mut rx = self.play_generation.subscribe();
        // Fails only when the sender is gone, and `self` holds it.
        let _ = rx.wait_for(|g| *g != generation).await;
    }

    /// Start `stream_id`; if it fails to open for a recoverable source reason (dead torrent swarm, link timeout,
    /// HTTP 404/5xx, insufficient disk space for that file), automatically try the next-best untried source up to
    /// `MAX_AUTO_SWITCHES` when `auto_switch_source` is on and the device is online.
    async fn play_with_startup_fallback(
        &self,
        stream_id: &str,
        from_start: bool,
        start_override: Option<i64>,
        generation: u64,
    ) -> AppResult<PlayerView> {
        let first_err = match self.play_inner(stream_id, from_start, start_override, generation).await {
            Ok(view) => return Ok(view),
            Err((err, false)) => return Err(err),
            Err((err, true)) => err,
        };
        if !self.is_current_request(generation) {
            return Ok(self.player_view());
        }
        let target = {
            let cache = self.streams.lock();
            cache.get(stream_id).map(|e| e.target.clone())
        };
        let Some(target) = target.filter(|t| t.id.namespace() != DIRECT_NAMESPACE) else {
            return Err(first_err);
        };
        let Ok(settings) = self.settings().await else {
            return Err(first_err);
        };
        if !settings.auto_switch_source || !*self.online.borrow() {
            return Err(first_err);
        }
        self.set_last_source(&target, None).await;
        if !self.is_current_request(generation) {
            return Ok(self.player_view());
        }
        self.auto_switch.lock().tried.insert(stream_id.to_owned());
        let allow_torrents = settings.torrent_enabled && self.torrent_backend().is_some();
        let mut last_err = first_err;
        loop {
            let next = {
                let mut a = self.auto_switch.lock();
                if a.switches >= AutoSwitch::max_auto_switches() {
                    None
                } else {
                    let found = self.next_alternative(&target, &a.tried, None, &settings.audio_languages, allow_torrents);
                    if let Some((id, _)) = &found {
                        a.switches += 1;
                        a.tried.insert(id.clone());
                    }
                    found
                }
            };
            let Some((next_id, label)) = next else {
                return Err(last_err);
            };
            tracing::info!(from = stream_id, to = %label, error = %last_err.message, "startup failed; trying another source");
            match self.play_inner(&next_id, from_start, start_override, generation).await {
                Ok(view) => {
                    if self.is_current_request(generation) {
                        self.emit(AppEvent::Notice {
                            message: format!("That source couldn't be opened, so Nimbus switched to another ({label})."),
                        });
                    }
                    return Ok(view);
                }
                Err((err, false)) => {
                    if !self.is_current_request(generation) {
                        return Ok(self.player_view());
                    }
                    return Err(err);
                }
                Err((err, true)) => {
                    if !self.is_current_request(generation) {
                        return Ok(self.player_view());
                    }
                    last_err = err;
                }
            }
        }
    }

    /// `start_override` (ms) replaces the saved resume point, for switching source mid-episode.
    ///
    /// `generation` is which request this is, read when it was decided on (not when it gets here, which can be after a
    /// pause). Anything that calls `play` or `stop` afterwards moves the counter on, and this one then gives way instead
    /// of starting a player over the newer choice.
    ///
    /// The `bool` alongside an error indicates whether the failure is source-specific and recoverable via auto-switch.
    pub(crate) async fn play_inner(
        &self,
        stream_id: &str,
        from_start: bool,
        start_override: Option<i64>,
        generation: u64,
    ) -> Result<PlayerView, (AppError, bool)> {
        // One start-up at a time: two at once would each create a player, and the one replaced last would keep
        // playing with nothing left that can stop it (and each would close the other's torrent).
        let _one_at_a_time = self.play_lock.lock().await;
        if !self.is_current_request(generation) {
            return Ok(self.player_view());
        }
        let (target, ranked, extra, video_title) = {
            let cache = self.streams.lock();
            let e = cache
                .get(stream_id)
                .ok_or_else(|| (AppError::not_found("That source is no longer available; reload the sources"), false))?;
            (e.target.clone(), e.ranked.clone(), e.extra_subtitles.clone(), e.video_title.clone())
        };
        if !ranked.playable {
            return Err((
                AppError::new(
                    ErrorCode::Blocked,
                    ranked.unsupported_reason.clone().unwrap_or_else(|| "This source can't be played".into()),
                ),
                false,
            ));
        }
        // One copy of the settings for the whole start-up (the link check, the torrent choices and the player tuning all
        // use it), so a change saved part-way through can't give them different answers.
        let settings = self.settings().await.map_err(|e| (e, false))?;
        // Whatever was streaming before (a torrent's data) stays until the new source has been handed to the player,
        // so a switch that can't start leaves the old picture playing.
        let mut proxy_guard = ProxySessionGuard::none(self);
        let (play_url, play_headers, cast_url, cast_headers) = match &ranked.stream.source {
            StreamSource::Url { url } => {
                let headers: Vec<(String, String)> = ranked.stream.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect();
                // Follow and validate redirects ourselves; the player gets a loopback capability URL through StreamProxy.
                let checked = Instant::now();
                // Some providers resolve the real address on demand and need well over 20 s when busy, so the check gets
                // the same allowance as a source gets to start (the connection time-out setting plus a margin).
                let link_timeout = start_deadline(settings.network_timeout_secs);
                let resolved = tokio::select! {
                    biased;
                    // Don't hold a newer choice up until this link times out.
                    _ = self.superseded(generation) => return Ok(self.player_view()),
                    r = self.http.resolve_playback(url, &headers, Some(link_timeout)) => r.map_err(|e| (link_error(url, e), true))?,
                };
                tracing::info!(ms = checked.elapsed().as_millis() as u64, "play: link checked");
                // Only the headers that may go to where the link ended up: credentials meant for the provider's own
                // origin were dropped if a redirect left it, and the proxy/cast mustn't send them there either.
                let kept: Vec<HttpHeader> = ranked
                    .stream
                    .headers
                    .iter()
                    .filter(|h| resolved.headers.iter().any(|(k, _)| k.eq_ignore_ascii_case(&h.name)))
                    .cloned()
                    .collect();
                let proxy = self.ensure_stream_proxy().await.map_err(|e| (e, false))?;
                let session = proxy.register(resolved.url.clone(), resolved.headers.clone()).map_err(|e| (link_error(url, e), true))?;
                proxy_guard.set(session.id);
                // Hand the loopback proxy URL (with no raw upstream headers) to libmpv/ExoPlayer, while keeping
                // the validated upstream URL and headers for LAN casting.
                (session.url, Vec::new(), resolved.url.to_string(), kept)
            }
            StreamSource::Torrent { info_hash, file_idx, trackers } => {
                if !settings.torrent_enabled {
                    return Err((AppError::new(ErrorCode::Player, "Torrent streaming is turned off in Settings"), false));
                }
                self.ensure_torrent().await;
                let backend = match self.torrent_backend() {
                    Some(b) => b,
                    None => {
                        let err = match self.torrent_start_error() {
                            Some(reason) => AppError::new(ErrorCode::Blocked, reason),
                            None => AppError::new(ErrorCode::Player, "Torrent streaming isn't available in this build"),
                        };
                        return Err((err, false));
                    }
                };
                // The engine announces to trackers itself, so they go through the same network policy as add-on URLs.
                let trackers = self.http.allowed_trackers(trackers).await;
                let fast_fail = settings.auto_switch_source
                    && *self.online.borrow()
                    && target.id.namespace() != DIRECT_NAMESPACE
                    && self.has_untried_alternative(&target, stream_id, &settings);
                let mut opening = backend.open(TorrentRequest {
                    info_hash: info_hash.clone(),
                    file_idx: *file_idx,
                    trackers,
                    profile: settings.torrent_profile,
                    open_timeout: fast_fail.then_some(FAST_TORRENT_OPEN_TIMEOUT),
                    cache_budget_bytes: settings.torrent_cache_budget_bytes(),
                });
                let opened = tokio::select! {
                    // The open goes first, so that it is under way (and can be called off) before giving up on it.
                    biased;
                    r = &mut opening => {
                        // The engine was cut off under it (the VPN dropped): no other source instead.
                        if !self.torrent_backend().is_some_and(|c| Arc::ptr_eq(&c, &backend)) {
                            let reason = self.torrent_start_error().unwrap_or_else(|| "The torrent engine was stopped".into());
                            return Err((AppError::new(ErrorCode::Blocked, reason), false));
                        }
                        r.map_err(|m| (AppError::new(ErrorCode::Player, m), true))?
                    }
                    _ = self.superseded(generation) => {
                        // Not dropped part-way: the engine has a half-added torrent to clean up.
                        backend.cancel_open();
                        if opening.await.is_ok() {
                            self.close_torrent().await; // it had just finished, and nothing will play it
                        }
                        return Ok(self.player_view());
                    }
                };
                // The engine serves this on loopback itself, so the network policy (which is about add-on-supplied URLs) doesn't apply.
                (opened.url.clone(), Vec::new(), opened.url, Vec::new())
            }
            _ => return Err((AppError::new(ErrorCode::Player, "This source can't be played"), false)),
        };

        let policy = self.policy.read().map(|p| p.clone()).unwrap_or_default();
        let provider_names: std::collections::HashMap<String, String> =
            self.enabled_providers().iter().map(|p| (p.provider_id().to_owned(), p.manifest().name.clone())).collect();
        let mut subtitles: Vec<ExternalSubtitle> = ranked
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
                headers: s.headers.clone(),
            })
            .collect();
        // Usually they are fetched once the video is on its way, so that no subtitle host can hold it up.
        let mut subtitles_later = Vec::new();
        if self.player.adds_subtitles_while_playing() {
            subtitles_later = std::mem::take(&mut subtitles);
        } else if !subtitles.is_empty() {
            // This player fetches them itself (e.g. Media3 ExoPlayer). Resolve redirects through SafeHttpClient and
            // proxy every external subtitle through StreamProxy so the player never opens raw upstream URLs or sends
            // credentials directly. Ones that fail are dropped (a missing subtitle must never block playback).
            let proxy = self.ensure_stream_proxy().await.map_err(|e| (e, false))?;
            let http = &self.http;
            let checks = join_all(subtitles.into_iter().map(|s| {
                let proxy = proxy.clone();
                async move {
                    let sub_headers: Vec<(String, String)> = s.headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect();
                    let r = http.resolve_playback(&s.url, &sub_headers, Some(std::time::Duration::from_secs(8))).await.ok()?;
                    let session = proxy.register(r.url, r.headers).ok()?;
                    Some((session.id, ExternalSubtitle { url: session.url, headers: Vec::new(), ..s }))
                }
            }));
            let proxied: Vec<(u64, ExternalSubtitle)> = tokio::select! {
                r = checks => r.into_iter().flatten().collect(),
                // The check further down gives way (and closes the torrent, if there is one).
                _ = self.superseded(generation) => Vec::new(),
            };
            subtitles = proxied
                .into_iter()
                .map(|(sid, sub)| {
                    proxy_guard.add_subtitle(sid);
                    sub
                })
                .collect();
        }

        let summary = if target.id.namespace() == DIRECT_NAMESPACE {
            direct_summary(&target, &ranked)
        } else {
            self.summary_for(if target.video_id.is_some() { nimbus_domain::MediaType::Series } else { target.media_type }, &target.id)
                .await
                .map_err(|e| (e, false))?
        };
        let key = ProgressKey { media_id: target.id.clone(), video_id: target.video_id.clone().unwrap_or_default() };
        let start_ms = if from_start {
            None
        } else if let Some(at) = start_override {
            Some(at)
        } else {
            let k = key.clone();
            self.pdb(move |s| s.get_progress(&k)).await.map_err(|e| (e, false))?.and_then(|p| p.resume_position_ms())
        };
        let title = match &video_title {
            Some(v) => format!("{} — {v}", summary.name),
            None => summary.name.clone(),
        };
        let cast = crate::CastTarget {
            url: cast_url,
            headers: cast_headers.iter().map(|h| (h.name.clone(), h.value.clone())).collect(),
            torrent: matches!(ranked.stream.source, StreamSource::Torrent { .. }),
            file_name: ranked.stream.filename.clone(),
        };
        let mut source = MediaSource {
            url: play_url,
            headers: play_headers,
            title,
            start_ms,
            subtitles,
            audio_languages: settings.audio_languages.iter().flat_map(|l| expand_language(l)).collect(),
            subtitle_languages: settings.subtitle_languages.iter().flat_map(|l| expand_language(l)).collect(),
            tuning: settings.tuning(),
            dolby_vision: ranked.quality.dolby_vision,
            session: 0, // numbered below, once it is certain to go to the player
        };

        // The slow part (the link check, finding torrent peers) is over: if something newer was asked for meanwhile,
        // give way to it rather than start this one.
        if !self.is_current_request(generation) {
            tracing::info!("play: a newer request came in while this one was starting; dropping it");
            if matches!(ranked.stream.source, StreamSource::Torrent { .. }) {
                self.close_torrent().await;
            }
            return Ok(self.player_view());
        }

        // Save where the previous session got to before replacing it.
        self.flush_progress(false).await;

        // From here on, whatever the player still has to say about the previous source is ignored.
        source.session = self.player_session.fetch_add(1, Ordering::SeqCst) + 1;
        self.cancel_subtitles();
        let (session, subtitle_languages) = (source.session, source.subtitle_languages.clone());
        let label = stream_label(&ranked);
        let next_video = self.next_video(&target);
        let watch_trouble = target.id.namespace() != DIRECT_NAMESPACE
            && matches!(ranked.stream.source, StreamSource::Url { .. } | StreamSource::Torrent { .. });
        let measure_speed = matches!(ranked.stream.source, StreamSource::Url { .. });
        *self.now_playing.lock() = Some(NowPlaying {
            summary,
            target,
            video_title,
            stream_id: stream_id.to_owned(),
            stream_label: label,
            provider_name: ranked.stream.provider_name.clone(),
            binge_group: ranked.stream.binge_group.clone(),
            next_video,
            throttle: ProgressThrottle::new(PROGRESS_INTERVAL),
            cast_paused: false,
            cast_seen: None,
            position_ms: start_ms.unwrap_or(0),
            duration_ms: 0,
            generation,
            session: source.session,
            cast,
        });

        {
            let mut t = self.trouble.lock();
            *t = Trouble::new(watch_trouble, measure_speed, ranked.quality.size_bytes, start_deadline(settings.network_timeout_secs));
        }
        self.forget_subtitle_language();
        self.reset_speed_samples();
        self.compat_reset();
        let (committed_proxy_id, committed_sub_proxy_ids) = proxy_guard.take();
        self.replace_active_proxy_sessions(committed_proxy_id, committed_sub_proxy_ids);
        let is_torrent = matches!(ranked.stream.source, StreamSource::Torrent { .. });
        let player = self.player.clone();
        let volume = *self.session_volume.lock();
        let handed_over = Instant::now();
        let r = tokio::task::spawn_blocking(move || -> Result<(), nimbus_playback::PlayerError> {
            player.prepare(source)?;
            // Start at the volume last chosen in this session rather than the player's default.
            if let Some(v) = volume {
                let _ = player.set_volume(v);
            }
            Ok(())
        })
        .await
        .map_err(|e| (AppError::new(ErrorCode::Player, e.to_string()), false))?;
        tracing::info!(ms = handed_over.elapsed().as_millis() as u64, "play: player started loading");
        if let Err(e) = r {
            let recoverable = !matches!(e, nimbus_playback::PlayerError::Unavailable(_));
            {
                let mut np = self.now_playing.lock();
                *np = None;
            }
            self.revoke_active_proxy();
            self.close_torrent().await;
            return Err((e.into(), recoverable));
        }
        // Stop, or a newer choice, can also come in while the player is opening (seconds, on a slow server). Stop has
        // then told the player already, perhaps before it had this source, so take it back.
        if !self.is_current_request(generation) {
            tracing::info!("play: a newer request came in while the player was opening this one; stopping it");
            self.stop_player().await.map_err(|e| (e, false))?;
            return Ok(self.player_view());
        }
        self.load_subtitles(session, subtitles_later, &subtitle_languages);
        // The player has the new source: whatever streamed before is done with.
        if is_torrent {
            if let Some(b) = self.torrent_backend() {
                b.finish_switch().await;
            }
        } else {
            self.close_torrent().await;
        }
        Ok(self.player_view())
    }

    /// Play a link or magnet the user pasted (the command palette). It goes through the same checks as any source:
    /// only http(s) links and magnets are accepted, the link is resolved through the network policy when playback starts,
    /// and torrents need the engine to be on. It has no title behind it, so no progress or history is saved.
    pub async fn play_direct(&self, source: &str) -> AppResult<PlayerView> {
        let source = source.trim();
        let (descriptor, name) = parse_direct(source)?;
        let settings = self.settings().await?;
        let mut ranking = settings.ranking();
        ranking.capabilities.torrent = self.torrent_active();
        let ranked = nimbus_stream_resolver::rank_streams(vec![descriptor], &ranking)
            .into_iter()
            .next()
            .ok_or_else(|| AppError::invalid("That can't be played"))?;
        let value = match &ranked.stream.source {
            StreamSource::Torrent { info_hash, .. } => info_hash.clone(),
            _ => {
                use std::hash::{Hash, Hasher};
                let mut h = std::collections::hash_map::DefaultHasher::new();
                source.hash(&mut h);
                format!("{:016x}", h.finish())
            }
        };
        let target = nimbus_domain::PlayableRef {
            media_type: nimbus_domain::MediaType::Movie,
            id: nimbus_domain::MediaId::new(DIRECT_NAMESPACE, &value).map_err(|e| AppError::invalid(e.to_string()))?,
            video_id: None,
        };
        let id = ranked.id.clone();
        self.streams.lock().insert(
            id.clone(),
            StreamCacheEntry { target, ranked: Arc::new(ranked), extra_subtitles: Arc::new(Vec::new()), video_title: Some(name) },
        );
        self.play_from(&id, true, None).await
    }

    /// Where the current video comes from, for casting it to another device.
    pub fn cast_target(&self) -> AppResult<crate::CastTarget> {
        self.now_playing.lock().as_ref().map(|n| n.cast.clone()).ok_or_else(|| AppError::not_found("Nothing is playing"))
    }

    /// The playing video's address for casting, checked again now: through the network policy, redirects included, so
    /// the page can't point a cast at anything the player itself couldn't open. A torrent's own loopback address is
    /// the one thing allowed to stay local.
    pub async fn cast_media(&self) -> AppResult<crate::CastMedia> {
        let (target, playback) = self
            .now_playing
            .lock()
            .as_ref()
            .map(|n| (n.cast.clone(), n.session))
            .ok_or_else(|| AppError::not_found("Nothing is playing"))?;
        if target.torrent {
            let local = url::Url::parse(&target.url)
                .ok()
                .filter(|u| matches!(u.scheme(), "http") && matches!(u.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")));
            if local.is_none() {
                return Err(AppError::new(ErrorCode::Player, "That torrent address isn't local"));
            }
            return Ok(crate::CastMedia { url: target.url, headers: Vec::new(), torrent: true, file_name: target.file_name, playback });
        }
        let headers: Vec<(String, String)> = target.headers.into_iter().collect();
        let resolved = self
            .http
            .resolve_playback(&target.url, &headers, Some(Duration::from_secs(15)))
            .await
            .map_err(|e| link_error(&target.url, e))?;
        Ok(crate::CastMedia {
            url: resolved.url.to_string(),
            headers: resolved.headers,
            torrent: false,
            file_name: target.file_name,
            playback,
        })
    }

    /// What is being watched on a TV counts like watching it here: it goes down the same throttled path into history
    /// and sync. `playback` is the [`crate::CastMedia`] it came from, so a report about a title since replaced here is
    /// dropped. The length known from playing it here is kept; the TV's is for when there is none (a stream being
    /// converted for the TV doesn't know its own).
    pub async fn cast_progress(&self, playback: u64, position_ms: i64, duration_ms: i64, state: crate::CastPlayback) {
        let save = self.now_playing.lock().as_mut().filter(|n| n.session == playback).and_then(|n| {
            if n.duration_ms <= 0 {
                n.duration_ms = duration_ms;
            }
            if state == crate::CastPlayback::Finished {
                // A converted stream that broke off also reads as finished: only near the end is it the end.
                let ended = n.position_ms >= n.duration_ms - n.duration_ms / 10;
                if ended {
                    n.position_ms = n.duration_ms;
                }
                return Some(true);
            }
            n.cast_seen = Some(Instant::now());
            n.position_ms = position_ms;
            let due = n.throttle.on_position(position_ms, n.duration_ms, Instant::now());
            let paused = state == crate::CastPlayback::Paused;
            let just_paused = paused && !n.cast_paused;
            n.cast_paused = paused;
            (due || just_paused).then_some(just_paused)
        });
        match save {
            Some(true) => self.flush_progress(false).await,
            Some(false) => self.checkpoint_progress().await,
            None => {}
        }
    }

    /// The text of a subtitle to cast. Only one the player itself loaded (a file or link it was handed, as the track
    /// list shows) is read, and at most `MAX_CAST_SUBTITLE` bytes of it: a request for any other path or address is
    /// refused, so the page can't use a cast to read files or reach the network.
    pub async fn cast_subtitle(&self, source: &str) -> AppResult<String> {
        const MAX_CAST_SUBTITLE: usize = 2 * 1024 * 1024;
        let loaded = self
            .player
            .snapshot()
            .tracks
            .iter()
            .any(|t| matches!(t.kind, TrackKind::Subtitle) && t.external && t.source.as_deref() == Some(source));
        if !loaded {
            return Err(AppError::new(ErrorCode::Player, "That subtitle isn't one the player loaded"));
        }
        let bytes = if source.starts_with("http://") || source.starts_with("https://") {
            self.http.fetch(source, MAX_CAST_SUBTITLE).await.map_err(|e| link_error(source, e))?.bytes
        } else {
            use tokio::io::AsyncReadExt;
            let file = tokio::fs::File::open(source)
                .await
                .map_err(|e| AppError::new(ErrorCode::Player, format!("Couldn't read the subtitle file: {e}")))?;
            let mut buf = Vec::new();
            file.take(MAX_CAST_SUBTITLE as u64 + 1)
                .read_to_end(&mut buf)
                .await
                .map_err(|e| AppError::new(ErrorCode::Player, format!("Couldn't read the subtitle file: {e}")))?;
            if buf.len() > MAX_CAST_SUBTITLE {
                return Err(AppError::new(ErrorCode::Player, "That subtitle file is too large to cast"));
            }
            buf
        };
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// The checked HTTP client, for the cast bridge to relay a video through.
    pub fn safe_http(&self) -> nimbus_security::SafeHttpClient {
        self.http.clone()
    }

    pub fn player_view(&self) -> PlayerView {
        let (now_playing, is_torrent) = match self.now_playing.lock().as_ref() {
            Some(n) => (
                Some(NowPlayingInfo {
                    summary: n.summary.clone(),
                    binge_group: n.binge_group.clone(),
                    next_video: n.next_video.clone(),
                    video_id: n.target.video_id.clone(),
                    video_title: n.video_title.clone(),
                    stream_id: n.stream_id.clone(),
                    stream_label: n.stream_label.clone(),
                    provider_name: n.provider_name.clone(),
                    up_next: UP_NEXT,
                }),
                n.cast.torrent,
            ),
            None => (None, false),
        };
        let mut snapshot = self.player.snapshot();
        if is_torrent {
            if let Some(sw) = self.torrent_backend().and_then(|b| b.swarm_stats()) {
                snapshot.swarm_peers = Some(sw.connected_peers);
                snapshot.swarm_seen_peers = Some(sw.seen_peers);
                snapshot.net_bytes_per_sec = sw.download_bytes_per_sec.min(i64::MAX as u64) as i64;
            }
        } else if let Some(rate) = self.proxy_bytes_per_sec()
            && (rate > 0 || snapshot.net_bytes_per_sec == 0)
        {
            snapshot.net_bytes_per_sec = rate.min(i64::MAX as u64) as i64;
        }
        let chapters = snapshot.chapters.clone();
        PlayerView { snapshot, now_playing, chapters }
    }

    /// Persist the position where playback paused, stopped or ended: screens reload and it syncs at once. `ended`
    /// marks the item finished.
    pub(crate) async fn flush_progress(&self, ended: bool) {
        if self.save_progress(ended).await {
            self.emit(AppEvent::LibraryChanged);
            self.sync_poke();
        }
    }

    /// Persist the position while playing, against a crash or a power cut. It happens every few seconds, so it doesn't
    /// start a sync (the regular one picks it up) or make every screen reload.
    pub(crate) async fn checkpoint_progress(&self) {
        if self.save_progress(false).await {
            self.emit(AppEvent::ProgressChanged);
        }
    }

    /// Whether anything was saved.
    async fn save_progress(&self, ended: bool) -> bool {
        let job = self.now_playing.lock().as_mut().and_then(|n| {
            // A link or magnet pasted into the palette isn't a title: nothing of it goes into the library or history.
            if n.target.id.namespace() == DIRECT_NAMESPACE {
                return None;
            }
            let (pos, dur) = if ended && n.duration_ms > 0 {
                (n.duration_ms, n.duration_ms)
            } else {
                // A position past the end (a late tick after the last frame) is saved as the end.
                (n.position_ms.min(n.duration_ms), n.duration_ms)
            };
            if dur <= 0 || pos <= 0 {
                return None;
            }
            n.throttle.mark(pos, Instant::now());
            Some((n.summary.clone(), n.target.video_id.clone().unwrap_or_default(), n.video_title.clone(), pos, dur))
        });
        if let Some((summary, vid, vtitle, pos, dur)) = job {
            let watched_percent = self.settings().await.map_or(nimbus_domain::DEFAULT_WATCHED_PERCENT, |s| s.watched_percent);
            match self.pdb(move |s| s.save_progress_at(&summary, &vid, vtitle.as_deref(), pos, dur, watched_percent)).await {
                Ok(_) => return true,
                Err(e) => tracing::warn!("progress not saved: {e}"),
            }
        }
        false
    }

    pub async fn stop(&self) -> AppResult<()> {
        // A source still starting shouldn't begin playing after this.
        let generation = self.new_play_request();
        self.flush_progress(false).await;
        // Cleared before the player is told, which can take a while: something picked meanwhile must not be cleared.
        {
            let mut np = self.now_playing.lock();
            *np = None;
        }
        let stopped = self.tell_player_to_stop().await;
        // The rest happens even if the player failed to stop, or the app would go on showing (and downloading) it.
        if self.is_current_request(generation) {
            self.presence_sync(Some(PlaybackState::Idle), true).await;
            self.revoke_active_proxy();
            self.close_torrent().await;
        }
        stopped
    }

    async fn tell_player_to_stop(&self) -> AppResult<()> {
        self.cancel_subtitles();
        let player = self.player.clone();
        Ok(tokio::task::spawn_blocking(move || player.stop()).await.map_err(|e| AppError::new(ErrorCode::Player, e.to_string()))??)
    }

    /// Stop what this play request handed to the player. Only while holding `play_lock`, so it can't be anyone else's.
    pub(crate) async fn stop_player(&self) -> AppResult<()> {
        {
            let mut np = self.now_playing.lock();
            *np = None;
        }
        let stopped = self.tell_player_to_stop().await;
        self.revoke_active_proxy();
        self.close_torrent().await;
        stopped
    }

    pub fn pause(&self) -> AppResult<()> {
        Ok(self.player.pause()?)
    }
    pub fn resume_playback(&self) -> AppResult<()> {
        Ok(self.player.play()?)
    }
    pub fn seek(&self, position_ms: i64) -> AppResult<()> {
        let position_ms = position_ms.max(0);
        {
            let mut t = self.trouble.lock();
            t.last_seek = Some(Instant::now());
            t.seek_target = Some(position_ms);
        }
        Ok(self.player.seek(position_ms)?)
    }
    /// Skip forwards or back. Quick presses add up: until the player reports arriving, the next one counts from
    /// where the last was headed.
    pub fn seek_by(&self, delta_ms: i64) -> AppResult<()> {
        let snapshot = self.player.snapshot();
        let target = {
            let mut t = self.trouble.lock();
            let from = match (t.seek_target, t.last_seek) {
                (Some(to), Some(at)) if at.elapsed() < SEEK_ARRIVES_WITHIN && (snapshot.position_ms - to).abs() > SEEK_NEAR_MS => to,
                _ => snapshot.position_ms,
            };
            // Stop just short of the end, so skipping forward doesn't finish the video.
            let end = if snapshot.duration_ms > 0 { (snapshot.duration_ms - 1000).max(0) } else { i64::MAX };
            let target = from.saturating_add(delta_ms).clamp(0, end);
            t.last_seek = Some(Instant::now());
            t.seek_target = Some(target);
            target
        };
        Ok(self.player.seek(target)?)
    }
    pub fn select_audio_track(&self, id: i64) -> AppResult<()> {
        Ok(self.player.select_audio_track(id)?)
    }
    pub fn select_subtitle_track(&self, id: Option<i64>) -> AppResult<()> {
        self.note_subtitle_choice();
        Ok(self.player.select_subtitle_track(id)?)
    }
    /// Shift the subtitles, and remember it if the setting says so (which writes to the database on the calling thread).
    pub fn set_subtitle_delay(&self, ms: i64) -> AppResult<()> {
        self.shift_subtitles(ms)?;
        self.note_manual_delay(ms);
        Ok(())
    }
    /// [`Self::set_subtitle_delay`] for async code: the database write runs on the blocking pool.
    pub(crate) async fn set_subtitle_delay_async(&self, ms: i64) -> AppResult<()> {
        self.shift_subtitles(ms)?;
        self.note_manual_delay_async(ms).await;
        Ok(())
    }
    fn shift_subtitles(&self, ms: i64) -> AppResult<()> {
        if ms.abs() > 600_000 {
            return Err(AppError::invalid("Subtitle delay is limited to ±10 minutes"));
        }
        Ok(self.player.set_subtitle_delay(ms)?)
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
        if !v.is_finite() {
            return Err(AppError::invalid("Volume must be a number"));
        }
        // The same range the players accept (libmpv goes to 130%).
        let v = v.clamp(0.0, 130.0);
        *self.session_volume.lock() = Some(v);
        Ok(self.player.set_volume(v)?)
    }
    pub fn set_muted(&self, m: bool) -> AppResult<()> {
        Ok(self.player.set_muted(m)?)
    }
}

#[cfg(test)]
mod tests {
    use super::{link_error, runtime_minutes, start_deadline};
    use nimbus_security::SecurityError;
    use std::time::Duration;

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

    #[test]
    fn runtimes() {
        assert_eq!(runtime_minutes("142 min"), Some(142));
        assert_eq!(runtime_minutes("2h 22min"), Some(142));
        assert_eq!(runtime_minutes("1h"), Some(60));
        assert_eq!(runtime_minutes("45"), Some(45));
        assert_eq!(runtime_minutes("soon"), None);
    }

    #[test]
    fn direct_links_accept_only_web_links_and_valid_magnets() {
        use super::parse_direct;
        use nimbus_domain::StreamSource;
        let (d, name) = parse_direct("https://cdn.example.com/a/Movie.2020.mkv?x=1").unwrap();
        assert!(matches!(d.source, StreamSource::Url { .. }));
        assert_eq!(name, "Movie.2020.mkv");
        let hash = "0123456789abcdef0123456789ABCDEF01234567";
        let (d, name) = parse_direct(&format!("magnet:?xt=urn:btih:{hash}&dn=Some+Film&tr=udp%3A%2F%2Ft.example%3A80")).unwrap();
        match d.source {
            StreamSource::Torrent { info_hash, trackers, .. } => {
                assert_eq!(info_hash, hash.to_ascii_lowercase());
                assert_eq!(trackers.len(), 1);
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(name, "Some Film");
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "ftp://x/y",
            "magnet:?xt=urn:btih:zz",
            "magnet:?xt=urn:btih:ABCDEFGHIJKLMNOPQRSTUVWXYZ234561", // '1' is not valid RFC 4648 base32
            "magnet:?dn=x",
            "not a url",
            "",
        ] {
            assert!(parse_direct(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn parse_direct_normalizes_base32_btih_to_40_char_lowercase_hex() {
        use super::parse_direct;
        use nimbus_domain::StreamSource;

        let (d_zero, _) = parse_direct("magnet:?xt=urn:btih:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA&dn=Zero").unwrap();
        assert!(matches!(d_zero.source, StreamSource::Torrent { ref info_hash, .. } if info_hash == &"0".repeat(40)));

        let (d_ff, _) = parse_direct("magnet:?xt=URN:BTIH:77777777777777777777777777777777").unwrap();
        assert!(matches!(d_ff.source, StreamSource::Torrent { ref info_hash, .. } if info_hash == &"f".repeat(40)));

        let (d_upper, _) = parse_direct("magnet:?xt=urn:btih:ABCDEFGHIJKLMNOPQRSTUVWXYZ234567").unwrap();
        let (d_lower, _) = parse_direct("magnet:?xt=urn:btih:abcdefghijklmnopqrstuvwxyz234567").unwrap();
        match (d_upper.source, d_lower.source) {
            (StreamSource::Torrent { info_hash: h1, .. }, StreamSource::Torrent { info_hash: h2, .. }) => {
                assert_eq!(h1, "00443214c74254b635cf84653a56d7c675be77df");
                assert_eq!(h1, h2);
            }
            other => panic!("expected torrent sources, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn play_direct_starts_base32_magnet_when_torrent_backend_or_factory_is_registered() {
        use crate::{TorrentBackend, TorrentRequest, TorrentStream};
        use futures::future::BoxFuture;
        use parking_lot::Mutex;
        use std::sync::Arc;

        struct RecordingTorrent {
            opened_hashes: Mutex<Vec<String>>,
        }

        impl TorrentBackend for RecordingTorrent {
            fn open<'a>(&'a self, req: TorrentRequest) -> BoxFuture<'a, Result<TorrentStream, String>> {
                self.opened_hashes.lock().push(req.info_hash);
                Box::pin(async { Ok(TorrentStream { url: "http://127.0.0.1:42000/t/direct/video.mkv".into(), title: None }) })
            }
            fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
                Box::pin(async {})
            }
        }

        let core = crate::profiles::tests::core().await;
        let recorder = Arc::new(RecordingTorrent { opened_hashes: Mutex::new(Vec::new()) });
        let rec_for_factory = recorder.clone();
        // Register via lazy factory (mirroring desktop startup before first torrent use).
        core.set_torrent_factory(Arc::new(move || {
            let b = rec_for_factory.clone() as Arc<dyn TorrentBackend>;
            Box::pin(async move { Ok(b) })
        }));

        let magnet = "magnet:?xt=urn:btih:ABCDEFGHIJKLMNOPQRSTUVWXYZ234567&dn=Direct+Base32";
        let view = core.play_direct(magnet).await.expect("base32 magnet should be playable");
        assert!(view.now_playing.is_some());
        assert_eq!(*recorder.opened_hashes.lock(), vec!["00443214c74254b635cf84653a56d7c675be77df".to_owned()]);
    }
}
