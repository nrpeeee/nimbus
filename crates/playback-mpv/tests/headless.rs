//! Runs real libmpv (no window, no audio) against the mock provider.
//! Skipped automatically when libmpv isn't installed.

use nimbus_playback::{MediaSource, PlaybackState, Player, PlayerEvent, SubtitleFile, TrackKind};
use nimbus_playback_mpv::{MpvConfig, MpvPlayer};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

fn player() -> Option<(MpvPlayer, Arc<Mutex<Vec<PlayerEvent>>>)> {
    let events = Arc::new(Mutex::new(Vec::new()));
    let e2 = events.clone();
    let p = MpvPlayer::new(
        MpvConfig { headless: true, hardware_decoding: false, embed_window: None, surface: None },
        Arc::new(move |_, e| e2.lock().unwrap().push(e)),
    );
    match p.probe() {
        Ok(v) => {
            eprintln!("using {v}");
            Some((p, events))
        }
        Err(e) => {
            eprintln!("skipping: {e}");
            None
        }
    }
}

fn wait_for(p: &MpvPlayer, what: &str, timeout: Duration, f: impl Fn(&nimbus_playback::PlayerSnapshot) -> bool) {
    let t = Instant::now();
    while t.elapsed() < timeout {
        if f(&p.snapshot()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("timed out waiting for {what}: {:?}", p.snapshot());
}

fn source(url: String) -> MediaSource {
    MediaSource {
        url,
        headers: vec![],
        title: "Test".into(),
        start_ms: Some(10_000),
        subtitles: vec![],
        audio_languages: vec!["spa".into()],
        subtitle_languages: vec!["eng".into()],
        tuning: Default::default(),
        dolby_vision: false,
        session: 1,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_seeks_switches_tracks_and_ends() {
    let Some((p, events)) = player() else { return };
    let addr = nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()).await.unwrap();
    let base = format!("http://{addr}");
    tokio::task::spawn_blocking(move || {
        p.prepare(source(format!("{base}/media/1080/sample.mp4"))).unwrap();
        // While the video is still opening: they wait their turn. The French one comes first but isn't wanted.
        let subtitle = |lang: &str, select| {
            let path = std::env::temp_dir().join(format!("nimbus-headless-{}-{lang}.srt", std::process::id()));
            std::fs::write(&path, "1\n00:00:01,000 --> 00:01:20,000\nHello\n").unwrap();
            SubtitleFile { path, lang: lang.into(), title: lang.into(), select, session: 1 }
        };
        p.add_subtitle(subtitle("fre", false)).unwrap();
        p.add_subtitle(subtitle("eng", true)).unwrap();
        p.add_subtitle(subtitle("ger", true)).unwrap(); // something is showing by then
        p.add_subtitle(SubtitleFile { session: 7, ..subtitle("ita", true) }).unwrap(); // for some other video
        wait_for(&p, "playing", Duration::from_secs(15), |s| s.state == PlaybackState::Playing);
        wait_for(&p, "resume position", Duration::from_secs(5), |s| s.position_ms >= 10_000 && s.duration_ms > 89_000);

        wait_for(&p, "tracks", Duration::from_secs(5), |s| {
            s.tracks.iter().filter(|t| t.kind == TrackKind::Subtitle && t.external).count() == 3
                && s.tracks.iter().any(|t| t.kind == TrackKind::Subtitle && t.selected)
        });
        let snap = p.snapshot();
        let audio: Vec<_> = snap.tracks.iter().filter(|t| t.kind == TrackKind::Audio).collect();
        assert_eq!(audio.len(), 2);
        let selected = audio.iter().find(|t| t.selected).unwrap();
        assert_eq!(selected.lang.as_deref(), Some("spa"), "alang preference applied");
        let subs: Vec<_> = snap.tracks.iter().filter(|t| t.kind == TrackKind::Subtitle).map(|t| (t.lang.as_deref(), t.selected)).collect();
        assert_eq!(subs, [(Some("fre"), false), (Some("eng"), true), (Some("ger"), false)]);

        let english = audio.iter().find(|t| t.lang.as_deref() == Some("eng")).unwrap().id;
        p.select_audio_track(english).unwrap();
        wait_for(&p, "audio switch", Duration::from_secs(5), |s| {
            s.tracks.iter().any(|t| t.kind == TrackKind::Audio && t.id == english && t.selected)
        });

        p.pause().unwrap();
        wait_for(&p, "paused", Duration::from_secs(5), |s| s.state == PlaybackState::Paused);
        // Seeking while paused yields one time-pos change; it must reach listeners.
        p.seek(45_000).unwrap();
        let t = Instant::now();
        loop {
            let got = events.lock().unwrap().iter().rev().find_map(|e| match e {
                PlayerEvent::Position { position_ms, .. } => Some(*position_ms),
                _ => None,
            });
            if got.is_some_and(|p| (44_000..47_000).contains(&p)) {
                break;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "position event after paused seek never arrived: {got:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
        p.set_subtitle_delay(-250).unwrap();
        wait_for(&p, "sub delay", Duration::from_secs(5), |s| s.subtitle_delay_ms == -250);
        p.seek(86_000).unwrap();
        p.play().unwrap();
        wait_for(&p, "ended", Duration::from_secs(15), |s| s.state == PlaybackState::Ended);

        p.stop().unwrap();
        assert_eq!(p.snapshot().state, PlaybackState::Idle);
        let ev = events.lock().unwrap();
        assert!(ev.iter().any(|e| matches!(e, PlayerEvent::Position { .. })));
        assert!(ev.iter().any(|e| matches!(e, PlayerEvent::StateChanged { state: PlaybackState::Ended })));
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn paused_with_nothing_left_to_load_it_stops_reporting_the_download() {
    let Some((p, events)) = player() else { return };
    let addr = nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()).await.unwrap();
    tokio::task::spawn_blocking(move || {
        p.prepare(source(format!("http://{addr}/media/1080/sample.mp4"))).unwrap();
        wait_for(&p, "playing", Duration::from_secs(15), |s| s.state == PlaybackState::Playing);
        p.pause().unwrap();
        wait_for(&p, "paused", Duration::from_secs(5), |s| s.state == PlaybackState::Paused);
        let reports = || events.lock().unwrap().iter().filter(|e| matches!(e, PlayerEvent::NetStats { .. })).count();
        std::thread::sleep(Duration::from_secs(3)); // the small file is all in by now
        let (before, buffered) = (reports(), p.snapshot().buffered_ms);
        assert!(before > 0 && buffered > 0, "{before} reports, {buffered} ms buffered");
        std::thread::sleep(Duration::from_secs(4));
        assert!(reports() - before <= 2, "{} reports in 4 s", reports() - before);
        assert_eq!(p.snapshot().buffered_ms, buffered, "still there for whoever asks");
        p.stop().unwrap();
    })
    .await
    .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_source_reports_an_error() {
    let Some((p, _)) = player() else { return };
    let addr = nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()).await.unwrap();
    tokio::task::spawn_blocking(move || {
        p.prepare(source(format!("http://{addr}/does-not-exist.mp4"))).unwrap();
        wait_for(&p, "failure", Duration::from_secs(15), |s| s.state == PlaybackState::Failed && s.error.is_some());
        p.stop().unwrap();
    })
    .await
    .unwrap();
}

/// An HLS playlist served over HTTP must not be able to pull in local files.
#[tokio::test(flavor = "multi_thread")]
async fn hls_playlist_cannot_read_local_files() {
    let Some((p, _)) = player() else { return };
    let secret = std::env::temp_dir().join(format!("nimbus-secret-{}.ts", std::process::id()));
    std::fs::copy(nimbus_test_fixtures::default_media_path(), &secret).unwrap();
    let playlist =
        format!("#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:90\n#EXTINF:90.0,\nfile://{}\n#EXT-X-ENDLIST\n", secret.display());
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        use std::io::{Read, Write};
        for mut s in listener.incoming().flatten() {
            let mut buf = [0u8; 2048];
            let _ = s.read(&mut buf);
            let _ = write!(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                playlist.len(),
                playlist
            );
        }
    });
    tokio::task::spawn_blocking(move || {
        let mut s = source(format!("http://127.0.0.1:{port}/index.m3u8"));
        s.subtitles.clear();
        s.start_ms = None;
        p.prepare(s).unwrap();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(10) {
            let snap = p.snapshot();
            assert!(snap.position_ms < 1_000 || snap.state != PlaybackState::Playing, "local file was played: {snap:?}");
            if snap.state == PlaybackState::Failed || snap.state == PlaybackState::Ended {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        assert_ne!(p.snapshot().state, PlaybackState::Playing);
        p.stop().unwrap();
    })
    .await
    .unwrap();
    std::fs::remove_file(secret).ok();
}
