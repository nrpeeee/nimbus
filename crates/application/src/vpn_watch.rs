//! Watches the network adapter torrents are bound to while the engine runs. If it goes away, or loses an address the
//! engine was using, torrent traffic stops at once; when it is back the engine is started again on that same adapter
//! (never another) and what was playing resumes. Idle, without a timer, unless binding is on and there is work.

use super::*;
use nimbus_playback::PlaybackState;

/// How often the adapter is looked at. Tests call [`AppCore::vpn_tick`] themselves.
const TICK: Duration = Duration::from_secs(if cfg!(test) { 3600 } else { 2 });
/// Failed looks in a row (the system can't list adapters) before the adapter counts as gone.
const PROBE_FAILURE_LIMIT: u32 = 2;
/// A TV that reported its position this recently is still being cast to.
const CAST_FRESH: Duration = Duration::from_secs(10);

#[derive(Default)]
pub(crate) struct VpnWatch {
    probe_failures: u32,
    /// Set from a drop until the engine is running again.
    lost: Option<Lost>,
}

struct Lost {
    adapter: String,
    /// The engine that was shut down; it can still say whether its adapter is back.
    old: Arc<dyn TorrentBackend>,
    /// The player session that was streaming from it and still has to be stopped.
    stop_session: Option<u64>,
    resume: Option<Resume>,
}

#[derive(Clone)]
struct Resume {
    stream_id: String,
    position_ms: i64,
    paused: bool,
    /// The play request it belongs to: anything played or stopped since then cancels the resume.
    generation: u64,
}

impl AppCore {
    pub(crate) fn spawn_vpn_watch(self: &Arc<Self>) {
        let core = Arc::downgrade(self);
        let wake = self.vpn_wake.clone();
        tokio::spawn(async move {
            let mut busy = false;
            loop {
                if busy {
                    tokio::select! {
                        () = tokio::time::sleep(TICK) => {}
                        () = wake.notified() => {}
                    }
                } else {
                    wake.notified().await;
                }
                let Some(core) = core.upgrade() else { return };
                busy = core.vpn_tick().await;
            }
        });
    }

    /// One look at the bound adapter. Returns whether there is anything left to watch.
    pub(crate) async fn vpn_tick(self: &Arc<Self>) -> bool {
        let _one_at_a_time = self.vpn_tick_lock.lock().await;
        let Some(adapter) = self.effective_torrent_bind_device() else {
            self.forget_vpn_loss();
            return false;
        };
        if !self.vpn_is_lost() {
            let Some(backend) = self.torrent_backend() else { return false };
            let health = Self::probe_backend_adapter(backend.clone()).await;
            let gone = {
                let mut vpn = self.vpn.lock();
                match health {
                    AdapterHealth::Healthy => {
                        vpn.probe_failures = 0;
                        false
                    }
                    AdapterHealth::Unknown => {
                        vpn.probe_failures += 1;
                        vpn.probe_failures >= PROBE_FAILURE_LIMIT
                    }
                    AdapterHealth::Disconnected { .. } | AdapterHealth::Changed { .. } => true,
                }
            };
            if !gone {
                return true;
            }
            let _starting = self.torrent_start.lock().await;
            self.lose_engine(backend).await;
        }
        self.stop_lost_playback().await;
        self.recover_engine(&adapter).await
    }

    /// Cut the engine off and shut it down. With binding on, remember what to bring back. Call only while holding
    /// `torrent_start`; playback is stopped by the watcher, as the caller may be in the middle of starting a source.
    pub(crate) async fn lose_engine(&self, backend: Arc<dyn TorrentBackend>) {
        {
            let mut current = self.torrent.write();
            if !current.as_ref().is_some_and(|c| Arc::ptr_eq(c, &backend)) {
                return;
            }
            *current = None;
        }
        if let Some(adapter) = self.effective_torrent_bind_device() {
            let paused = self.player.snapshot().state == PlaybackState::Paused;
            let (stop_session, resume) = match self.now_playing.lock().as_ref().filter(|n| n.cast.torrent) {
                Some(n) => {
                    let casting = n.cast_seen.is_some_and(|at| at.elapsed() < CAST_FRESH);
                    let resume = (!casting).then(|| Resume {
                        stream_id: n.stream_id.clone(),
                        position_ms: n.position_ms,
                        paused,
                        generation: n.generation,
                    });
                    (Some(n.session), resume)
                }
                None => (None, None),
            };
            // Held still until it is stopped, so a stream that breaks off isn't taken for the end of the video.
            if resume.is_some()
                && let Err(e) = self.pause()
            {
                tracing::warn!("couldn't pause after the VPN dropped: {}", e.message);
            }
            *self.torrent_start_error.write() =
                Some(format!("Bound network adapter '{adapter}' is disconnected — torrents are blocked until it reconnects"));
            {
                let mut vpn = self.vpn.lock();
                vpn.probe_failures = 0;
                vpn.lost = Some(Lost { adapter, old: backend.clone(), stop_session, resume });
            }
            self.emit(AppEvent::Notice { message: "VPN disconnected. Torrents are stopped until it's back.".into() });
            self.vpn_wake.notify_one();
        }
        // First of all the network: cleaning up the files can take a while.
        backend.halt().await;
        backend.shutdown().await;
        self.clear_streams_view();
    }

