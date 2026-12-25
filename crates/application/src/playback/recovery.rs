//! Watching a playback for trouble (a source that won't start, keeps stalling, or has no audio in your language) and
//! moving to another source, or retrying the same one when the connection dropped part-way.

use super::*;

/// What it takes to give up on a source and try another.
/// The least time a source gets to start. Slow providers can take 25 to 45 seconds to open a stream (and longer to
/// jump to a resume point), so the real deadline also follows the "give up on a stalled connection" setting.
const MIN_START_DEADLINE: Duration = Duration::from_secs(25);
const STALLS_TO_SWITCH: usize = 3;
const STALL_WINDOW: Duration = Duration::from_secs(45);
const MAX_AUTO_SWITCHES: u8 = 2;
/// How long a video has to play without any audio track before the source counts as silent. (Track lists can arrive
/// in pieces, so a moment's grace keeps a late audio track from being mistaken for none.)
const SILENT_AFTER: Duration = Duration::from_secs(3);
/// How long to wait before trying a source again after the connection dropped.
const RETRY_PAUSE: Duration = Duration::from_millis(1500);
/// How long a video whose connection is gone waits for the device to be online again.
const OFFLINE_WAIT: Duration = Duration::from_secs(10 * 60);
/// After the device moved to another network, how long to watch for a video that got stuck on the old connection, and
/// how many seconds in a row it has to be stuck.
const NETWORK_WATCH: Duration = Duration::from_secs(90);
const STUCK_SECS: u32 = 4;

/// Reasons that mean the connection went away, not that the source is bad: the same source gets another chance.
const FAILED: &str = "couldn't be played";
const NETWORK_LOST: &str = "lost its connection";
/// A picture with no audio track at all.
const NO_AUDIO_TRACK: &str = "has no audio track";

/// Watches the current playback. Both plain web and torrent sources are watched; seeking and the first seconds of
/// playback are expected to buffer, so they don't count. Speed learning only runs when `measure_speed` is true (plain
/// web sources), so loopback torrent reads don't skew the learned internet speed.
pub(crate) struct Trouble {
    active: bool,
    measure_speed: bool,
    began: Instant,
    /// How long after `began` the source may take to start playing.
    deadline: Duration,
    reached_playing: bool,
    playing_since: Option<Instant>,
    stalls: VecDeque<Instant>,
    pub(super) last_seek: Option<Instant>,
    /// Where the last seek was headed, which the player may not have reported yet.
    pub(super) seek_target: Option<i64>,
    size_bytes: Option<u64>,
    fired: bool,
    audio_checked: bool,
    /// The last track list had a video track but no audio track at all.
    video_without_audio: bool,
    /// When the current unbroken run of `Playing` began.
    playing_run_since: Option<Instant>,
}

/// How long a source may take to open and start: the user's connection time-out plus a margin for the jump to a resume
/// point, but never less than `MIN_START_DEADLINE`.
pub(crate) fn start_deadline(network_timeout_secs: u32) -> Duration {
    Duration::from_secs(u64::from(network_timeout_secs) + 10).max(MIN_START_DEADLINE)
}

impl Trouble {
    pub(crate) fn idle() -> Self {
        Self::new(false, false, None, MIN_START_DEADLINE)
    }
    pub(super) fn new(active: bool, measure_speed: bool, size_bytes: Option<u64>, deadline: Duration) -> Self {
        Self {
            active,
            measure_speed,
            began: Instant::now(),
            deadline,
            reached_playing: false,
            playing_since: None,
            stalls: VecDeque::new(),
            last_seek: None,
            seek_target: None,
            size_bytes,
            fired: false,
            audio_checked: false,
            video_without_audio: false,
            playing_run_since: None,
        }
    }

    /// A video that has been playing for `SILENT_AFTER` with no audio track to play.
    fn silent_for_long_enough(&self, now: Instant) -> bool {
        self.active
            && !self.fired
            && self.video_without_audio
            && self.playing_run_since.is_some_and(|p| now.duration_since(p) >= SILENT_AFTER)
    }
}

