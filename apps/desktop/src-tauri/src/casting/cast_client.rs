use crate::casting::device_auth::AuthTrustAnchors;
use crate::casting::{CastDevice, CastError, DEFAULT_MEDIA_RECEIVER_APP_ID, PlaybackStatusEvent, YOUTUBE_RECEIVER_APP_ID};
use bytes::{BufMut, BytesMut};
use prost::Message;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, IpAddr as PkiIpAddr, ServerName, UnixTime};
use rustls::{ClientConfig, DigitallySignedStruct, SignatureScheme};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{Mutex, mpsc, oneshot, watch};
use tokio_rustls::TlsConnector;

const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";
const NS_YOUTUBE: &str = "urn:x-cast:com.google.youtube.mdx";

const SENDER_ID: &str = "sender-0";
const RECEIVER_ID: &str = "receiver-0";

/// How often the device is pinged, and how long it may say nothing before the connection counts as dead. A device
/// that was unplugged or left the network closes nothing: only its silence tells.
#[derive(Debug, Clone, Copy)]
struct Timing {
    ping: Duration,
    silence: Duration,
    /// How often the position is asked for while playing: the device only speaks up when something changes.
    poll: Duration,
}

/// How long the TLS handshake may take, and a single message or the last ones before closing may take to be written.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(8);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
const CLOSE_TIMEOUT: Duration = Duration::from_secs(2);

const TIMING: Timing = Timing { ping: Duration::from_secs(5), silence: Duration::from_secs(16), poll: Duration::from_secs(2) };

/// Why a cast ended without being asked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EndReason {
    /// The connection closed, or the device went quiet.
    Lost,
    /// The video finished, or the device gave up on it.
    Finished,
    /// Our receiver app is gone: the TV was taken over, or the app was closed on it.
    TakenOver,
}

/// What a session tells its owner.
#[derive(Debug, Clone)]
pub enum SessionEvent {
    /// What the device is doing. `playback` names the title being watched, when this report says where it is.
    Status { status: PlaybackStatusEvent, playback: Option<u64> },
    /// The session with this `serial` is over.
    Ended { serial: u64, reason: EndReason },
}

pub type EventSink = Arc<dyn Fn(SessionEvent) + Send + Sync>;

/// CASTV2 CastMessage protobuf wire definition (cast_channel.proto)
#[derive(Clone, PartialEq, Message)]
pub struct CastMessage {
    #[prost(int32, required, tag = "1")]
    pub protocol_version: i32, // 0 = CASTV2_1_0
    #[prost(string, required, tag = "2")]
    pub source_id: String,
    #[prost(string, required, tag = "3")]
    pub destination_id: String,
    #[prost(string, required, tag = "4")]
    pub namespace: String,
    #[prost(int32, required, tag = "5")]
    pub payload_type: i32, // 0 = STRING, 1 = BINARY
    #[prost(string, optional, tag = "6")]
    pub payload_utf8: Option<String>,
    #[prost(bytes = "vec", optional, tag = "7")]
    pub payload_binary: Option<Vec<u8>>,
}

#[derive(Debug)]
struct ChromecastCertVerifier {
    /// The device's certificate (DER) as presented in the handshake, kept for the device-auth challenge.
    captured_peer_cert: Arc<std::sync::Mutex<Option<Vec<u8>>>>,
}

impl ChromecastCertVerifier {
    fn new(captured_peer_cert: Arc<std::sync::Mutex<Option<Vec<u8>>>>) -> Self {
        Self { captured_peer_cert }
    }
}

impl ServerCertVerifier for ChromecastCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Ok(mut guard) = self.captured_peer_cert.lock() {
            *guard = Some(end_entity.as_ref().to_vec());
        }
        // Chromecast uses self-signed device certificates on LAN IPv4 addresses
        Ok(ServerCertVerified::assertion())
    }

    // rustls's own signature checks parse the device's certificate with webpki, which refuses the old X.509 v1
    // certificates many Chromecasts and Google Home speakers carry ("UnsupportedCertVersion"). So the handshake
    // signature is checked here instead, against the key in the certificate the device presented. This is what proves
    // the device holds that certificate's private key: without it anyone could replay a real device's (public)
    // certificate and relay the device-auth challenge to the real device. The certificate itself is still not
    // trusted by name or date; device-auth ties it to a Google-issued identity afterwards.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_handshake_signature(message, cert, dss.scheme, dss.signature())
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_handshake_signature(message, cert, dss.scheme, dss.signature())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        HANDSHAKE_SCHEMES.to_vec()
    }
}

/// The signature schemes [`verify_handshake_signature`] can check.
const HANDSHAKE_SCHEMES: [SignatureScheme; 9] = [
    SignatureScheme::ECDSA_NISTP256_SHA256,
    SignatureScheme::ECDSA_NISTP384_SHA384,
    SignatureScheme::ED25519,
    SignatureScheme::RSA_PSS_SHA256,
    SignatureScheme::RSA_PSS_SHA384,
    SignatureScheme::RSA_PSS_SHA512,
    SignatureScheme::RSA_PKCS1_SHA256,
    SignatureScheme::RSA_PKCS1_SHA384,
    SignatureScheme::RSA_PKCS1_SHA512,
];