    pub(crate) fn vpn_is_lost(&self) -> bool {
        self.vpn.lock().lost.is_some()
    }

    /// Drop a pending reconnect, for example because the binding setting changed.
    pub(crate) fn forget_vpn_loss(&self) {
        let mut vpn = self.vpn.lock();
        vpn.probe_failures = 0;
        vpn.lost = None;
    }

    async fn stop_lost_playback(&self) {
        let Some(session) = self.vpn.lock().lost.as_mut().and_then(|l| l.stop_session.take()) else { return };
        let _no_start_meanwhile = self.play_lock.lock().await;
        if self.now_playing.lock().as_ref().is_none_or(|n| n.session != session) {
            return;
        }
        self.flush_progress(false).await;
        if let Err(e) = self.stop_player().await {
            tracing::warn!("player didn't stop after the VPN dropped: {}", e.message);
        }
        self.presence_sync(Some(PlaybackState::Idle), true).await;
    }

    /// Start the engine again once the adapter is back. Returns whether to keep watching.
    async fn recover_engine(self: &Arc<Self>, adapter: &str) -> bool {
        let Some((lost_adapter, old)) = self.vpn.lock().lost.as_ref().map(|l| (l.adapter.clone(), l.old.clone())) else {
            return self.torrent_backend().is_some();
        };
        let torrents_off = self.settings().await.is_ok_and(|s| !s.torrent_enabled);
        if lost_adapter != adapter || torrents_off {
            self.forget_vpn_loss();
            *self.torrent_start_error.write() = None;
            return false;
        }
        if self.torrent_backend().is_none() {
            if matches!(Self::probe_backend_adapter(old).await, AdapterHealth::Disconnected { .. } | AdapterHealth::Unknown) {
                return true;
            }
            self.ensure_torrent().await;
            if self.torrent_backend().is_none() {
                return true; // not ready yet: try again next time
            }
        }
        // A drop noticed just now still has its player to stop: leave it to the next look.
        let Some(lost) = self.vpn.lock().lost.take_if(|l| l.stop_session.is_none()) else { return true };
        self.emit(AppEvent::Notice { message: "VPN reconnected.".into() });
        if let Some(resume) = lost.resume {
            // On its own task: opening can take a while, and the adapter still needs watching meanwhile.
            let core = self.clone();
            tokio::spawn(async move { core.resume_after_reconnect(resume).await });
        }
        true
    }