/// What was playing when trouble was noticed.
#[derive(Clone)]
struct Playing {
    stream_id: String,
    target: PlayableRef,
    position_ms: i64,
    /// The play request it was started by. Recovery acts for that request only.
    generation: u64,
}

/// Automatic switches since the user last chose a source themselves.
#[derive(Default)]
pub(crate) struct AutoSwitch {
    pub(super) switches: u8,
    pub(super) tried: HashSet<String>,
    /// Sources already given a second chance after the connection dropped mid-way.
    pub(super) retried: HashSet<String>,
}

impl AutoSwitch {
    pub(super) const fn max_auto_switches() -> u8 {
        MAX_AUTO_SWITCHES
    }
}

#[derive(Default)]
pub(crate) struct SpeedTracker {
    samples: VecDeque<f64>,
    last_saved: Option<Instant>,
}

impl AppCore {
    /// Fold a state change into the trouble watch. Returns why to switch source, if now is the time.
    pub(super) fn note_state(&self, state: PlaybackState) -> Option<&'static str> {
        let mut t = self.trouble.lock();
        if !t.active || t.fired {
            return None;
        }
        let now = Instant::now();
        if state == PlaybackState::Playing {
            t.playing_run_since.get_or_insert(now);
        } else {
            t.playing_run_since = None;
        }
        match state {
            PlaybackState::Playing | PlaybackState::Paused => {
                if !t.reached_playing {
                    t.reached_playing = true;
                    t.playing_since = Some(now);
                }
            }
            PlaybackState::Failed => {
                t.fired = true;
                return Some(FAILED);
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
    pub(super) fn audio_check_pending(&self) -> bool {
        {
            let t = self.trouble.lock();
            t.active && !t.fired && !t.audio_checked
        }
    }

    /// A source whose audio tracks are all tagged with languages, none of them yours, is the wrong one. So is one
    /// that plays a picture with no audio track at all, once it has been playing for a few seconds.
    pub(super) fn note_tracks(&self, tracks: &[Track], preferred: &[String]) -> Option<&'static str> {
        let audio: Vec<&Track> = tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
        if audio.is_empty() {
            let has_video = tracks.iter().any(|t| t.kind == TrackKind::Video);
            // A track list without a video track is the player still opening the stream: not known yet.
            let watched = has_video && self.watches_audio();
            let muted = watched && self.player.snapshot().muted;
            let mut t = self.trouble.lock();
            if !t.active || t.fired {
                return None;
            }
            t.video_without_audio = watched;
            if watched && !muted && t.silent_for_long_enough(Instant::now()) {
                t.fired = true;
                return Some(NO_AUDIO_TRACK);
            }
            return None;
        }
        let mut t = self.trouble.lock();
        if !t.active || t.fired {
            return None;
        }
        t.video_without_audio = false;
        if t.audio_checked {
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
        let any_wanted = audio
            .iter()
            .filter_map(|a| tag(a))
            .any(|l| wanted.iter().any(|w| l == *w || l.starts_with(&format!("{w}-")) || l.starts_with(&format!("{w}_"))));
        if all_tagged && !any_wanted {
            t.fired = true;
            return Some("has no audio in your language");
        }
        None
    }

    /// Once a second: a source that hasn't started playing in time counts as trouble.
    pub(super) fn watchdog(&self) -> Option<&'static str> {
        // Asked before taking the trouble lock: the player and the now-playing state have locks of their own.
        let silent_candidate = self.trouble.lock().video_without_audio;
        let silent_ok = silent_candidate && self.watches_audio() && !self.player.snapshot().muted;
        let mut t = self.trouble.lock();
        if t.active && !t.fired && !t.reached_playing && t.began.elapsed() > t.deadline {
            t.fired = true;
            return Some("didn't start in time");
        }
        if silent_ok && t.silent_for_long_enough(Instant::now()) {
            t.fired = true;
            return Some(NO_AUDIO_TRACK);
        }
        None
    }

    /// Whether silence would be a fault of the source: films and episodes are meant to be heard, while a live channel
    /// or a stream the app doesn't know the kind of can legitimately come without audio.
    fn watches_audio(&self) -> bool {
        self.now_playing.lock().as_ref().is_some_and(|n| {
            matches!(
                n.target.media_type,
                nimbus_domain::MediaType::Movie | nimbus_domain::MediaType::Series | nimbus_domain::MediaType::Episode
            )
        })
    }

    /// Learn the connection's speed: samples taken while the buffer is low (so the download is running
    /// flat out), one every second. Returns a median to save about every 30 s.
    pub(super) fn note_speed(&self, bytes_per_sec: i64, buffered_ms: i64) -> Option<f64> {
        if bytes_per_sec < 100_000 || buffered_ms > 20_000 {
            return None; // idle, or the buffer is full and nothing is being fetched
        }
        let mut t = self.speed.lock();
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

    /// A new playback is a different connection and source: drop the samples taken during the last one.
    pub(super) fn reset_speed_samples(&self) {
        self.speed.lock().samples.clear();
    }

    pub(super) async fn save_speed(&self, session_median: f64) {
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

    /// Whether download-speed learning should record samples for the active playback (plain web sources only).
    pub(super) fn measures_speed(&self) -> bool {
        self.trouble.lock().measure_speed
    }

    /// The best other playable source for the same title (web, or torrent when `allow_torrents` is true), not tried yet.
    /// After stalls it prefers a smaller file.
    pub(super) fn next_alternative(
        &self,
        target: &PlayableRef,
        tried: &HashSet<String>,
        smaller_than: Option<u64>,
        audio_languages: &[String],
        allow_torrents: bool,
    ) -> Option<(String, String)> {
        let cache = self.streams.lock();
        let mut alts: Vec<&StreamCacheEntry> = cache
            .values()
            .filter(|e| {
                e.target == *target
                    && e.ranked.playable
                    && (matches!(e.ranked.stream.source, StreamSource::Url { .. })
                        || (allow_torrents && matches!(e.ranked.stream.source, StreamSource::Torrent { .. })))
                    && !tried.contains(&e.ranked.id)
                    // not a release labeled for another language, with none of yours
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

    /// Whether there is at least one untried alternative source we could still fall back to for `target`.
    pub(super) fn has_untried_alternative(&self, target: &PlayableRef, current_id: &str, settings: &crate::Settings) -> bool {
        let (switches, mut tried) = {
            let a = self.auto_switch.lock();
            (a.switches, a.tried.clone())
        };
        if switches >= MAX_AUTO_SWITCHES {
            return false;
        }
        tried.insert(current_id.to_owned());
        let allow_torrents = settings.torrent_enabled && self.torrent_backend().is_some();
        self.next_alternative(target, &tried, None, &settings.audio_languages, allow_torrents).is_some()
    }

    /// The connection dropped after playback had been going: try the same source once more, after a short pause,
    /// before giving up on it. A source that never started is a different story (a dead link or an unsupported file),
    /// so that goes straight to switching. Returns whether a retry was made.
    ///
    /// If the user stops or picks something else meanwhile (the pause below is long enough for that), the retry gives
    /// way: it belongs to the play request in `failed`, not to whichever is newest by the time it runs.
    ///
    /// `was_offline`: the device had no network at all, which says nothing about the source. It is tried again even if
    /// it hadn't started yet, and this doesn't use up its second chance.
    async fn retry_same_source(&self, failed: &Playing, was_offline: bool) -> bool {
        let Ok(settings) = self.settings().await else { return false };
        if !settings.auto_switch_source || !(was_offline || self.trouble.lock().reached_playing) {
            return false;
        }
        let Playing { stream_id: id, position_ms, generation, .. } = failed.clone();
        {
            let mut a = self.auto_switch.lock();
            if !was_offline && !a.retried.insert(id.clone()) {
                return false; // already had its second chance
            }
        }
        tracing::info!(position_ms, "playback failed part-way: retrying the same source once");
        tokio::time::sleep(RETRY_PAUSE).await;
        if !self.is_current_request(generation) {
            return true; // stopped or replaced during the pause: nothing left to retry, and nothing to switch
        }
        match self.play_inner(&id, false, Some((position_ms - 2_000).max(0)), generation).await {
            // Something newer was asked for meanwhile; this retry gave way to it.
            Ok(_) if !self.is_current_request(generation) => true,
            Ok(_) => {
                self.emit(AppEvent::Notice { message: "The connection dropped, so Nimbus reconnected and carried on.".into() });
                true
            }
            Err((e, _)) => {
                tracing::info!(error = %e.message, "retry didn't start; switching instead");
                false
            }
        }
    }

    /// Remember (or, with `None`, forget) which source works for a title.
    pub(super) async fn set_last_source(&self, target: &PlayableRef, id: Option<String>) {
        let key = last_source_key(target);
        let id = id.unwrap_or_default();
        // Every resume reaches "playing" again, and this is asked every time; only a change is worth a write.
        {
            let mut last = self.last_source_note.lock();
            if last.as_ref().is_some_and(|(k, v)| *k == key && *v == id) {
                return;
            }
            *last = Some((key.clone(), id.clone()));
        }
        if self.db(move |s| s.set_pref(&key, &LastSource { id }, false)).await.is_err() {
            *self.last_source_note.lock() = None; // the write didn't land, so let the next event try again
        }
    }

    /// Another profile may have a different source in mind, so what was noted for this one doesn't apply.
    pub(crate) fn forget_last_source_note(&self) {
        {
            let mut last = self.last_source_note.lock();
            *last = None;
        }
    }

    pub(super) async fn note_source_worked(&self) {
        let cur = self.now_playing.lock().as_ref().map(|n| (n.target.clone(), n.stream_id.clone()));
        if let Some((target, id)) = cur {
            self.set_last_source(&target, Some(id)).await;
        }
    }

    /// What is playing now, for retrying it or switching away from it.
    fn playing_snapshot(&self) -> Option<Playing> {
        self.now_playing.lock().as_ref().map(|n| Playing {
            stream_id: n.stream_id.clone(),
            target: n.target.clone(),
            position_ms: n.position_ms,
            generation: n.generation,
        })
    }

    /// Do something about trouble with what is playing now, in a task of its own: it can take minutes, and the player's
    /// events (what the screen shows, and saved progress) mustn't wait for it.
    pub(super) fn recover(self: &Arc<Self>, reason: &'static str) {
        // Taken here, not in the task: a failed retry clears what is playing, and by then it could be something else.
        let Some(current) = self.playing_snapshot() else { return };
        let core = self.clone();
        tokio::spawn(async move {
            let _one_at_a_time = core.recovery_lock.lock().await;
            // An earlier recovery may just have replaced the source this is about.
            if core.playing_snapshot().is_none_or(|n| n.stream_id != current.stream_id) {
                return;
            }
            let was_offline = !*core.online.borrow();
            if was_offline && !core.wait_until_online(current.generation).await {
                return;
            }
            // A drop part-way through gets one quiet retry; everything else (or a second failure) moves on.
            let retry = was_offline || reason == FAILED || reason == NETWORK_LOST;
            let mut replaced = retry && core.retry_same_source(&current, was_offline).await;
            if !replaced {
                replaced = core.switch_source_from(reason, current.clone()).await;
            }
            if !replaced
                && core.is_current_request(current.generation)
                && (reason == FAILED || core.player.snapshot().state == PlaybackState::Failed)
            {
                core.close_torrent().await;
            }
        });
    }

    /// Nothing can be reached while the device is offline, so neither a retry nor another source would do any good. Wait
    /// for the network, and say so. Returns false if there is nothing to carry on with: it took too long, something else
    /// was asked for, or the user wants to deal with trouble themselves.
    async fn wait_until_online(&self, generation: u64) -> bool {
        if !self.settings().await.is_ok_and(|s| s.auto_switch_source) || !self.is_current_request(generation) {
            return false;
        }
        self.emit(AppEvent::Notice { message: "You're offline. The video carries on when the connection is back.".into() });
        let mut online = self.online.subscribe();
        tokio::select! {
            back = online.wait_for(|o| *o) => back.is_ok(),
            () = self.superseded(generation) => false,
            () = tokio::time::sleep(OFFLINE_WAIT) => false,
        }
    }

    /// The device went online or offline, or moved to another network (which is reported as online again). Sent by the
    /// Android app; elsewhere the device counts as online.
    pub fn network_changed(self: &Arc<Self>, online: bool) {
        self.online.send_replace(online);
        let change = self.network_changes.fetch_add(1, Ordering::SeqCst) + 1;
        if !online {
            return;
        }
        let watched = {
            let t = self.trouble.lock();
            t.active && t.reached_playing && !t.fired
        };
        let Some(current) = self.playing_snapshot().filter(|_| watched) else { return };
        // A connection made over the old network is dead, but nobody says so: the player would sit out its whole
        // network timeout once the buffer has run dry. Notice that, and connect again at once.
        let core = self.clone();
        tokio::spawn(async move {
            let mut stuck = 0;
            for _ in 0..NETWORK_WATCH.as_secs() {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if !core.is_current_request(current.generation) || core.network_changes.load(Ordering::SeqCst) != change {
                    return;
                }
                stuck = if core.player.snapshot().state == PlaybackState::Buffering { stuck + 1 } else { 0 };
                if stuck < STUCK_SECS {
                    continue;
                }
                {
                    let mut t = core.trouble.lock();
                    if t.fired {
                        return; // being dealt with already
                    }
                    t.fired = true;
                }
                core.recover(NETWORK_LOST);
                return;
            }
        });
    }

    /// Move to the next-best source, keeping the position, and tell the user.
    /// A candidate that won't even start doesn't end it: the next one is tried, up to `MAX_AUTO_SWITCHES`.
    /// Returns whether a replacement source started (or this request was superseded).
    async fn switch_source_from(&self, reason: &'static str, current: Playing) -> bool {
        let Ok(settings) = self.settings().await else { return false };
        if !settings.auto_switch_source {
            return false;
        }
        let Playing { stream_id: current_id, target, position_ms, generation } = current;
        self.set_last_source(&target, None).await; // this one let us down; don't prefer it next time
        if !self.is_current_request(generation) {
            return true; // stopped or replaced meanwhile: the trouble is no longer anyone's
        }
        let size = self.trouble.lock().size_bytes;
        let allow_torrents = settings.torrent_enabled && self.torrent_backend().is_some();
        self.auto_switch.lock().tried.insert(current_id);

        let mut last_err: Option<AppError> = None;
        loop {
            let next = {
                let mut a = self.auto_switch.lock();
                if a.switches >= MAX_AUTO_SWITCHES {
                    None
                } else {
                    let found = self.next_alternative(
                        &target,
                        &a.tried,
                        (reason == "kept stalling").then_some(size).flatten(),
                        &settings.audio_languages,
                        allow_torrents,
                    );
                    if let Some((id, _)) = &found {
                        a.switches += 1;
                        a.tried.insert(id.clone());
                    }
                    found
                }
            };
            let Some((next_id, label)) = next else {
                let message = match last_err {
                    Some(e) => format!("That source {reason}, and switching failed: {}", e.message),
                    None => format!("This source {reason}, and there's no other one to switch to."),
                };
                self.emit(AppEvent::Notice { message });
                return false;
            };
            tracing::info!(reason, to = %label, "switching to another source");
            // A couple of seconds back, so nothing is missed around the switch.
            match self.play_inner(&next_id, false, Some((position_ms - 2_000).max(0)), generation).await {
                Ok(_) if !self.is_current_request(generation) => return true, // gave way to a newer request
                Ok(_) => {
                    self.emit(AppEvent::Notice { message: format!("That source {reason}, so Nimbus switched to another ({label}).") });
                    return true;
                }
                Err((e, recoverable)) => {
                    if !self.is_current_request(generation) {
                        return true; // stopped or replaced meanwhile: don't start anything else
                    }
                    tracing::info!(error = %e.message, to = %label, "alternative source failed to start; checking the next");
                    if !recoverable {
                        self.emit(AppEvent::Notice { message: format!("That source {reason}, and switching failed: {}", e.message) });
                        return false;
                    }
                    last_err = Some(e);
                }
            }
        }
    }
}