/// Check the server's handshake signature against the public key inside the certificate it sent, reading the
/// certificate with x509-parser (which accepts the X.509 v1 certificates webpki refuses).
fn verify_handshake_signature(
    message: &[u8],
    cert: &CertificateDer<'_>,
    scheme: SignatureScheme,
    signature: &[u8],
) -> Result<HandshakeSignatureValid, rustls::Error> {
    use ring::signature as sig;
    use x509_parser::prelude::FromDer;

    let (_, parsed) = x509_parser::certificate::X509Certificate::from_der(cert.as_ref())
        .map_err(|_| rustls::Error::InvalidCertificate(rustls::CertificateError::BadEncoding))?;
    // The key's own bytes (an RSA public key, an EC point or a raw Ed25519 key), not the SPKI wrapper.
    let key: &[u8] = &parsed.public_key().subject_public_key.data;
    let alg: &'static dyn sig::VerificationAlgorithm = match scheme {
        SignatureScheme::RSA_PKCS1_SHA256 => &sig::RSA_PKCS1_1024_8192_SHA256_FOR_LEGACY_USE_ONLY,
        SignatureScheme::RSA_PKCS1_SHA384 => &sig::RSA_PKCS1_2048_8192_SHA384,
        SignatureScheme::RSA_PKCS1_SHA512 => &sig::RSA_PKCS1_2048_8192_SHA512,
        SignatureScheme::RSA_PSS_SHA256 => &sig::RSA_PSS_2048_8192_SHA256,
        SignatureScheme::RSA_PSS_SHA384 => &sig::RSA_PSS_2048_8192_SHA384,
        SignatureScheme::RSA_PSS_SHA512 => &sig::RSA_PSS_2048_8192_SHA512,
        SignatureScheme::ECDSA_NISTP256_SHA256 => &sig::ECDSA_P256_SHA256_ASN1,
        SignatureScheme::ECDSA_NISTP384_SHA384 => &sig::ECDSA_P384_SHA384_ASN1,
        SignatureScheme::ED25519 => &sig::ED25519,
        _ => return Err(rustls::Error::PeerMisbehaved(rustls::PeerMisbehaved::SignedHandshakeWithUnadvertisedSigScheme)),
    };
    sig::UnparsedPublicKey::new(alg, key)
        .verify(message, signature)
        .map(|_| HandshakeSignatureValid::assertion())
        .map_err(|_| rustls::Error::InvalidCertificate(rustls::CertificateError::BadSignature))
}

#[derive(Debug, Clone, Default)]
struct ActiveAppInfo {
    app_id: String,
    transport_id: String,
}

#[derive(Debug, Default)]
struct SessionRuntime {
    active_app: Option<ActiveAppInfo>,
    media_session_id: Option<i64>,
    volume_level: f32,
    is_muted: bool,
    /// Added to the receiver's clock. A remuxed stream starts FFmpeg at the position the cast began (or was last
    /// seeked to), so the TV counts from 0 from there.
    time_offset_secs: f64,
    /// The receiver app this session launched, and whether it has been seen running since.
    launched_app: Option<String>,
    launched_app_seen: bool,
    /// The media session a newer load replaces: its ending isn't the cast's.
    replaced_media: Option<i64>,
    /// The player session of the title on the TV (see `AppCore::cast_progress`).
    playback: Option<u64>,
    /// The last report passed on, and when: updates leave out what hasn't changed.
    last_status: Option<(PlaybackStatusEvent, tokio::time::Instant)>,
}

impl SessionRuntime {
    /// Whether the position is moving, so worth asking for.
    fn is_playing(&self) -> bool {
        self.last_status.as_ref().is_some_and(|(s, _)| matches!(s.player_state.as_str(), "PLAYING" | "BUFFERING"))
    }

    /// The last report again, with the volume as it is now and the position moved on by the time since.
    fn status_with_new_volume(&mut self) -> Option<PlaybackStatusEvent> {
        let (status, at) = self.last_status.as_mut()?;
        if status.player_state == "PLAYING" {
            status.current_time += at.elapsed().as_secs_f64();
        }
        *at = tokio::time::Instant::now();
        status.volume_level = self.volume_level;
        status.is_muted = self.is_muted;
        Some(status.clone())
    }

    /// A `MEDIA_STATUS` entry that says the video is over. (`INTERRUPTED` is a newer load taking its place.)
    fn ends_the_cast(&self, status: &Value) -> bool {
        status["playerState"].as_str() == Some("IDLE")
            && matches!(status["idleReason"].as_str(), Some("FINISHED" | "ERROR" | "CANCELLED"))
            && status["mediaSessionId"].as_i64().is_none_or(|id| Some(id) != self.replaced_media)
    }

    /// Given the apps a `RECEIVER_STATUS` lists, whether the one this session launched has gone. Before it has been
    /// seen, the list may still show what was running earlier.
    fn lost_the_receiver(&mut self, apps: &[&str]) -> bool {
        let Some(ours) = &self.launched_app else { return false };
        if apps.contains(&ours.as_str()) {
            self.launched_app_seen = true;
            false
        } else {
            std::mem::take(&mut self.launched_app_seen)
        }
    }
}

pub struct CastSessionHandle {
    pub device: CastDevice,
    /// Tells this connection from any other, so a late event can't end a newer cast.
    pub serial: u64,
    alive: Arc<AtomicBool>,
    /// `None` tells the writer to close the connection, after what is queued ahead of it.
    outbound_tx: mpsc::UnboundedSender<Option<CastMessage>>,
    writer: std::sync::Mutex<Option<tokio::task::JoinHandle<()>>>,
    runtime: Arc<Mutex<SessionRuntime>>,
    app_watch_rx: watch::Receiver<Option<ActiveAppInfo>>,
    next_req_id: Arc<AtomicI64>,
    shutdown_tx: Option<oneshot::Sender<()>>,
}

pub struct StandardLoadParams {
    pub content_url: String,
    pub content_type: String,
    pub title: Option<String>,
    pub poster_url: Option<String>,
    pub subtitle_url: Option<String>,
    pub subtitle_lang: String,
    pub subtitle_label: String,
    pub start_time: Option<f64>,
}

