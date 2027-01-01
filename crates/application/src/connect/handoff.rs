//! Playback handoff, both ends of it. Finding sources and starting a video can take far longer than one request should,
//! so the receiver works in the background and the sender asks until it knows how it went:
//!
//! * Each handoff has an id. Sending the same one again never starts the video twice: it asks how the first is doing.
//! * On the local network the receiver answers within [`ANSWER_WITHIN`]: with the result if it has one, else "pending".
//! * Through the sync server it answers once, with the result.
//!
//! Older versions still work at either end. An older sender gives up after five seconds and has no id, but gets its
//! answer in time. An older receiver answers once it is done, without mentioning the id; it is waited for and never asked
//! twice, because it would start over.

use super::{LAN_TIMEOUT, LanFailure};
use crate::{AppCore, AppError, AppResult, ErrorCode};
use nimbus_domain::PlayableRef;
use nimbus_sync_protocol::{ConnectCommand, HandoffRequest, HandoffState, RemotePlaybackStatus};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, watch};
use uuid::Uuid;

/// How long the receiver works on it before it answers "pending". Well inside the five seconds an older sender waits.
const ANSWER_WITHIN: Duration = Duration::from_secs(2);
/// How long the sender waits for the video to start on the other device.
const RESULT_WITHIN: Duration = Duration::from_secs(120);
/// How long the sender waits for one answer from a receiver that is known to answer quickly.
const POLL_WITHIN: Duration = Duration::from_secs(10);
/// Unanswered questions in a row before the other device is given up on.
const MAX_MISSES: u32 = 3;
const MAX_ERROR_CHARS: usize = 200;

type Outcome = Option<AppResult<RemotePlaybackStatus>>;

/// The handoff last received: under way, or how it ended.
pub(super) struct ReceivedHandoff {
    pub number: u64,
    from: Uuid,
    request: HandoffRequest,
    outcome: watch::Receiver<Outcome>,
}

impl ReceivedHandoff {
    fn is_repeat(&self, from: Uuid, request: &HandoffRequest) -> bool {
        if self.from != from {
            return false;
        }
        match (self.request.handoff_id, request.handoff_id) {
            (Some(a), Some(b)) => a == b,
            // From an older version, or relayed by an older sync server, which drops the id.
            _ => {
                let plain = |r: &HandoffRequest| HandoffRequest { handoff_id: None, ..r.clone() };
                self.outcome.borrow().is_none() && plain(&self.request) == plain(request)
            }
        }
    }
}

/// A handoff sent through the sync server, whose result will arrive on the presence stream.
pub(super) struct AwaitedHandoff {
    pub target: Uuid,
    id: Uuid,
    pub statuses: mpsc::UnboundedSender<RemotePlaybackStatus>,
}

/// What a status from the receiver says about handoff `id`. `None`: nothing yet.
fn outcome_of(status: RemotePlaybackStatus, id: Uuid) -> Outcome {
    match &status.handoff {
        Some(h) if h.id != id || h.pending => None,
        Some(HandoffState { error: Some(e), .. }) => Some(Err(AppError::invalid(e.clone()))),
        Some(_) => Some(Ok(status)),
        None if status.state == "failed" => Some(Err(AppError::invalid("The other device couldn't start the video"))),
        // An older version, or an older sync server in between. It says what it plays once it plays it.
        None => status.title.is_some().then_some(Ok(status)),
    }
}

impl AppCore {
    // ───────── sending ─────────

    /// Hand off the requested title (ZERO raw stream URLs!) to `target_device_id`, wait until it plays there, then pause
    /// it here. Uses pinned LAN mTLS when reachable & paired; falls back to Sync presence when remote.
    pub async fn connect_handoff(&self, target_device_id: Uuid, mut request: HandoffRequest) -> AppResult<RemotePlaybackStatus> {
        request.validate().map_err(|e| AppError::invalid(e.to_string()))?;
        request.handoff_id = Some(Uuid::new_v4());
        let title = request.target.clone();
        let status = self.send_handoff(target_device_id, request).await?;
        self.pause_if_playing(&title);
        self.set_remote_status(status.clone());
        Ok(status)
    }

