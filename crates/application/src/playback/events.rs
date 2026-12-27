//! The player-event loop: keeps the now-playing state and progress up to date, notices trouble, and forwards events
//! to the UI.

use super::*;

/// Consumes player events: keeps `now_playing` current, persists progress on a
/// throttle and on pause/stop/end, and forwards events to the UI. Runs off the
/// player's thread so playback never waits on the database.
pub(crate) fn spawn_event_pump(core: Arc<AppCore>, mut rx: mpsc::UnboundedReceiver<(u64, PlayerEvent)>) {
    let weak = Arc::downgrade(&core);
    drop(core);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(Duration::from_secs(1));
        // After a slow write, don't fire the missed ticks back to back.
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let mut shown = ShownStats::default();
        loop {
            let ev = tokio::select! {
                ev = rx.recv() => match ev {
                    Some(ev) => ev,
                    None => break,
                },
                _ = tick.tick() => {
                    let Some(core) = weak.upgrade() else { break };
                    if let Some(reason) = core.watchdog() {
                        core.recover(reason);
                    }
                    core.compat_tick().await;
                    let is_torrent = core.now_playing.lock().as_ref().is_some_and(|n| n.cast.torrent);
                    if is_torrent {
                        if let Some(sw) = core.torrent_backend().and_then(|b| b.swarm_stats()) {
                            shown.emit(&core, PlayerEvent::SwarmStats {
                                    connected_peers: sw.connected_peers,
                                    seen_peers: sw.seen_peers,
                                    bytes_per_sec: sw.download_bytes_per_sec.min(i64::MAX as u64) as i64,
                                });
                        }
                    } else if let Some(rate) = core.proxy_bytes_per_sec() {
                        let buffered_ms = core.player.snapshot().buffered_ms;
                        shown.emit(&core, PlayerEvent::NetStats { bytes_per_sec: rate.min(i64::MAX as u64) as i64, buffered_ms });
                    }
                    continue;
                }
            };
            let Some(core) = weak.upgrade() else { break };
            // Everything that queued up while the last event was being handled. If handling stalled (a slow database
            // write), position and speed ticks pile up behind it; only the newest of each matters.
            let mut batch = vec![ev];
            while let Ok(more) = rx.try_recv() {
                batch.push(more);
            }
            // The previous source's last words, which would otherwise be saved (or acted on) as the new one's.
            batch.retain(|(session, _)| core.is_current_session(*session));
            let Some((session, _)) = batch.first() else { continue };
            let session = *session;
            for ev in coalesce(batch.into_iter().map(|(_, ev)| ev).collect()) {
                if !core.is_current_session(session) {
                    break; // replaced while the events before this one were being handled
                }
                handle_event(&core, session, ev, &mut shown).await;
            }
        }
    });
}

/// The download numbers the screens were last sent, so the same ones aren't sent again every second (paused with a full
/// buffer, they stand still). A change of state counts as a fresh start: a screen may show another video, or none.
#[derive(Default)]
struct ShownStats {
    net: Option<PlayerEvent>,
    swarm: Option<PlayerEvent>,
}

impl ShownStats {
    /// Whether this event says something the screens don't know yet.
    fn is_news(&mut self, ev: &PlayerEvent) -> bool {
        let (last, other) = match ev {
            PlayerEvent::NetStats { .. } => (&mut self.net, &mut self.swarm),
            PlayerEvent::SwarmStats { .. } => (&mut self.swarm, &mut self.net),
            PlayerEvent::StateChanged { .. } | PlayerEvent::Error { .. } | PlayerEvent::Closed => {
                *self = Self::default();
                return true;
            }
            _ => return true,
        };
        if last.as_ref() == Some(ev) {
            return false;
        }
        *last = Some(ev.clone());
        // Both carry the speed, and the screens keep whichever came last: with another speed now, the other one is news
        // again even if it says what it said before.
        other.take_if(|o| Self::speed(o) != Self::speed(ev));
        true
    }

    fn speed(ev: &PlayerEvent) -> Option<i64> {
        match ev {
            PlayerEvent::NetStats { bytes_per_sec, .. } | PlayerEvent::SwarmStats { bytes_per_sec, .. } => Some(*bytes_per_sec),
            _ => None,
        }
    }