impl CastSessionHandle {
    pub async fn connect(device: CastDevice, trust_anchors: Arc<AuthTrustAnchors>, events: EventSink) -> Result<Self, CastError> {
        tracing::info!(device = %device.friendly_name, ip = %device.ip, port = device.port, model = %device.model_name, "cast: connecting");
        let captured_peer_cert = Arc::new(std::sync::Mutex::new(None));
        let tls_config = ClientConfig::builder()
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(ChromecastCertVerifier::new(captured_peer_cert.clone())))
            .with_no_client_auth();

        let connector = TlsConnector::from(Arc::new(tls_config));
        let tcp = tokio::time::timeout(Duration::from_secs(8), TcpStream::connect((device.ip, device.port)))
            .await
            .map_err(|_| CastError::Connection("Timed out connecting to Chromecast".into()))?
            .map_err(|e| CastError::Connection(format!("TCP connect failed: {e}")))?;

        let server_name = ServerName::IpAddress(PkiIpAddr::V4(device.ip.octets().into()));
        let mut tls_stream = tokio::time::timeout(HANDSHAKE_TIMEOUT, connector.connect(server_name, tcp))
            .await
            .map_err(|_| CastError::Connection("Timed out securing the connection to the Chromecast".into()))?
            .map_err(|e| CastError::Connection(format!("TLS handshake failed: {e}")))?;
        tracing::info!(device = %device.friendly_name, "cast: TLS handshake ok");
        let peer_cert_der = captured_peer_cert
            .lock()
            .ok()
            .and_then(|mut g| g.take())
            .ok_or_else(|| CastError::Auth("Chromecast did not present a TLS peer certificate".into()))?;

        // Validate device-auth challenge before splitting stream or sending CONNECT
        perform_device_auth(&mut tls_stream, &peer_cert_der, &trust_anchors).await.inspect_err(|e| {
            tracing::warn!(device = %device.friendly_name, error = %e, "cast: device authentication failed");
        })?;
        tracing::info!(device = %device.friendly_name, "cast: device authenticated (Google-issued certificate)");