    async fn resume_after_reconnect(&self, resume: Resume) {
        let mut claimed = None;
        self.play_generation.send_if_modified(|g| {
            if *g != resume.generation {
                return false;
            }
            *g += 1;
            claimed = Some(*g);
            true
        });
        let Some(generation) = claimed else { return };
        let position = (resume.position_ms > 0).then_some(resume.position_ms);
        match self.play_inner(&resume.stream_id, position.is_none(), position, generation).await {
            Ok(_) => {
                if !self.is_current_request(generation) || self.now_playing.lock().is_none() {
                    return;
                }
                if resume.paused
                    && let Err(e) = self.pause()
                {
                    tracing::warn!("couldn't pause the resumed playback: {}", e.message);
                }
                self.emit(AppEvent::PlaybackResumed);
            }
            Err((e, _)) => {
                self.request_came_to_nothing(generation).await;
                if !self.is_current_request(generation) {
                    return;
                }
                // Dropped again while opening: try once more after the next reconnect.
                if let Some(lost) = self.vpn.lock().lost.as_mut() {
                    lost.resume = Some(Resume { generation, ..resume });
                    return;
                }
                self.emit(AppEvent::Notice { message: format!("Couldn't resume playback: {}", e.message) });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{TorrentRequest, TorrentStream};
    use futures::future::BoxFuture;
    use parking_lot::Mutex;

    const ADAPTER: &str = "wgpia0";
    const MAGNET: &str = "magnet:?xt=urn:btih:00443214c74254b635cf84653a56d7c675be77df";

    struct Fake {
        health: Arc<Mutex<AdapterHealth>>,
        log: Arc<Mutex<Vec<&'static str>>>,
    }

    impl TorrentBackend for Fake {
        fn open<'a>(&'a self, _: TorrentRequest) -> BoxFuture<'a, Result<TorrentStream, String>> {
            self.log.lock().push("open");
            Box::pin(async { Ok(TorrentStream { url: "http://127.0.0.1:42000/t/1/video.mkv".into(), title: None }) })
        }
        fn check_bound_adapter(&self) -> AdapterHealth {
            self.health.lock().clone()
        }
        fn halt<'a>(&'a self) -> BoxFuture<'a, ()> {
            self.log.lock().push("halt");
            Box::pin(async {})
        }
        fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
            Box::pin(async {})
        }
    }

    struct Rig {
        core: Arc<AppCore>,
        health: Arc<Mutex<AdapterHealth>>,
        log: Arc<Mutex<Vec<&'static str>>>,
        events: broadcast::Receiver<AppEvent>,
    }

    impl Rig {
        /// Binding on (unless not asked for), a torrent playing five minutes in.
        async fn playing(bound: bool) -> Self {
            let core = crate::profiles::tests::core().await;
            if bound {
                core.set_torrent_bind(true, Some(ADAPTER.into())).await.unwrap();
            }
            let health = Arc::new(Mutex::new(AdapterHealth::Healthy));
            let log = Arc::new(Mutex::new(Vec::new()));
            let (h, l) = (health.clone(), log.clone());
            core.set_torrent_factory(Arc::new(move || {
                l.lock().push("start");
                *h.lock() = AdapterHealth::Healthy; // a new engine records the adapter as it now is
                let engine = Arc::new(Fake { health: h.clone(), log: l.clone() }) as Arc<dyn TorrentBackend>;
                Box::pin(async move { Ok(engine) })
            }));
            let events = core.subscribe();
            core.play_direct(MAGNET).await.unwrap();
            core.now_playing.lock().as_mut().unwrap().position_ms = 300_000;
            Self { core, health, log, events }
        }

        fn set(&self, health: AdapterHealth) {
            *self.health.lock() = health;
        }

        fn log(&self) -> Vec<&'static str> {
            std::mem::take(&mut *self.log.lock())
        }

        fn messages(&mut self) -> Vec<String> {
            let mut out = Vec::new();
            while let Ok(e) = self.events.try_recv() {
                match e {
                    AppEvent::Notice { message } => out.push(message),
                    AppEvent::PlaybackResumed => out.push("resumed".into()),
                    _ => {}
                }
            }
            out
        }

        async fn until_resumed(&self) {
            for _ in 0..200 {
                if self.core.now_playing.lock().is_some() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("playback didn't resume");
        }
    }

    fn down() -> AdapterHealth {
        AdapterHealth::Disconnected { adapter: ADAPTER.into() }
    }

    #[tokio::test]
    async fn a_drop_stops_engine_and_playback_and_waits_for_the_same_adapter() {
        let mut rig = Rig::playing(true).await;
        assert_eq!(rig.log(), ["start", "open"]);
        rig.messages();
        rig.set(down());
        assert!(rig.core.vpn_tick().await);
        assert!(rig.core.vpn_tick().await);
        assert_eq!(rig.log(), ["halt"], "no new engine while the adapter is gone");
        assert!(rig.core.torrent_backend().is_none());
        assert!(rig.core.now_playing.lock().is_none());
        assert_eq!(rig.messages(), ["VPN disconnected. Torrents are stopped until it's back."]);
        assert!(rig.core.torrent_start_error().is_some_and(|e| e.contains(ADAPTER)));
    }

    #[tokio::test]
    async fn a_reconnect_restarts_the_engine_and_resumes_in_place() {
        let mut rig = Rig::playing(true).await;
        rig.set(down());
        rig.core.vpn_tick().await;
        rig.log();
        rig.messages();
        rig.set(AdapterHealth::Healthy);
        rig.core.vpn_tick().await;
        rig.until_resumed().await;
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert_eq!(rig.log(), ["start", "open"]);
        assert_eq!(rig.core.now_playing.lock().as_ref().unwrap().position_ms, 300_000);
        assert_eq!(rig.messages(), ["VPN reconnected.", "resumed"]);
    }

    #[tokio::test]
    async fn an_address_change_halts_the_old_engine_before_starting_another() {
        let rig = Rig::playing(true).await;
        rig.log();
        rig.set(AdapterHealth::Changed { adapter: ADAPTER.into() });
        rig.core.vpn_tick().await;
        rig.until_resumed().await;
        assert_eq!(rig.log(), ["halt", "start", "open"]);
    }

    #[tokio::test]
    async fn stopping_while_disconnected_cancels_the_resume() {
        let rig = Rig::playing(true).await;
        rig.set(down());
        rig.core.vpn_tick().await;
        rig.log();
        rig.core.stop().await.unwrap();
        rig.set(AdapterHealth::Healthy);
        rig.core.vpn_tick().await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(rig.log(), ["start"]);
        assert!(rig.core.now_playing.lock().is_none());
    }

    #[tokio::test]
    async fn one_failed_look_is_ignored_and_two_count_as_a_drop() {
        let rig = Rig::playing(true).await;
        rig.log();
        rig.set(AdapterHealth::Unknown);
        rig.core.vpn_tick().await;
        assert!(rig.core.torrent_backend().is_some());
        rig.core.vpn_tick().await;
        assert!(rig.core.torrent_backend().is_none());
        assert_eq!(rig.log(), ["halt"]);
    }

    #[tokio::test]
    async fn without_binding_there_is_nothing_to_watch() {
        let rig = Rig::playing(false).await;
        rig.log();
        rig.set(down());
        assert!(!rig.core.vpn_tick().await);
        assert!(rig.core.torrent_backend().is_some());
        assert!(rig.log().is_empty());
    }
}