    /// Something else may have been started here while the other device was getting ready: that is left alone.
    fn pause_if_playing(&self, title: &PlayableRef) {
        let playing = self.now_playing.lock().as_ref().is_some_and(|n| n.target == *title);
        if playing && let Err(e) = self.pause() {
            tracing::warn!("couldn't pause after a handoff: {}", e.message);
        }
    }

    async fn send_handoff(&self, target: Uuid, request: HandoffRequest) -> AppResult<RemotePlaybackStatus> {
        let (lan, sync_online) = self.connect_route(target).await?;
        if let Some((addr, pin)) = lan {
            match self.lan_handoff(addr, &pin, &request).await {
                Ok(status) => return Ok(status),
                // Only if it never got there: sent both ways, an older version would start it twice.
                Err(LanFailure::NotDelivered(e)) if sync_online => {
                    tracing::debug!(error = %e.message, "LAN handoff failed; falling back to Sync presence");
                }
                Err(e) => return Err(e.into_error()),
            }
        }
        if !sync_online {
            return Err(AppError::not_found("That Nimbus device isn't paired or online right now"));
        }
        self.relayed_handoff(target, request).await
    }

    async fn lan_handoff(&self, addr: SocketAddr, pin: &str, request: &HandoffRequest) -> Result<RemotePlaybackStatus, LanFailure> {
        let command = ConnectCommand::Handoff { request: request.clone() };
        let gives_up = Instant::now() + RESULT_WITHIN;
        let mut status = self.lan_exchange(addr, pin, command.clone(), RESULT_WITHIN).await?;
        let mut misses = 0;
        while status.handoff.as_ref().is_some_and(|h| h.pending && Some(h.id) == request.handoff_id) {
            if Instant::now() >= gives_up {
                return Err(LanFailure::NoAnswer(AppError::new(
                    ErrorCode::Network,
                    "The other device is taking too long to start the video",
                )));
            }
            // It holds each answer back while it works; this only keeps a hasty one from being asked non-stop.
            tokio::time::sleep(Duration::from_millis(250)).await;
            match self.lan_exchange(addr, pin, command.clone(), POLL_WITHIN).await {
                Ok(s) => (status, misses) = (s, 0),
                Err(LanFailure::Refused(e)) => return Err(LanFailure::Refused(e)),
                Err(e) => {
                    misses += 1;
                    if misses >= MAX_MISSES {
                        return Err(LanFailure::NoAnswer(e.into_error()));
                    }
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }
        }
        Ok(status)
    }

    async fn relayed_handoff(&self, target: Uuid, request: HandoffRequest) -> AppResult<RemotePlaybackStatus> {
        let id = request.handoff_id.unwrap_or_default();
        let (tx, mut statuses) = mpsc::unbounded_channel();
        self.connect.lock().awaited_handoff = Some(AwaitedHandoff { target, id, statuses: tx });
        let result = async {
            self.relay_connect_command(target, ConnectCommand::Handoff { request }).await?;
            let answered = async {
                while let Some(status) = statuses.recv().await {
                    if let Some(outcome) = outcome_of(status, id) {
                        return outcome;
                    }
                }
                Err(AppError::invalid("Another video was sent instead"))
            };
            let late = |_| AppError::new(ErrorCode::Network, "Device didn't answer in time");
            tokio::time::timeout(RESULT_WITHIN, answered).await.map_err(late)?
        }
        .await;
        let mut rt = self.connect.lock();
        if rt.awaited_handoff.as_ref().is_some_and(|a| a.id == id) {
            rt.awaited_handoff = None;
        }
        result
    }

    // ───────── receiving ─────────

    /// Start on a handoff, unless it is the one already received. Where its outcome will be, either way.
    fn begin_handoff(self: &Arc<Self>, from: Uuid, from_name: &str, request: &HandoffRequest) -> watch::Receiver<Outcome> {
        let mut rt = self.connect.lock();
        if let Some(known) = rt.received_handoff.as_ref().filter(|h| h.is_repeat(from, request)) {
            return known.outcome.clone();
        }
        let number = rt.received_handoff.as_ref().map_or(0, |h| h.number + 1);
        let (done, outcome) = watch::channel(None);
        rt.received_handoff = Some(ReceivedHandoff { number, from, request: request.clone(), outcome: outcome.clone() });
        drop(rt);
        let (core, name, request) = (self.clone(), from_name.to_owned(), request.clone());
        tokio::spawn(async move {
            let result = core.execute_handoff(request, &name, None, Some(number)).await;
            done.send_replace(Some(result));
        });
        outcome
    }

    /// Whether handoff `number` is still the last one received.
    pub(super) fn is_latest_handoff(&self, number: u64) -> bool {
        self.connect.lock().received_handoff.as_ref().is_some_and(|h| h.number == number)
    }

    /// A handoff over the local network: the result if it is there soon, otherwise that it is under way.
    pub(super) async fn answer_lan_handoff(
        self: &Arc<Self>,
        from: Uuid,
        from_name: &str,
        request: HandoffRequest,
    ) -> AppResult<RemotePlaybackStatus> {
        let mut outcome = self.begin_handoff(from, from_name, &request);
        let id = request.handoff_id;
        match tokio::time::timeout(ANSWER_WITHIN, finished(&mut outcome)).await {
            Ok(result) => {
                let handoff = id.map(|id| HandoffState { id, pending: false, error: None });
                Ok(RemotePlaybackStatus { handoff, ..result? })
            }
            Err(_) => {
                let handoff = id.map(|id| HandoffState { id, pending: true, error: None });
                let (state, position_ms) = ("resolving".to_owned(), request.position_ms);
                // Not what may still be playing here from before.
                Ok(RemotePlaybackStatus { state, title: None, position_ms, duration_ms: 0, handoff, ..self.local_playback_status().await? })
            }
        }
    }

    /// A handoff through the sync server: do it, then report how it went, also if it failed.
    pub(super) async fn answer_relayed_handoff(self: &Arc<Self>, from: Uuid, from_name: &str, request: HandoffRequest) {
        let mut outcome = self.begin_handoff(from, from_name, &request);
        let result = finished(&mut outcome).await;
        let error = result.as_ref().err().map(|e| e.message.chars().take(MAX_ERROR_CHARS).collect::<String>());
        let status = match result {
            Ok(status) => Ok(status),
            Err(_) => self.local_playback_status().await.map(|s| RemotePlaybackStatus { state: "failed".into(), title: None, ..s }),
        };
        let Ok(status) = status else { return };
        let handoff = request.handoff_id.map(|id| HandoffState { id, pending: false, error });
        let status = ConnectCommand::Status { status: RemotePlaybackStatus { handoff, ..status } };
        if let Err(e) = self.relay_connect_command(from, status).await {
            tracing::warn!("couldn't report how a handoff went: {}", e.message);
        }
    }
}

async fn finished(outcome: &mut watch::Receiver<Outcome>) -> AppResult<RemotePlaybackStatus> {
    let done = outcome.wait_for(Option::is_some).await.ok().and_then(|o| o.clone());
    done.unwrap_or_else(|| Err(AppError::new(ErrorCode::Player, "Starting the video was interrupted")))
}

const _: () = assert!(ANSWER_WITHIN.as_millis() < LAN_TIMEOUT.as_millis());

#[cfg(test)]
mod tests {
    use super::super::certs::{DeviceIdentity, build_server_config};
    use super::super::protocol::{LanEnvelope, read_frame, write_frame};
    use super::super::{LanPeer, tests::showing_tv};
    use super::*;
    use crate::Installed;
    use nimbus_domain::{MediaDetails, MediaId, MediaType, StreamDescriptor, SubtitleDescriptor};
    use nimbus_local_store::PairedDeviceRow;
    use nimbus_playback::{MediaSource, Player, PlayerError, PlayerSnapshot};
    use nimbus_provider_api::{CatalogPage, CatalogRequest, MediaProvider, ProviderError, ProviderManifest};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::net::TcpListener;
    use tokio::sync::Semaphore;
    use tokio_rustls::TlsAcceptor;