        Self::start(tls_stream, device, events, TIMING)
    }

    /// Whether the connection is still up, as far as the device's replies tell.
    pub fn is_alive(&self) -> bool {
        self.alive.load(Ordering::SeqCst)
    }

    /// Talk CASTV2 over an established, authenticated stream.
    fn start(
        stream: impl AsyncRead + AsyncWrite + Send + 'static,
        device: CastDevice,
        events: EventSink,
        timing: Timing,
    ) -> Result<Self, CastError> {
        static SERIAL: AtomicU64 = AtomicU64::new(1);
        let serial = SERIAL.fetch_add(1, Ordering::Relaxed);
        let (mut reader, mut writer) = tokio::io::split(stream);
        let (outbound_tx, mut outbound_rx) = mpsc::unbounded_channel::<Option<CastMessage>>();
        let (shutdown_tx, mut shutdown_rx) = oneshot::channel::<()>();
        let (app_watch_tx, app_watch_rx) = watch::channel::<Option<ActiveAppInfo>>(None);

        let runtime = Arc::new(Mutex::new(SessionRuntime { volume_level: 1.0, ..Default::default() }));
        let alive = Arc::new(AtomicBool::new(true));

        // Writer task
        let writer_handle = tokio::spawn(async move {
            while let Some(Some(msg)) = outbound_rx.recv().await {
                let encoded = msg.encode_to_vec();
                let mut frame = BytesMut::with_capacity(4 + encoded.len());
                frame.put_u32(encoded.len() as u32);
                frame.extend_from_slice(&encoded);

                let written = async {
                    writer.write_all(&frame).await?;
                    writer.flush().await
                };
                if !matches!(tokio::time::timeout(WRITE_TIMEOUT, written).await, Ok(Ok(()))) {
                    break;
                }
            }
            let _ = tokio::time::timeout(WRITE_TIMEOUT, writer.shutdown()).await;
        });

        // Reading has a task of its own: a read abandoned halfway, for a ping, would lose its place in the stream.
        let (frame_tx, mut frame_rx) = mpsc::channel(16);
        let read_handle = tokio::spawn(async move {
            loop {
                let frame = read_cast_frame(&mut reader).await;
                let failed = frame.is_err();
                if frame_tx.send(frame).await.is_err() || failed {
                    break;
                }
            }
        });

        // Reader + Heartbeat task
        let reader_tx = outbound_tx.clone();
        let reader_runtime = runtime.clone();
        let device_id = device.id.clone();
        let device_name = device.friendly_name.clone();
        let mut last_player_state = String::new();

        let reader_alive = alive.clone();
        let next_req_id = Arc::new(AtomicI64::new(1));
        let reader_req_id = next_req_id.clone();
        tokio::spawn(async move {
            let mut last_heard = tokio::time::Instant::now();
            let mut ping_interval = tokio::time::interval(timing.ping);
            let mut poll_interval = tokio::time::interval(timing.poll);
            let mut connected_transports: Vec<String> = Vec::new();

            loop {
                tokio::select! {
                    _ = &mut shutdown_rx => break,
                    _ = ping_interval.tick() => {
                        if last_heard.elapsed() >= timing.silence {
                            tracing::warn!(device = %device_name, "cast: the device stopped answering");
                            reader_alive.store(false, Ordering::SeqCst);
                            events(SessionEvent::Ended { serial, reason: EndReason::Lost });
                            break;
                        }
                        let _ = reader_tx.send(Some(build_json_msg(
                            SENDER_ID,
                            RECEIVER_ID,
                            NS_HEARTBEAT,
                            json!({ "type": "PING" }),
                        )));
                    }
                    _ = poll_interval.tick() => {
                        let rt = reader_runtime.lock().await;
                        if rt.is_playing()
                            && let (Some(app), Some(msid)) = (&rt.active_app, rt.media_session_id)
                        {
                            let _ = reader_tx.send(Some(build_json_msg(
                                SENDER_ID,
                                &app.transport_id,
                                NS_MEDIA,
                                json!({
                                    "type": "GET_STATUS",
                                    "requestId": reader_req_id.fetch_add(1, Ordering::Relaxed),
                                    "mediaSessionId": msid
                                }),
                            )));
                        }
                    }
                    Some(frame_res) = frame_rx.recv() => {
                        let msg = match frame_res {
                            Ok(m) => m,
                            Err(e) => {
                                tracing::warn!(device = %device_name, error = %e, "cast: connection to the device closed");
                                reader_alive.store(false, Ordering::SeqCst);
                                events(SessionEvent::Ended { serial, reason: EndReason::Lost });
                                break;
                            }
                        };
                        last_heard = tokio::time::Instant::now();
                        let Some(raw_json) = msg.payload_utf8 else { continue; };
                        let Ok(payload) = serde_json::from_str::<Value>(&raw_json) else { continue; };

                        match msg.namespace.as_str() {
                            NS_HEARTBEAT => {
                                if payload.get("type").and_then(Value::as_str) == Some("PING") {
                                    let _ = reader_tx.send(Some(build_json_msg(
                                        SENDER_ID,
                                        RECEIVER_ID,
                                        NS_HEARTBEAT,
                                        json!({ "type": "PONG" }),
                                    )));
                                }
                            }
                            NS_RECEIVER => {
                                let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
                                if kind == "LAUNCH_ERROR" || kind == "INVALID_REQUEST" {
                                    tracing::warn!(device = %device_name, %payload, "cast: the device refused a receiver request");
                                }
                                if kind == "RECEIVER_STATUS" {
                                    let status = &payload["status"];
                                    if let (Some(level), Some(muted)) = (
                                        status["volume"]["level"].as_f64(),
                                        status["volume"]["muted"].as_bool(),
                                    ) {
                                        let mut rt = reader_runtime.lock().await;
                                        let changed = rt.volume_level != level as f32 || rt.is_muted != muted;
                                        rt.volume_level = level as f32;
                                        rt.is_muted = muted;
                                        let status = changed.then(|| rt.status_with_new_volume()).flatten();
                                        drop(rt);
                                        if let Some(status) = status {
                                            events(SessionEvent::Status { status, playback: None });
                                        }
                                    }

                                    let apps: Vec<&str> = status["applications"]
                                        .as_array()
                                        .map(|a| a.iter().filter_map(|app| app["appId"].as_str()).collect())
                                        .unwrap_or_default();
                                    if reader_runtime.lock().await.lost_the_receiver(&apps) {
                                        tracing::info!(device = %device_name, "cast: the receiver app is no longer running");
                                        events(SessionEvent::Ended { serial, reason: EndReason::TakenOver });
                                    }

                                    if let Some(app_obj) = status["applications"].as_array().and_then(|a| a.first())
                                        && let (Some(app_id), Some(transport_id)) = (app_obj["appId"].as_str(), app_obj["transportId"].as_str())
                                    {
                                            if !connected_transports.iter().any(|t| t == transport_id) {
                                                connected_transports.push(transport_id.to_string());
                                                let _ = reader_tx.send(Some(build_json_msg(
                                                    SENDER_ID,
                                                    transport_id,
                                                    NS_CONNECTION,
                                                    json!({ "type": "CONNECT" }),
                                                )));
                                            }

                                            if reader_runtime.lock().await.active_app.as_ref().map(|a| a.app_id.as_str()) != Some(app_id) {
                                                tracing::info!(device = %device_name, app_id, display_name = app_obj["displayName"].as_str().unwrap_or(""), "cast: receiver app running");
                                            }
                                            let info = ActiveAppInfo {
                                                app_id: app_id.to_string(),
                                                transport_id: transport_id.to_string(),
                                            };
                                            reader_runtime.lock().await.active_app = Some(info.clone());
                                            let _ = app_watch_tx.send(Some(info));
                                    }
                                }
                            }
                            NS_MEDIA => {
                                let kind = payload.get("type").and_then(Value::as_str).unwrap_or("");
                                if matches!(kind, "LOAD_FAILED" | "LOAD_CANCELLED" | "INVALID_REQUEST" | "INVALID_PLAYER_STATE") {
                                    tracing::warn!(device = %device_name, %payload, "cast: the device could not play the media");
                                }
                                if kind == "MEDIA_STATUS" && let Some(status_obj) = payload["status"].as_array().and_then(|s| s.first()) {
                                        let mut rt = reader_runtime.lock().await;
                                        if let Some(msid) = status_obj["mediaSessionId"].as_i64()
                                            && Some(msid) != rt.replaced_media
                                        {
                                            rt.media_session_id = Some(msid);
                                        }
                                        let ended = rt.ends_the_cast(status_obj);

                                        let player_state = status_obj["playerState"]
                                            .as_str()
                                            .unwrap_or("IDLE")
                                            .to_string();
                                        let current_time = status_obj["currentTime"].as_f64().unwrap_or(0.0) + rt.time_offset_secs;
                                        let replaced = status_obj["mediaSessionId"].as_i64().is_some_and(|id| Some(id) == rt.replaced_media);
                                        let duration = status_obj["media"]["duration"]
                                            .as_f64()
                                            .or_else(|| rt.last_status.as_ref().filter(|_| !replaced).and_then(|(s, _)| s.duration));
                                        let idle_reason = status_obj["idleReason"].as_str().map(ToOwned::to_owned);
                                        let app_id = rt
                                            .active_app
                                            .as_ref()
                                            .map(|a| a.app_id.clone())
                                            .unwrap_or_default();

                                        if player_state != last_player_state {
                                            tracing::info!(device = %device_name, state = %player_state, position = current_time, duration = ?duration, idle_reason = ?idle_reason, "cast: playback state");
                                            last_player_state = player_state.clone();
                                        }
                                        let event = PlaybackStatusEvent {
                                            device_id: device_id.clone(),
                                            app_id,
                                            player_state,
                                            current_time,
                                            duration,
                                            volume_level: rt.volume_level,
                                            is_muted: rt.is_muted,
                                            idle_reason,
                                        };
                                        let playback = rt.playback.filter(|_| !replaced);
                                        if !replaced {
                                            rt.last_status = Some((event.clone(), tokio::time::Instant::now()));
                                        }
                                        drop(rt);

                                        events(SessionEvent::Status { status: event, playback });
                                        if ended {
                                            events(SessionEvent::Ended { serial, reason: EndReason::Finished });
                                        }
                                }
                            }
                            NS_CONNECTION if payload.get("type").and_then(Value::as_str) == Some("CLOSE") => {
                                tracing::warn!(device = %device_name, source = %msg.source_id, "cast: the device closed a virtual connection");
                            }
                            _ => {}
                        }
                    }
                }
            }
            read_handle.abort();
        });

        let handle = Self {
            device,
            serial,
            alive,
            outbound_tx,
            writer: std::sync::Mutex::new(Some(writer_handle)),
            runtime,
            app_watch_rx,
            next_req_id,
            shutdown_tx: Some(shutdown_tx),
        };

        // Establish initial virtual connection to receiver-0
        handle.send_json(RECEIVER_ID, NS_CONNECTION, json!({ "type": "CONNECT" }))?;

        Ok(handle)
    }

    fn req_id(&self) -> i64 {
        self.next_req_id.fetch_add(1, Ordering::Relaxed)
    }

    fn send_json(&self, destination_id: &str, namespace: &str, payload: Value) -> Result<(), CastError> {
        self.outbound_tx
            .send(Some(build_json_msg(SENDER_ID, destination_id, namespace, payload)))
            .map_err(|_| CastError::Connection("CASTV2 outbound channel closed".into()))
    }

    /// A new video is about to replace what is playing: the old one ending from now on is expected.
    pub async fn begin_load(&self) {
        let mut rt = self.runtime.lock().await;
        if rt.media_session_id.is_some() {
            rt.replaced_media = rt.media_session_id.take();
        }
        rt.playback = None;
        rt.last_status = None;
    }

    /// Whether the TV last said it was playing.
    pub async fn is_playing(&self) -> bool {
        self.runtime.lock().await.is_playing()
    }

    /// Report where the TV gets to as this player session's progress.
    pub async fn set_playback(&self, playback: u64) {
        self.runtime.lock().await.playback = Some(playback);
    }

    async fn launch_app(&self, target_app_id: &str) -> Result<String, CastError> {
        {
            let mut rt = self.runtime.lock().await;
            rt.launched_app = Some(target_app_id.to_owned());
            rt.launched_app_seen = rt.active_app.as_ref().is_some_and(|a| a.app_id == target_app_id);
        }
        let req_id = self.req_id();
        self.send_json(
            RECEIVER_ID,
            NS_RECEIVER,
            json!({
                "type": "LAUNCH",
                "appId": target_app_id,
                "requestId": req_id
            }),
        )?;

        let mut watcher = self.app_watch_rx.clone();
        let result = tokio::time::timeout(Duration::from_secs(12), async move {
            loop {
                if let Some(info) = watcher.borrow().clone()
                    && info.app_id == target_app_id
                {
                    return info.transport_id;
                }
                if watcher.changed().await.is_err() {
                    return String::new();
                }
            }
        })
        .await
        .map_err(|_| CastError::Protocol(format!("Timed out launching receiver app {target_app_id}")))?;

        if result.is_empty() {
            return Err(CastError::Protocol("Connection closed while waiting for receiver launch".into()));
        }

        Ok(result)
    }

    pub async fn load_standard_media(&self, params: StandardLoadParams) -> Result<(), CastError> {
        let start_pos = params.start_position_secs();
        tracing::info!(device = %self.device.friendly_name, url = %params.content_url, content_type = %params.content_type, start = ?start_pos, subtitles = params.subtitle_url.is_some(), "cast: loading media");
        let transport_id = self.launch_app(DEFAULT_MEDIA_RECEIVER_APP_ID).await?;
        tracing::info!(transport_id = %transport_id, "cast: media receiver ready, sending LOAD");

        let mut media_obj = json!({
            "contentId": params.content_url,
            "contentType": params.content_type,
            "streamType": "BUFFERED",
            "metadata": {
                "metadataType": 0,
                "title": params.title.unwrap_or_else(|| "Media Stream".to_string()),
                "images": params.poster_url.map(|u| vec![json!({ "url": u })]).unwrap_or_default()
            }
        });

        let mut active_track_ids: Vec<i64> = Vec::new();
        if let Some(sub_url) = params.subtitle_url {
            media_obj["tracks"] = json!([
                {
                    "trackId": 1,
                    "type": "TEXT",
                    "trackContentId": sub_url,
                    "trackContentType": "text/vtt",
                    "name": params.subtitle_label,
                    "language": params.subtitle_lang,
                    "subtype": "SUBTITLES"
                }
            ]);
            active_track_ids.push(1);
        }

        let mut load_payload = json!({
            "type": "LOAD",
            "requestId": self.req_id(),
            "autoplay": true,
            "media": media_obj,
        });

        if let Some(pos) = start_pos {
            load_payload["currentTime"] = json!(pos);
        }
        if !active_track_ids.is_empty() {
            load_payload["activeTrackIds"] = json!(active_track_ids);
        }

        self.send_json(&transport_id, NS_MEDIA, load_payload)
    }

    pub async fn load_youtube(&self, events: &EventSink, video_id: &str) -> Result<(), CastError> {
        let transport_id = self.launch_app(YOUTUBE_RECEIVER_APP_ID).await?;

        self.send_json(
            &transport_id,
            NS_YOUTUBE,
            json!({
                "type": "flingVideo",
                "data": {
                    "currentTime": 0,
                    "videoId": video_id
                }
            }),
        )?;

        let rt = self.runtime.lock().await;
        let status = PlaybackStatusEvent {
            device_id: self.device.id.clone(),
            app_id: YOUTUBE_RECEIVER_APP_ID.to_string(),
            player_state: "BUFFERING".to_string(),
            current_time: 0.0,
            duration: None,
            volume_level: rt.volume_level,
            is_muted: rt.is_muted,
            idle_reason: None,
        };
        events(SessionEvent::Status { status, playback: None });

        Ok(())
    }

    pub async fn play(&self) -> Result<(), CastError> {
        let (transport_id, media_session_id) = self.require_media_session().await?;
        self.send_json(
            &transport_id,
            NS_MEDIA,
            json!({
                "type": "PLAY",
                "requestId": self.req_id(),
                "mediaSessionId": media_session_id
            }),
        )
    }

    pub async fn pause(&self) -> Result<(), CastError> {
        let (transport_id, media_session_id) = self.require_media_session().await?;
        self.send_json(
            &transport_id,
            NS_MEDIA,
            json!({
                "type": "PAUSE",
                "requestId": self.req_id(),
                "mediaSessionId": media_session_id
            }),
        )
    }

    /// Where the receiver's clock starts in the video, for a remuxed stream (0 otherwise).
    pub async fn set_time_offset(&self, secs: f64) {
        self.runtime.lock().await.time_offset_secs = secs.max(0.0);
    }

    pub async fn seek(&self, position_secs: f64) -> Result<(), CastError> {
        let (transport_id, media_session_id) = self.require_media_session().await?;
        self.send_json(
            &transport_id,
            NS_MEDIA,
            json!({
                "type": "SEEK",
                "requestId": self.req_id(),
                "mediaSessionId": media_session_id,
                "currentTime": position_secs
            }),
        )
    }

    pub async fn set_volume(&self, level: f32, muted: bool) -> Result<(), CastError> {
        let clamped = level.clamp(0.0, 1.0);
        self.send_json(
            RECEIVER_ID,
            NS_RECEIVER,
            json!({
                "type": "SET_VOLUME",
                "requestId": self.req_id(),
                "volume": {
                    "level": clamped,
                    "muted": muted
                }
            }),
        )
    }

    /// Stop the receiver app and close the connection, once the TV has been sent that.
    pub async fn close(&self) {
        if let Err(e) = self.stop().await {
            tracing::debug!(error = %e, "cast: the device couldn't be told to stop");
        }
        let _ = self.outbound_tx.send(None);
        let writer = self.writer.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(writer) = writer {
            let _ = tokio::time::timeout(CLOSE_TIMEOUT, writer).await;
        }
    }

    async fn stop(&self) -> Result<(), CastError> {
        let rt = self.runtime.lock().await;
        if let (Some(app), Some(msid)) = (&rt.active_app, rt.media_session_id) {
            let _ = self.send_json(
                &app.transport_id,
                NS_MEDIA,
                json!({
                    "type": "STOP",
                    "requestId": self.req_id(),
                    "mediaSessionId": msid
                }),
            );
        }
        self.send_json(
            RECEIVER_ID,
            NS_RECEIVER,
            json!({
                "type": "STOP",
                "requestId": self.req_id()
            }),
        )
    }

    async fn require_media_session(&self) -> Result<(String, i64), CastError> {
        let rt = self.runtime.lock().await;
        let app = rt.active_app.as_ref().ok_or_else(|| CastError::Protocol("No active receiver application".into()))?;
        let msid = rt.media_session_id.ok_or_else(|| CastError::Protocol("No active media session ID yet".into()))?;
        Ok((app.transport_id.clone(), msid))
    }
}