    fn emit(&mut self, core: &AppCore, ev: PlayerEvent) {
        if self.is_news(&ev) {
            core.emit(AppEvent::Player { event: ev });
        }
    }
}

/// Keeps the order of everything that changes state, but within a run of `Position` / `NetStats` ticks and track
/// lists (nothing else in between) keeps only the last of each kind; a track list replaces the one before it.
fn coalesce(batch: Vec<PlayerEvent>) -> Vec<PlayerEvent> {
    let mut out: Vec<PlayerEvent> = Vec::with_capacity(batch.len());
    let mut run_start = 0;
    for ev in batch {
        match &ev {
            PlayerEvent::Position { .. } => {
                if let Some(i) = out[run_start..].iter().position(|e| matches!(e, PlayerEvent::Position { .. })) {
                    out.remove(run_start + i);
                }
            }
            PlayerEvent::NetStats { .. } => {
                if let Some(i) = out[run_start..].iter().position(|e| matches!(e, PlayerEvent::NetStats { .. })) {
                    out.remove(run_start + i);
                }
            }
            PlayerEvent::SwarmStats { .. } => {
                if let Some(i) = out[run_start..].iter().position(|e| matches!(e, PlayerEvent::SwarmStats { .. })) {
                    out.remove(run_start + i);
                }
            }
            PlayerEvent::TracksChanged { .. } => {
                if let Some(i) = out[run_start..].iter().position(|e| matches!(e, PlayerEvent::TracksChanged { .. })) {
                    out.remove(run_start + i);
                }
            }
            PlayerEvent::ChaptersChanged { .. } => {
                if let Some(i) = out[run_start..].iter().position(|e| matches!(e, PlayerEvent::ChaptersChanged { .. })) {
                    out.remove(run_start + i);
                }
            }
            _ => {
                out.push(ev);
                run_start = out.len();
                continue;
            }
        }
        out.push(ev);
    }
    out
}

