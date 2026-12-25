#![allow(dead_code)]
use nimbus_playback::{EventSink, MediaSource, PlaybackState, Player, PlayerError, PlayerEvent, PlayerSnapshot};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// Records what the application asks of it; tests drive events through `sink`.
pub struct FakePlayer {
    pub sink: EventSink,
    pub prepared: Mutex<Vec<MediaSource>>,
    pub snap: Mutex<PlayerSnapshot>,
    /// How long `prepare` takes, like a player opening a slow stream.
    pub prepare_ms: AtomicU64,
    /// Take subtitles while playing, like mpv, instead of with the source.
    pub subtitles_later: AtomicBool,
    pub subtitles: Mutex<Vec<nimbus_playback::SubtitleFile>>,
    /// Make `stop` stop, but report an error.
    pub stop_fails: AtomicBool,
}

impl FakePlayer {
    /// About the source last prepared.
    pub fn emit(&self, e: PlayerEvent) {
        self.emit_about(self.prepared.lock().unwrap().last().map_or(0, |s| s.session), e);
    }

    pub fn emit_about(&self, session: u64, e: PlayerEvent) {
        if let PlayerEvent::StateChanged { state } = &e {
            self.snap.lock().unwrap().state = *state;
        }
        if let PlayerEvent::Position { position_ms, duration_ms } = &e {
            let mut s = self.snap.lock().unwrap();
            s.position_ms = *position_ms;
            s.duration_ms = *duration_ms;
        }
        if let PlayerEvent::TracksChanged { tracks } = &e {
            self.snap.lock().unwrap().tracks = tracks.clone();
        }
        if let PlayerEvent::VolumeChanged { volume, muted } = &e {
            let mut s = self.snap.lock().unwrap();
            s.volume = *volume;
            s.muted = *muted;
        }
        (self.sink)(session, e);
    }
}

impl Player for FakePlayer {
    fn prepare(&self, source: MediaSource) -> Result<(), PlayerError> {
        std::thread::sleep(std::time::Duration::from_millis(self.prepare_ms.load(Ordering::SeqCst)));
        self.prepared.lock().unwrap().push(source);
        self.snap.lock().unwrap().state = PlaybackState::Playing;
        Ok(())
    }
    fn play(&self) -> Result<(), PlayerError> {
        Ok(())
    }
    fn pause(&self) -> Result<(), PlayerError> {
        Ok(())
    }
    fn seek(&self, position_ms: i64) -> Result<(), PlayerError> {
        self.snap.lock().unwrap().position_ms = position_ms;
        Ok(())
    }
    fn select_audio_track(&self, _: i64) -> Result<(), PlayerError> {
        Ok(())
    }
    fn select_subtitle_track(&self, _: Option<i64>) -> Result<(), PlayerError> {
        Ok(())
    }
    fn adds_subtitles_while_playing(&self) -> bool {
        self.subtitles_later.load(Ordering::SeqCst)
    }
    fn add_subtitle(&self, s: nimbus_playback::SubtitleFile) -> Result<(), PlayerError> {
        self.subtitles.lock().unwrap().push(s);
        Ok(())
    }
    fn set_subtitle_delay(&self, _: i64) -> Result<(), PlayerError> {
        Ok(())
    }
    fn set_volume(&self, _: f64) -> Result<(), PlayerError> {
        Ok(())
    }
    fn set_muted(&self, _: bool) -> Result<(), PlayerError> {
        Ok(())
    }
    fn stop(&self) -> Result<(), PlayerError> {
        self.snap.lock().unwrap().state = PlaybackState::Idle;
        if self.stop_fails.load(Ordering::SeqCst) { Err(PlayerError::Command("stop".into())) } else { Ok(()) }
    }
    fn snapshot(&self) -> PlayerSnapshot {
        self.snap.lock().unwrap().clone()
    }
}

pub async fn core_with_fake() -> (Arc<nimbus_application::AppCore>, Arc<FakePlayer>) {
    let holder: Arc<Mutex<Option<Arc<FakePlayer>>>> = Arc::new(Mutex::new(None));
    let h2 = holder.clone();
    let core = nimbus_application::AppCore::start_in_memory(move |sink| {
        let p = Arc::new(FakePlayer {
            sink,
            prepared: Mutex::new(vec![]),
            snap: Mutex::new(PlayerSnapshot::default()),
            prepare_ms: AtomicU64::new(0),
            subtitles_later: AtomicBool::new(false),
            subtitles: Mutex::new(vec![]),
            stop_fails: AtomicBool::new(false),
        });
        *h2.lock().unwrap() = Some(p.clone());
        p
    })
    .await
    .unwrap();
    let fake = holder.lock().unwrap().clone().unwrap();
    (core, fake)
}

/// A core keeping its data in `dir`, so a test can start it again as the next run would.
pub async fn core_in(dir: &std::path::Path) -> Arc<nimbus_application::AppCore> {
    nimbus_application::AppCore::start(dir, move |sink| {
        Arc::new(FakePlayer {
            sink,
            prepared: Mutex::new(vec![]),
            snap: Mutex::new(PlayerSnapshot::default()),
            prepare_ms: AtomicU64::new(0),
            subtitles_later: AtomicBool::new(false),
            subtitles: Mutex::new(vec![]),
            stop_fails: AtomicBool::new(false),
        })
    })
    .await
    .unwrap()
}

pub async fn mock() -> std::net::SocketAddr {
    nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()).await.unwrap()
}

pub async fn eventually<F, Fut>(f: F)
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    for _ in 0..100 {
        if f().await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("condition not met");
}

pub async fn eventually_within<F, Fut>(secs: u64, f: F)
where
    F: Fn() -> Fut,
    Fut: std::future::Future<Output = bool>,
{
    let until = std::time::Instant::now() + std::time::Duration::from_secs(secs);
    while std::time::Instant::now() < until {
        if f().await {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("condition not met within {secs}s");
}