impl StandardLoadParams {
    fn start_position_secs(&self) -> Option<f64> {
        self.start_time.filter(|&t| t > 0.0)
    }
}

impl Drop for CastSessionHandle {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown_tx.take() {
            let _ = tx.send(());
        }
        let _ = self.outbound_tx.send(None);
    }
}

fn build_json_msg(source_id: &str, destination_id: &str, namespace: &str, payload: Value) -> CastMessage {
    CastMessage {
        protocol_version: 0,
        source_id: source_id.to_string(),
        destination_id: destination_id.to_string(),
        namespace: namespace.to_string(),
        payload_type: 0,
        payload_utf8: Some(payload.to_string()),
        payload_binary: None,
    }
}

async fn read_cast_frame<R: AsyncReadExt + Unpin>(reader: &mut R) -> Result<CastMessage, CastError> {
    let mut len_buf = [0u8; 4];
    reader.read_exact(&mut len_buf).await?;
    let frame_len = u32::from_be_bytes(len_buf) as usize;

    if frame_len > 1024 * 1024 {
        return Err(CastError::Protocol(format!("Oversized CASTV2 frame: {frame_len} bytes")));
    }

    let mut payload_buf = vec![0u8; frame_len];
    reader.read_exact(&mut payload_buf).await?;

    CastMessage::decode(&payload_buf[..]).map_err(|e| CastError::Protocol(format!("Failed to decode CastMessage protobuf: {e}")))
}