/// `session` is the source the event is about: handling takes a while, and something else can start meanwhile.
async fn handle_event(core: &Arc<AppCore>, session: u64, ev: PlayerEvent, shown: &mut ShownStats) {
    let mut trouble = None;
    if let PlayerEvent::TracksChanged { tracks } = &ev {
        // Reads the remembered delays from the database, so not on the async worker.
        let (c, tracks) = (core.clone(), tracks.clone());
        let _ = tokio::task::spawn_blocking(move || c.on_tracks_for_delay(&tracks)).await;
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
            if core.measures_speed()
                && let Some(median) = core.note_speed(*bytes_per_sec, *buffered_ms)
            {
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
                .as_mut()
                .filter(|n| n.session == session)
                .map(|n| {
                    n.position_ms = *position_ms;
                    if *duration_ms > 0 {
                        n.duration_ms = *duration_ms;
                    }
                    n.throttle.on_position(*position_ms, n.duration_ms, Instant::now())
                })
                .unwrap_or(false);
            if save {
                core.checkpoint_progress().await;
            }
        }
        PlayerEvent::StateChanged { state: PlaybackState::Paused } => core.flush_progress(false).await,
        PlayerEvent::StateChanged { state: PlaybackState::Ended } => {
            if let Some(n) = core.now_playing.lock().as_mut()
                && n.session == session
                && n.duration_ms <= 0
            {
                n.duration_ms = core.player.snapshot().duration_ms;
            }
            core.flush_progress(true).await;
            {
                let mut np = core.now_playing.lock();
                np.take_if(|n| n.session == session);
            }
            // If the lock is taken, something else is already starting, and it replaces what ended by itself.
            if let Ok(_nothing_starting) = core.play_lock.try_lock()
                && core.is_current_session(session)
            {
                let _ = core.tell_player_to_stop().await;
                core.revoke_active_proxy();
                core.close_torrent().await;
            }
        }
        PlayerEvent::Closed => {
            let _ = core.stop().await;
        }
        _ => {}
    }
    // Discord Rich Presence: shown while playing (and through buffering), cleared on pause, stop and end. Position
    // ticks only reach Discord after a seek, a new title or a periodic refresh.
    match &ev {
        PlayerEvent::StateChanged { state } => core.presence_sync(Some(*state), true).await,
        PlayerEvent::Position { .. } => core.presence_sync(None, false).await,
        _ => {}
    }
    let failed = matches!(&ev, PlayerEvent::StateChanged { state: PlaybackState::Failed });
    let ev = match ev {
        PlayerEvent::NetStats { bytes_per_sec, buffered_ms } => {
            let is_torrent = core.now_playing.lock().as_ref().is_some_and(|n| n.cast.torrent);
            if is_torrent && let Some(sw) = core.torrent_backend().and_then(|b| b.swarm_stats()) {
                PlayerEvent::NetStats { bytes_per_sec: sw.download_bytes_per_sec.min(i64::MAX as u64) as i64, buffered_ms }
            } else if !is_torrent
                && let Some(rate) = core.proxy_bytes_per_sec()
                && (rate > 0 || bytes_per_sec == 0)
            {
                PlayerEvent::NetStats { bytes_per_sec: rate.min(i64::MAX as u64) as i64, buffered_ms }
            } else {
                PlayerEvent::NetStats { bytes_per_sec, buffered_ms }
            }
        }
        other => other,
    };
    shown.emit(core, ev);
    if let Some(reason) = trouble {
        core.recover(reason);
    } else if failed {
        if core.is_current_session(session) {
            core.revoke_active_proxy();
        }
        // Torrent sources aren't watched for trouble, so nothing else would release one that failed.
        core.close_torrent().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pos(ms: i64) -> PlayerEvent {
        PlayerEvent::Position { position_ms: ms, duration_ms: 100 }
    }
    fn state(s: PlaybackState) -> PlayerEvent {
        PlayerEvent::StateChanged { state: s }
    }
    fn kinds(v: &[PlayerEvent]) -> Vec<String> {
        v.iter()
            .map(|e| match e {
                PlayerEvent::Position { position_ms, .. } => format!("pos{position_ms}"),
                PlayerEvent::NetStats { bytes_per_sec, .. } => format!("net{bytes_per_sec}"),
                PlayerEvent::StateChanged { state } => format!("{state:?}"),
                _ => "other".into(),
            })
            .collect()
    }

    #[test]
    fn ticks_collapse_but_state_changes_keep_their_order() {
        let batch = vec![
            pos(1),
            PlayerEvent::NetStats { bytes_per_sec: 5, buffered_ms: 0 },
            pos(2),
            state(PlaybackState::Paused),
            pos(3),
            pos(4),
            state(PlaybackState::Ended),
        ];
        // The run before `Paused` keeps its newest position and speed; the one after it keeps only the newest position.
        assert_eq!(kinds(&coalesce(batch)), ["net5", "pos2", "Paused", "pos4", "Ended"]);
    }

    #[test]
    fn a_newer_track_list_replaces_the_older_one_in_a_run() {
        let tracks = || PlayerEvent::TracksChanged { tracks: Vec::new() };
        let batch = vec![tracks(), pos(1), tracks(), state(PlaybackState::Paused), tracks()];
        // Two lists in one run collapse to one (kept in the position of the newer); the list after `Paused` stays.
        assert_eq!(kinds(&coalesce(batch)), ["pos1", "other", "Paused", "other"]);
    }

    #[test]
    fn the_same_download_numbers_are_shown_once() {
        let net = |bytes_per_sec| PlayerEvent::NetStats { bytes_per_sec, buffered_ms: 9_000 };
        let swarm = |bytes_per_sec| PlayerEvent::SwarmStats { connected_peers: 3, seen_peers: 9, bytes_per_sec };
        let mut shown = ShownStats::default();
        assert!(shown.is_news(&net(5)) && !shown.is_news(&net(5)));
        assert!(shown.is_news(&pos(1)) && shown.is_news(&pos(1)), "only the download numbers are held back");
        assert!(!shown.is_news(&net(5)));
        assert!(shown.is_news(&net(6)) && shown.is_news(&net(5)), "changed, and changed back");

        // A torrent reports both, with the same speed.
        assert!(shown.is_news(&swarm(5)));
        assert!(!shown.is_news(&net(5)) && !shown.is_news(&swarm(5)));
        assert!(shown.is_news(&swarm(7)) && shown.is_news(&net(5)), "the screens show 7 until told 5 again");

        assert!(shown.is_news(&state(PlaybackState::Playing)));
        assert!(shown.is_news(&net(5)), "a new video starts from nothing");
    }

    #[test]
    fn a_single_event_is_untouched() {
        assert_eq!(kinds(&coalesce(vec![pos(7)])), ["pos7"]);
    }
}