    /// Counts how often it was started and paused.
    #[derive(Default)]
    struct Counting {
        prepared: AtomicUsize,
        paused: AtomicUsize,
    }

    impl Player for Counting {
        fn prepare(&self, _: MediaSource) -> Result<(), PlayerError> {
            self.prepared.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn play(&self) -> Result<(), PlayerError> {
            Ok(())
        }
        fn pause(&self) -> Result<(), PlayerError> {
            self.paused.fetch_add(1, Ordering::SeqCst);
            Ok(())
        }
        fn seek(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn select_audio_track(&self, _: i64) -> Result<(), PlayerError> {
            Ok(())
        }
        fn select_subtitle_track(&self, _: Option<i64>) -> Result<(), PlayerError> {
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
            Ok(())
        }
        fn snapshot(&self) -> PlayerSnapshot {
            PlayerSnapshot::default()
        }
    }

    /// An add-on that answers for sources only when `open` lets it, counting the questions.
    struct Gated {
        inner: Arc<dyn MediaProvider>,
        open: Arc<Semaphore>,
        asked: Arc<AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl MediaProvider for Gated {
        fn manifest(&self) -> &ProviderManifest {
            self.inner.manifest()
        }
        async fn get_catalog(&self, r: &CatalogRequest) -> Result<CatalogPage, ProviderError> {
            self.inner.get_catalog(r).await
        }
        async fn get_metadata(&self, t: MediaType, id: &MediaId) -> Result<Option<MediaDetails>, ProviderError> {
            self.inner.get_metadata(t, id).await
        }
        async fn get_streams(&self, target: &PlayableRef) -> Result<Vec<StreamDescriptor>, ProviderError> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let _open = self.open.acquire().await.unwrap();
            self.inner.get_streams(target).await
        }
        async fn get_subtitles(&self, target: &PlayableRef) -> Result<Vec<SubtitleDescriptor>, ProviderError> {
            self.inner.get_subtitles(target).await
        }
    }

    struct Device {
        core: Arc<AppCore>,
        player: Arc<Counting>,
        open: Arc<Semaphore>,
        asked: Arc<AtomicUsize>,
    }

    /// A device with the fixture add-on, whose sources wait for `open` if `gated`.
    async fn device(gated: bool) -> Device {
        let addr = nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()).await.unwrap();
        let player = Arc::new(Counting::default());
        let for_core = player.clone();
        let core = AppCore::start_in_memory(move |_| for_core).await.unwrap();
        core.approve_host(&addr.to_string()).await.unwrap();
        core.install_provider(&format!("http://{addr}/stremio/manifest.json")).await.unwrap();
        let (open, asked) = (Arc::new(Semaphore::new(usize::from(!gated))), Arc::new(AtomicUsize::new(0)));
        {
            let mut list = core.providers.write();
            let Installed { provider: inner, manifest_url, .. } = list.pop().unwrap();
            let provider = Arc::new(Gated { inner, open: open.clone(), asked: asked.clone() });
            list.push(Installed { provider, manifest_url, enabled: true, problem: None });
        }
        Device { core, player, open, asked }
    }