async fn perform_device_auth<S>(
    stream: &mut S,
    peer_cert_der: &[u8],
    anchors: &crate::casting::device_auth::AuthTrustAnchors,
) -> Result<(), CastError>
where
    S: AsyncReadExt + AsyncWriteExt + Unpin,
{
    use crate::casting::device_auth::{NS_DEVICE_AUTH, build_challenge, verify_auth_message};

    let (nonce, challenge_bytes) = build_challenge()?;

    let challenge_msg = CastMessage {
        protocol_version: 0,
        source_id: SENDER_ID.to_string(),
        destination_id: RECEIVER_ID.to_string(),
        namespace: NS_DEVICE_AUTH.to_string(),
        payload_type: 1, // BINARY
        payload_utf8: None,
        payload_binary: Some(challenge_bytes),
    };

    let encoded = challenge_msg.encode_to_vec();
    let mut frame = BytesMut::with_capacity(4 + encoded.len());
    frame.put_u32(encoded.len() as u32);
    frame.extend_from_slice(&encoded);
    stream.write_all(&frame).await?;
    stream.flush().await?;

    let auth_resp_bytes = tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let msg = read_cast_frame(stream).await?;
            if msg.namespace == NS_DEVICE_AUTH {
                return msg.payload_binary.ok_or_else(|| CastError::Auth("Received non-binary payload on deviceauth namespace".into()));
            }
        }
    })
    .await
    .map_err(|_| CastError::Auth("Timed out waiting for Chromecast device-auth response".into()))??;

    verify_auth_message(&auth_resp_bytes, &nonce, peer_cert_der, anchors)
}

