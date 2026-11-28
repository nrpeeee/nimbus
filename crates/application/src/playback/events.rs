//! The player-event loop: keeps the now-playing state and progress up to date, notices trouble, and forwards events
//! to the UI.

use super::*;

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
                        .as_mut()
                        .map(|n| {
                            n.position_ms = *position_ms;
                            if *duration_ms > 0 {
                                n.duration_ms = *duration_ms;
                            }
                            n.throttle.on_position(*position_ms, n.duration_ms, Instant::now())
                        })
                        .unwrap_or(false);
                    if save {
                        core.flush_progress(false).await;
                    }
                }
                PlayerEvent::StateChanged { state: PlaybackState::Paused } => core.flush_progress(false).await,
                PlayerEvent::StateChanged { state: PlaybackState::Ended } => {
                    if let Some(n) = core.now_playing.lock().as_mut()
                        && n.duration_ms <= 0
                    {
                        n.duration_ms = core.player.snapshot().duration_ms;
                    }
                    core.flush_progress(true).await;
                    {
                        let mut np = core.now_playing.lock();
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
            // Discord Rich Presence: shown while playing (and through buffering), cleared on pause, stop and end. Position
            // ticks only reach Discord after a seek, a new title or a periodic refresh.
            match &ev {
                PlayerEvent::StateChanged { state } => core.presence_sync(Some(*state), true).await,
                PlayerEvent::Position { .. } => core.presence_sync(None, false).await,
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