    /// Make `core` reach device `id` at `addr`, as if it had been found and paired.
    async fn know(core: &Arc<AppCore>, id: Uuid, addr: SocketAddr, fingerprint: &str) {
        let row = PairedDeviceRow {
            device_id: id.to_string(),
            device_name: "TV".into(),
            platform: "test".into(),
            cert_fingerprint: fingerprint.into(),
            paired_at: String::new(),
            last_seen_at: String::new(),
        };
        core.db(move |s| s.upsert_paired_device(&row)).await.unwrap();
        let (device_name, platform) = ("TV".to_owned(), "test".to_owned());
        let peer = LanPeer { device_id: id, device_name, platform, fingerprint: fingerprint.into(), addr };
        core.connect.lock().lan_peers.insert(id, peer);
    }

    /// Pair `phone` with `tv`, both ways. The TV's id.
    async fn pair(phone: &Arc<AppCore>, tv: &Arc<AppCore>) -> Uuid {
        let status = tv.connect_set_enabled(true).await.unwrap();
        let addr = SocketAddr::from(([127, 0, 0, 1], status.lan_port.unwrap()));
        let code = tv.connect_pair_start().await.unwrap().code;
        phone.pair_with_addr(addr, Some(status.cert_fingerprint.clone()), code).await.unwrap();
        know(phone, status.device_id, addr, &status.cert_fingerprint).await;
        status.device_id
    }