#[cfg(test)]
mod session_tests {
    use super::*;
    use tokio::io::DuplexStream;

    /// The far end of a session: what a TV would be.
    struct FakeTv {
        stream: DuplexStream,
    }

    impl FakeTv {
        async fn say(&mut self, namespace: &str, payload: Value) {
            let encoded = build_json_msg(RECEIVER_ID, SENDER_ID, namespace, payload).encode_to_vec();
            self.stream.write_u32(encoded.len() as u32).await.unwrap();
            self.stream.write_all(&encoded).await.unwrap();
        }

        async fn running(&mut self, app_id: &str) {
            let apps = json!([{ "appId": app_id, "transportId": "t-1" }]);
            self.say(NS_RECEIVER, json!({ "type": "RECEIVER_STATUS", "status": { "applications": apps } })).await;
        }

        async fn media(&mut self, session: i64, state: &str, idle_reason: Option<&str>) {
            let status = json!([{ "mediaSessionId": session, "playerState": state, "idleReason": idle_reason, "currentTime": 1.0 }]);
            self.say(NS_MEDIA, json!({ "type": "MEDIA_STATUS", "status": status })).await;
        }
    }

    fn session(timing: Timing) -> (CastSessionHandle, FakeTv, mpsc::UnboundedReceiver<SessionEvent>) {
        let (near, far) = tokio::io::duplex(1 << 16);
        let (tx, rx) = mpsc::unbounded_channel();
        let device = CastDevice {
            id: "tv".into(),
            friendly_name: "TV".into(),
            model_name: "Chromecast".into(),
            ip: std::net::Ipv4Addr::LOCALHOST,
            port: 8009,
        };
        let events: EventSink = Arc::new(move |e| {
            let _ = tx.send(e);
        });
        let handle = CastSessionHandle::start(near, device, events, timing).unwrap();
        (handle, FakeTv { stream: far }, rx)
    }

