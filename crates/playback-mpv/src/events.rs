//! The thread that waits on mpv's events for one session and turns them into player events and snapshot updates.

use super::*;

/// Download speed (bytes/s) and buffered media (ms) from mpv's demuxer cache.
/// Both read as 0 when mpv doesn't report them (for example for a local file).
fn read_net_stats(lib: &Mpv, h: Handle) -> (i64, i64) {
    let rate = get_string(lib, h, "demuxer-cache-state")
        .and_then(|j| serde_json::from_str::<serde_json::Value>(&j).ok())
        .and_then(|v| v.get("raw-input-rate").and_then(|r| r.as_f64()))
        .or_else(|| get_string(lib, h, "cache-speed").and_then(|s| s.trim().parse::<f64>().ok()))
        .unwrap_or(0.0);
    let secs = get_string(lib, h, "demuxer-cache-duration").and_then(|s| s.trim().parse::<f64>().ok()).unwrap_or(0.0);
    (rate.max(0.0).round() as i64, (secs.max(0.0) * 1000.0).round() as i64)
}

/// This session's part in matching the display's refresh rate.
pub(super) struct DisplayContext {
    pub embed: Option<i64>,
    pub refresh: Arc<RefreshMatcher>,
    pub ticket: u64,
}

pub(super) fn event_loop(
    lib: Arc<Mpv>,
    h: Handle,
    snap: Arc<Mutex<PlayerSnapshot>>,
    sink: EventSink,
    requests: Arc<Requests>,
    source: MediaSource,
    display_ctx: DisplayContext,
) {
    let DisplayContext { embed, refresh, ticket } = display_ctx;
    // The display goes back to its own refresh rate when the event thread exits by itself (including panics). When it
    // was told to stop, that is up to whoever told it: the next video may want the same rate.
    struct RestoreOnExit(Arc<RefreshMatcher>, u64, Arc<Requests>);
    impl Drop for RestoreOnExit {
        fn drop(&mut self) {
            if !self.2.stop.load(Ordering::SeqCst) {
                self.0.finished(self.1);
            }
        }
    }
    let _restore_guard = RestoreOnExit(refresh.clone(), ticket, requests.clone());
    // Ended, with the display's refresh rate held for a next episode.
    let mut holding_rate = false;
    let started = Instant::now();
    let session = source.session;
    let sink = move |e: PlayerEvent| sink(session, e);
    // mpv creates its child window on top of the webview; keep pushing it
    // underneath while it's being created, then whenever video reconfigures.
    let keep_below = || {
        if let Some(parent) = embed {
            embed::keep_video_below(parent);
        }
    };
    let mut loaded = false;
    let mut paused = false;
    let mut buffering = false;
    let mut last_pos_emit = Instant::now() - Duration::from_secs(10);
    // A throttled-away position must still be delivered eventually, otherwise
    // a seek while paused (one update, then silence) would never reach the UI.
    let mut pending_pos: Option<i64> = None;
    // Download speed and read-ahead are polled about once a second while a file is loaded.
    let mut last_net = Instant::now() - Duration::from_secs(10);
    let mut last_net_sent = None;
    // The resume jump is imprecise (see `base_options`); normal seeking comes back after it.
    let mut resume_jump_pending = source.start_ms.is_some_and(|ms| ms > 0);
    let mut seek_began: Option<Instant> = None;
    let mut stall_began: Option<Instant> = None;
    let mut audio_checked = false;
    let update = |f: &mut dyn FnMut(&mut PlayerSnapshot)| {
        let mut s = snap.lock();
        f(&mut s);
    };
    let set_state = |st: PlaybackState| {
        let changed = std::mem::replace(&mut snap.lock().state, st) != st;
        if changed {
            sink(PlayerEvent::StateChanged { state: st });
        }
    };

    while !requests.stop.load(Ordering::SeqCst) {
        if let Some(pos) = pending_pos
            && last_pos_emit.elapsed() >= Duration::from_millis(400)
        {
            pending_pos = None;
            last_pos_emit = Instant::now();
            let dur = snap.lock().duration_ms;
            sink(PlayerEvent::Position { position_ms: pos, duration_ms: dur });
        }
        if holding_rate {
            holding_rate = refresh.expire(ticket, Instant::now());
        }
        if started.elapsed() < Duration::from_secs(8) {
            keep_below();
        }
        if loaded && last_net.elapsed() >= Duration::from_secs(1) {
            last_net = Instant::now();
            let (bytes_per_sec, buffered_ms) = read_net_stats(&lib, h);
            update(&mut |s| {
                s.net_bytes_per_sec = bytes_per_sec;
                s.buffered_ms = buffered_ms;
            });
            // Paused with a full buffer, nothing moves: don't wake everything up every second to say so.
            if last_net_sent.replace((bytes_per_sec, buffered_ms)) != Some((bytes_per_sec, buffered_ms)) {
                sink(PlayerEvent::NetStats { bytes_per_sec, buffered_ms });
            }
        }
        // Subtitles that have arrived (files on disk by now, so this is quick). mpv takes them once the video is open.
        let arrived = if loaded { std::mem::take(&mut *requests.subtitles.lock()) } else { Vec::new() };
        for s in arrived {
            // Adding a track doesn't re-run mpv's slang selection, so the preferred one is selected here, unless a track
            // (an embedded one in a preferred language, say) is already showing.
            let nothing_showing = get_string(&lib, h, "sid").is_none_or(|s| s == "no" || s == "auto");
            let flag = if s.select && nothing_showing { "select" } else { "auto" };
            if let Err(e) = run_command(&lib, h, &["sub-add", &s.path.to_string_lossy(), flag, &s.title, &s.lang]) {
                tracing::warn!("subtitle not added: {e}");
            }
        }
        // SAFETY: only this thread waits on the handle, which outlives the loop.
        let ev = unsafe { &*(lib.wait_event)(h.0, 0.1) };
        match ev.event_id {
            MPV_EVENT_NONE => {}
            MPV_EVENT_SHUTDOWN => {
                set_state(PlaybackState::Idle);
                sink(PlayerEvent::Closed);
                break;
            }
            MPV_EVENT_START_FILE => {
                keep_below();
                set_state(PlaybackState::Buffering)
            }
            MPV_EVENT_VIDEO_RECONFIG => keep_below(),
            MPV_EVENT_FILE_LOADED => {
                tracing::info!(ms = started.elapsed().as_millis() as u64, "mpv opened the stream");
                keep_below();
                loaded = true;
                refresh.opened(ticket, positive(get_string(&lib, h, "container-fps")));
                set_state(if paused { PlaybackState::Paused } else { PlaybackState::Playing });
            }
            MPV_EVENT_SEEK => seek_began = Some(Instant::now()),
            MPV_EVENT_PLAYBACK_RESTART => {
                if loaded {
                    tracing::info!(
                        since_start_ms = started.elapsed().as_millis() as u64,
                        seek_took_ms = seek_began.take().map(|t| t.elapsed().as_millis() as u64),
                        "mpv (re)started playback"
                    );
                    if resume_jump_pending {
                        resume_jump_pending = false;
                        set_string(&lib, h, "hr-seek", "absolute");
                    }
                }
                if loaded && !buffering {
                    set_state(if paused { PlaybackState::Paused } else { PlaybackState::Playing });
                }
            }
            MPV_EVENT_END_FILE => {
                // A throttled-away last position still goes out before the state changes.
                if let Some(pos) = pending_pos.take() {
                    last_pos_emit = Instant::now();
                    let dur = snap.lock().duration_ms;
                    sink(PlayerEvent::Position { position_ms: pos, duration_ms: dur });
                }
                // SAFETY: END_FILE events carry an mpv_event_end_file.
                let data = unsafe { &*(ev.data as *const mpv_event_end_file) };
                match data.reason {
                    MPV_END_FILE_REASON_EOF => {
                        refresh.ended(ticket, Instant::now());
                        holding_rate = true;
                    }
                    MPV_END_FILE_REASON_ERROR | MPV_END_FILE_REASON_STOP | MPV_END_FILE_REASON_QUIT => refresh.finished(ticket),
                    _ => {}
                }
                match data.reason {
                    MPV_END_FILE_REASON_EOF => set_state(PlaybackState::Ended),
                    MPV_END_FILE_REASON_ERROR => {
                        let message = format!("Playback failed: {}", lib.error(data.error));
                        update(&mut |s| s.error = Some(message.clone()));
                        sink(PlayerEvent::Error { message });
                        set_state(PlaybackState::Failed);
                    }
                    // Stopped from outside this player's own stop (or the player quit): nothing is playing now. (Not
                    // the redirect reason, where mpv carries on with another entry.)
                    MPV_END_FILE_REASON_STOP | MPV_END_FILE_REASON_QUIT => set_state(PlaybackState::Idle),
                    _ => {}
                }
                loaded = false;
            }
            MPV_EVENT_PROPERTY_CHANGE => {
                // SAFETY: PROPERTY_CHANGE events carry an mpv_event_property.
                let p = unsafe { &*(ev.data as *const mpv_event_property) };
                let double = || (p.format == MPV_FORMAT_DOUBLE && !p.data.is_null()).then(|| unsafe { *(p.data as *const f64) });
                let flag = || (p.format == MPV_FORMAT_FLAG && !p.data.is_null()).then(|| unsafe { *(p.data as *const c_int) } != 0);
                match ev.reply_userdata {
                    OBS_TIME => {
                        if let Some(t) = double().filter(|v| v.is_finite()) {
                            // mpv can report a time before zero for some streams: a position is never negative.
                            let pos = (t.max(0.0) * 1000.0).round() as i64;
                            let mut dur = 0;
                            update(&mut |s| {
                                s.position_ms = pos;
                                dur = s.duration_ms;
                            });
                            if last_pos_emit.elapsed() >= Duration::from_millis(400) {
                                last_pos_emit = Instant::now();
                                pending_pos = None;
                                sink(PlayerEvent::Position { position_ms: pos, duration_ms: dur });
                            } else {
                                pending_pos = Some(pos);
                            }
                        }
                    }
                    OBS_DURATION => {
                        if let Some(d) = double().filter(|v| v.is_finite()) {
                            let dur = (d.max(0.0) * 1000.0).round() as i64;
                            let updated_chapters = {
                                let mut s = snap.lock();
                                s.duration_ms = dur;
                                if s.chapters.is_empty() {
                                    None
                                } else {
                                    let reclassified = normalize_chapters(s.chapters.clone(), dur);
                                    if reclassified != s.chapters {
                                        s.chapters = reclassified.clone();
                                        Some(reclassified)
                                    } else {
                                        None
                                    }
                                }
                            };
                            if let Some(chapters) = updated_chapters {
                                sink(PlayerEvent::ChaptersChanged { chapters });
                            }
                        }
                    }
                    OBS_PAUSE => {
                        if let Some(f) = flag() {
                            paused = f;
                            if f && let Some(pos) = pending_pos.take() {
                                // Pausing: the last position goes out now, not up to 400 ms later.
                                last_pos_emit = Instant::now();
                                let dur = snap.lock().duration_ms;
                                sink(PlayerEvent::Position { position_ms: pos, duration_ms: dur });
                            }
                            if loaded && !buffering {
                                set_state(if f { PlaybackState::Paused } else { PlaybackState::Playing });
                            }
                        }
                    }
                    OBS_CACHE_PAUSE => {
                        if let Some(f) = flag() {
                            // Log each stall: how fast data was arriving when it ran dry, and how long it lasted.
                            if f && loaded {
                                let (bps, buffered_ms) = read_net_stats(&lib, h);
                                stall_began = Some(Instant::now());
                                tracing::info!(
                                    mbit_per_s = (bps as f64 * 8.0 / 100_000.0).round() / 10.0,
                                    buffered_ms,
                                    "mpv ran out of buffer"
                                );
                            } else if !f && let Some(t) = stall_began.take() {
                                tracing::info!(stalled_ms = t.elapsed().as_millis() as u64, "mpv has enough buffer again");
                            }
                            buffering = f;
                            if loaded {
                                set_state(if f {
                                    PlaybackState::Buffering
                                } else if paused {
                                    PlaybackState::Paused
                                } else {
                                    PlaybackState::Playing
                                });
                            }
                        }
                    }
                    OBS_TRACKS => {
                        let tracks = get_string(&lib, h, "track-list").map(|j| parse_tracks(&j)).unwrap_or_default();
                        update(&mut |s| s.tracks = tracks.clone());
                        // Once per file, when its tracks are known: log the audio tracks, and if the one mpv
                        // picked isn't in a preferred language but another is, switch to that one.
                        if loaded && !audio_checked && tracks.iter().any(|t| t.kind == TrackKind::Audio) {
                            audio_checked = true;
                            if let Some(id) = prefer_audio_track(&tracks, &source.audio_languages) {
                                set_string(&lib, h, "aid", &id.to_string());
                            }
                        }
                        sink(PlayerEvent::TracksChanged { tracks });
                    }
                    OBS_VOLUME | OBS_MUTE => {
                        let (mut v, mut m) = (0.0, false);
                        if let Some(d) = double() {
                            update(&mut |s| s.volume = d);
                        }
                        if let Some(f) = flag() {
                            update(&mut |s| s.muted = f);
                        }
                        update(&mut |s| {
                            v = s.volume;
                            m = s.muted;
                        });
                        sink(PlayerEvent::VolumeChanged { volume: v, muted: m });
                    }
                    OBS_SUB_DELAY => {
                        if let Some(d) = double() {
                            let ms = (d * 1000.0).round() as i64;
                            update(&mut |s| s.subtitle_delay_ms = ms);
                            sink(PlayerEvent::SubtitleDelayChanged { delay_ms: ms });
                        }
                    }
                    OBS_AUDIO_DELAY => {
                        if let Some(d) = double() {
                            let ms = (d * 1000.0).round() as i64;
                            update(&mut |s| s.audio_delay_ms = ms);
                            sink(PlayerEvent::AudioDelayChanged { delay_ms: ms });
                        }
                    }
                    OBS_CHAPTERS => {
                        let dur = snap.lock().duration_ms;
                        let chapters = get_string(&lib, h, "chapter-list").map(|j| parse_chapters(&j, dur)).unwrap_or_default();
                        update(&mut |s| s.chapters = chapters.clone());
                        sink(PlayerEvent::ChaptersChanged { chapters });
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
}