    fn movie(id: &str) -> PlayableRef {
        PlayableRef { media_type: MediaType::Movie, id: MediaId::from_stremio(id).unwrap(), video_id: None }
    }

    fn request(id: &str) -> HandoffRequest {
        HandoffRequest {
            profile_id: "default".into(),
            target: movie(id),
            provider_hint: None,
            binge_group: None,
            position_ms: 15_000,
            audio_lang: None,
            subtitle_lang: None,
            sub_delay_ms: None,
            handoff_id: None,
        }
    }

    async fn play(d: &Device, id: &str) {
        let first = d.core.streams(movie(id)).await.unwrap().streams.into_iter().find(|s| s.playable).unwrap();
        d.core.play(&first.id, true).await.unwrap();
    }

    #[tokio::test]
    async fn a_slow_handoff_succeeds_once_and_then_pauses_the_sender() {
        let (phone, tv) = (device(false).await, device(true).await);
        let tv_id = pair(&phone.core, &tv.core).await;
        play(&phone, "nmock:1").await;
        let mut events = tv.core.subscribe();
        let sender = phone.core.clone();
        let sending = tokio::spawn(async move { sender.connect_handoff(tv_id, request("nmock:1")).await });

        // Longer than the sender used to wait in all.
        tokio::time::sleep(LAN_TIMEOUT + Duration::from_millis(500)).await;
        assert!(!sending.is_finished());
        assert_eq!(phone.player.paused.load(Ordering::SeqCst), 0, "it plays on here until it plays there");
        tv.open.add_permits(1);

        let status = sending.await.unwrap().unwrap();
        assert_eq!((status.device_id, status.position_ms), (tv_id, 15_000));
        assert!(status.title.is_some());
        assert_eq!(phone.player.paused.load(Ordering::SeqCst), 1);
        assert_eq!((tv.asked.load(Ordering::SeqCst), tv.player.prepared.load(Ordering::SeqCst)), (1, 1), "asking again starts nothing");
        let shown = std::iter::from_fn(|| events.try_recv().ok()).filter(|e| matches!(e, crate::AppEvent::PlaybackResumed)).count();
        assert_eq!(shown, 1, "the receiver is told to show the player");
        tv.core.connect_shutdown();
    }

    #[tokio::test]
    async fn a_late_failure_reaches_the_sender_which_plays_on() {
        let (phone, tv) = (device(false).await, device(true).await);
        let tv_id = pair(&phone.core, &tv.core).await;
        play(&phone, "nmock:1").await;
        let sender = phone.core.clone();
        let sending = tokio::spawn(async move { sender.connect_handoff(tv_id, request("nmock:does-not-exist")).await });
        tokio::time::sleep(ANSWER_WITHIN + Duration::from_millis(500)).await;
        tv.open.add_permits(1);
        let error = sending.await.unwrap().unwrap_err();
        assert!(error.message.contains("No playable source"), "{}", error.message);
        assert_eq!(phone.player.paused.load(Ordering::SeqCst), 0);
        tv.core.connect_shutdown();
    }