    /// The next reason the session ended for, skipping status reports.
    async fn ended(rx: &mut mpsc::UnboundedReceiver<SessionEvent>) -> EndReason {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                if let SessionEvent::Ended { reason, .. } = rx.recv().await.expect("session gone") {
                    return reason;
                }
            }
        })
        .await
        .expect("never ended")
    }

    async fn next_status(rx: &mut mpsc::UnboundedReceiver<SessionEvent>) -> PlaybackStatusEvent {
        match tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("no event").expect("session gone") {
            SessionEvent::Status { status, .. } => status,
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn a_device_that_goes_quiet_or_hangs_up_is_noticed() {
        let quick = Timing { ping: Duration::from_millis(20), silence: Duration::from_millis(100), ..TIMING };
        let (handle, _tv, mut rx) = session(quick);
        assert!(handle.is_alive());
        assert_eq!(ended(&mut rx).await, EndReason::Lost);
        assert!(!handle.is_alive());

        let (handle, tv, mut rx) = session(TIMING);
        drop(tv);
        assert_eq!(ended(&mut rx).await, EndReason::Lost);
        assert!(!handle.is_alive());
    }

    #[tokio::test]
    async fn the_end_of_a_video_ends_the_cast_but_being_replaced_does_not() {
        let (handle, mut tv, mut rx) = session(TIMING);
        tv.media(1, "PLAYING", None).await;
        next_status(&mut rx).await;
        handle.begin_load().await;
        tv.media(1, "IDLE", Some("CANCELLED")).await;
        tv.media(2, "IDLE", Some("INTERRUPTED")).await;
        tv.media(2, "PLAYING", None).await;
        for _ in 0..3 {
            next_status(&mut rx).await;
        }
        tv.media(2, "IDLE", Some("FINISHED")).await;
        assert_eq!(ended(&mut rx).await, EndReason::Finished);
    }

    impl FakeTv {
        async fn hears(&mut self, kind: &str) {
            tokio::time::timeout(Duration::from_secs(5), async {
                while !read_cast_frame(&mut self.stream).await.unwrap().payload_utf8.is_some_and(|p| p.contains(kind)) {}
            })
            .await
            .expect(kind);
        }
    }

    #[tokio::test]
    async fn the_position_is_asked_for_and_a_volume_change_shows() {
        let quick = Timing { poll: Duration::from_millis(20), ..TIMING };
        let (handle, mut tv, mut rx) = session(quick);
        handle.set_playback(7).await;
        tv.running(DEFAULT_MEDIA_RECEIVER_APP_ID).await;
        tv.media(1, "PLAYING", None).await;
        match rx.recv().await.unwrap() {
            SessionEvent::Status { playback, .. } => assert_eq!(playback, Some(7)),
            other => panic!("{other:?}"),
        }
        tv.hears("GET_STATUS").await;
        let volume = json!({ "level": 0.25, "muted": false });
        tv.say(NS_RECEIVER, json!({ "type": "RECEIVER_STATUS", "status": { "volume": volume } })).await;
        let status = next_status(&mut rx).await;
        assert_eq!((status.volume_level, status.player_state.as_str()), (0.25, "PLAYING"));

        // The video that was there before says nothing about the one now being loaded.
        handle.begin_load().await;
        handle.set_playback(8).await;
        tv.media(1, "PAUSED", None).await;
        match rx.recv().await.unwrap() {
            SessionEvent::Status { playback, .. } => assert_eq!(playback, None),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn another_app_taking_the_tv_ends_the_cast() {
        let (handle, mut tv, mut rx) = session(TIMING);
        // As `launch_app` leaves it.
        handle.runtime.lock().await.launched_app = Some(DEFAULT_MEDIA_RECEIVER_APP_ID.into());
        tv.running("backdrop").await; // still the idle screen
        tv.running(DEFAULT_MEDIA_RECEIVER_APP_ID).await;
        tv.running("some-other-app").await;
        assert_eq!(ended(&mut rx).await, EndReason::TakenOver);
        assert!(handle.is_alive());
    }
}

#[cfg(test)]
mod close_tests {
    use super::*;

    #[tokio::test]
    async fn closing_delivers_the_stop_before_hanging_up() {
        let (near, mut far) = tokio::io::duplex(1 << 16);
        let device = CastDevice {
            id: "tv".into(),
            friendly_name: "TV".into(),
            model_name: "Chromecast".into(),
            ip: std::net::Ipv4Addr::LOCALHOST,
            port: 8009,
        };
        let handle = CastSessionHandle::start(near, device, Arc::new(|_| {}), TIMING).unwrap();
        handle.close().await;
        drop(handle);
        let mut stopped = false;
        while let Ok(msg) = read_cast_frame(&mut far).await {
            stopped |= msg.namespace == NS_RECEIVER && msg.payload_utf8.is_some_and(|p| p.contains("\"STOP\""));
        }
        assert!(stopped, "the connection closed without the STOP");
    }

    #[tokio::test]
    async fn a_device_that_never_answers_the_handshake_is_given_up_on() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let silent = tokio::spawn(async move {
            let _held = listener.accept().await;
            std::future::pending::<()>().await;
        });
        let _ = rustls::crypto::ring::default_provider().install_default();
        let anchors = Arc::new(AuthTrustAnchors::from_pem_bytes(include_bytes!("../../certs/cast_root_cas.pem")).unwrap());
        let device = CastDevice {
            id: "tv".into(),
            friendly_name: "TV".into(),
            model_name: "Chromecast".into(),
            ip: std::net::Ipv4Addr::LOCALHOST,
            port,
        };
        let result = tokio::time::timeout(Duration::from_secs(20), CastSessionHandle::connect(device, anchors, Arc::new(|_| {}))).await;
        assert!(matches!(result, Ok(Err(CastError::Connection(_)))), "still waiting");
        silent.abort();
    }
}

#[cfg(test)]
mod handshake_tests {
    use super::*;
    use ring::rand::SystemRandom;
    use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair};

    fn signed(message: &[u8]) -> (CertificateDer<'static>, Vec<u8>) {
        let kp = rcgen::KeyPair::generate().unwrap();
        let cert = rcgen::CertificateParams::new(vec!["cast.test".to_string()]).unwrap().self_signed(&kp).unwrap();
        let rng = SystemRandom::new();
        let ring_kp = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &kp.serialize_der(), &rng).unwrap();
        let signature = ring_kp.sign(&rng, message).unwrap().as_ref().to_vec();
        (CertificateDer::from(cert.der().to_vec()), signature)
    }

    #[test]
    fn a_signature_made_with_the_certificates_key_is_accepted_and_any_other_is_not() {
        let (cert, signature) = signed(b"handshake transcript");
        let scheme = SignatureScheme::ECDSA_NISTP256_SHA256;
        assert!(verify_handshake_signature(b"handshake transcript", &cert, scheme, &signature).is_ok());
        assert!(verify_handshake_signature(b"another transcript", &cert, scheme, &signature).is_err(), "signature over other data");
        // A certificate replayed without its key: someone else's signature does not verify against it.
        let (other_cert, _) = signed(b"x");
        assert!(verify_handshake_signature(b"handshake transcript", &other_cert, scheme, &signature).is_err());
        assert!(verify_handshake_signature(b"handshake transcript", &cert, SignatureScheme::RSA_PSS_SHA256, &signature).is_err());
    }
}