    #[tokio::test]
    async fn an_older_sender_is_answered_in_time_and_its_repeat_is_not_started_again() {
        let tv = device(true).await;
        let from = Uuid::new_v4();
        let send = || tv.core.handle_incoming_connect_command(from, "Old phone", ConnectCommand::Handoff { request: request("nmock:1") });
        let started = Instant::now();
        let status = send().await.unwrap();
        assert!(started.elapsed() < LAN_TIMEOUT);
        assert_eq!((status.state.as_str(), status.handoff), ("resolving", None));
        send().await.unwrap();
        assert_eq!(tv.asked.load(Ordering::SeqCst), 1);
        tv.open.add_permits(1);
        assert!(send().await.unwrap().title.is_some());
        assert_eq!(tv.player.prepared.load(Ordering::SeqCst), 1);
        // Once it is done, sending the title again is a new request.
        send().await.unwrap();
        assert_eq!(tv.player.prepared.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_newer_handoff_wins_over_one_still_looking_for_sources() {
        let tv = device(true).await;
        let send =
            |id: &str| tv.core.begin_handoff(Uuid::nil(), "Phone", &HandoffRequest { handoff_id: Some(Uuid::new_v4()), ..request(id) });
        let mut first = send("nmock:1");
        let mut second = send("nmock:2");
        tv.open.add_permits(1);
        assert!(finished(&mut first).await.is_err());
        assert!(finished(&mut second).await.is_ok());
        assert_eq!(tv.player.prepared.load(Ordering::SeqCst), 1);
    }

    /// 0.6.4 answers when it is done, without an id, and starts over if it is asked again.
    #[tokio::test]
    async fn an_older_receiver_is_waited_for_and_asked_once() {
        let phone = device(false).await;
        let old = DeviceIdentity::generate("Old TV").unwrap();
        let acceptor = TlsAcceptor::from(build_server_config(&old).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (addr, id) = (listener.local_addr().unwrap(), Uuid::new_v4());
        know(&phone.core, id, addr, &old.fingerprint).await;
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        let serving = tokio::spawn(async move {
            loop {
                let (sock, _) = listener.accept().await.unwrap();
                let mut tls = acceptor.accept(sock).await.unwrap();
                let LanEnvelope::Command { .. } = read_frame(&mut tls).await.unwrap() else { panic!("a command") };
                count.fetch_add(1, Ordering::SeqCst);
                tokio::time::sleep(LAN_TIMEOUT + Duration::from_millis(500)).await;
                let status = serde_json::json!({"deviceId": id, "deviceName": "Old TV", "state": "resolving", "title": "Movie",
                    "positionMs": 15_000, "durationMs": 0, "volume": 100.0, "muted": false});
                write_frame(&mut tls, &serde_json::json!({"type": "status", "status": status})).await.unwrap();
            }
        });
        assert_eq!(phone.core.connect_handoff(id, request("nmock:1")).await.unwrap().title.as_deref(), Some("Movie"));
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        serving.abort();
    }

    #[tokio::test]
    async fn a_refusal_is_told_apart_from_a_message_that_never_arrived() {
        let (tv, addr, fp) = showing_tv().await;
        let phone = device(false).await;
        let ask = |addr| phone.core.lan_exchange(addr, &fp, ConnectCommand::RequestStatus, LAN_TIMEOUT);
        assert!(matches!(ask(addr).await, Err(LanFailure::NotDelivered(_))), "not paired: nothing was done with it");
        let code = tv.connect_pair_start().await.unwrap().code;
        phone.core.pair_with_addr(addr, Some(fp.clone()), code).await.unwrap();
        assert!(ask(addr).await.is_ok());
        let command = ConnectCommand::Handoff { request: request("nmock:1") };
        let refused = phone.core.lan_exchange(addr, &fp, command, LAN_TIMEOUT).await;
        assert!(matches!(refused, Err(LanFailure::Refused(_))), "it has no extensions, so no sources");
        tv.connect_shutdown();
    }

    #[test]
    fn a_relayed_answer_counts_only_for_its_own_handoff() {
        let id = Uuid::new_v4();
        let status = |state: &str, title: Option<&str>, handoff: Option<HandoffState>| RemotePlaybackStatus {
            device_id: Uuid::nil(),
            device_name: "TV".into(),
            state: state.into(),
            title: title.map(str::to_owned),
            position_ms: 0,
            duration_ms: 0,
            volume: 100.0,
            muted: false,
            handoff,
        };
        let state = |id, pending, error: Option<&str>| Some(HandoffState { id, pending, error: error.map(str::to_owned) });
        assert!(outcome_of(status("playing", Some("M"), state(Uuid::new_v4(), false, None)), id).is_none());
        assert!(outcome_of(status("resolving", None, state(id, true, None)), id).is_none());
        assert!(outcome_of(status("playing", Some("M"), state(id, false, None)), id).unwrap().is_ok());
        assert_eq!(outcome_of(status("failed", None, state(id, false, Some("why"))), id).unwrap().unwrap_err().message, "why");
        // Older versions, and older sync servers that drop the new field.
        assert!(outcome_of(status("resolving", Some("M"), None), id).unwrap().is_ok());
        assert!(outcome_of(status("failed", None, None), id).unwrap().is_err());
        assert!(outcome_of(status("idle", None, None), id).is_none());
    }
}
