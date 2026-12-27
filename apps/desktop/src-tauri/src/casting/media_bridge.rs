use crate::casting::CastError;
use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, Path, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
    routing::get,
};
use bytes::{Bytes, BytesMut};
use futures::stream;
use hyper::server::conn::http1;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use if_addrs::{IfAddr, get_if_addrs};
use nimbus_security::{SafeHttpClient, StreamProxy};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::{Mutex, RwLock, oneshot};
use tokio::task::JoinSet;
use tower_http::cors::{Any, CorsLayer};
use tracing::{debug, info, warn};
use uuid::Uuid;

/// A video the TV may read through the bridge. The address comes from the core, already checked.
#[derive(Clone)]
pub struct StreamSession {
    pub upstream_url: String,
    pub headers: HashMap<String, String>,
    pub content_type: Option<String>,
    /// The torrent engine's loopback address (the only local address a session may use); everything else goes through
    /// the network policy.
    pub local: bool,
}

#[derive(Clone)]
pub struct RemuxSession {
    pub upstream_url: String,
    pub headers: HashMap<String, String>,
    /// false = `-c:v copy` (H.264/HEVC passthrough); true = transcode video to H.264 for legacy Cast devices
    pub transcode_video_to_h264: bool,
    /// Optional start offset passed as `-ss` before `-i`
    pub start_position_secs: Option<f64>,
    /// True only for the local torrent engine's loopback HTTP server; all other inputs are routed via [`StreamProxy`].
    pub local: bool,
}

#[derive(Clone)]
struct StoredRemuxSession {
    /// Loopback capability URL from [`StreamProxy`] (for remote inputs) or validated loopback torrent URL (for local inputs).
    input_url: String,
    /// Validated headers (empty when routed through [`StreamProxy`], which attaches them upstream).
    headers: HashMap<String, String>,
    transcode_video_to_h264: bool,
    start_position_secs: Option<f64>,
    local: bool,
}

#[derive(Clone)]
struct BridgeAppState {
    streams: Arc<RwLock<HashMap<String, StreamSession>>>,
    remuxes: Arc<RwLock<HashMap<String, StoredRemuxSession>>>,
    /// Subtitles already converted to WebVTT by the core's checked read: nothing is fetched when the TV asks.
    subtitles: Arc<RwLock<HashMap<String, String>>>,
    /// Relays an add-on's link: every redirect hop is checked against the network policy.
    http: SafeHttpClient,
    /// Loopback HTTP/HLS policy proxy used to isolate FFmpeg `-i` inputs from raw upstream URLs and SSRF redirects.
    stream_proxy: Arc<Mutex<Option<Arc<StreamProxy>>>>,
    /// For the torrent engine's loopback address only: no redirects, no proxy.
    local_client: reqwest::Client,
    ffmpeg_path: Option<PathBuf>,
    /// The only machine the bridge answers: the TV being cast to.
    peer: Arc<std::sync::RwLock<Option<Ipv4Addr>>>,
    /// The running FFmpeg of each remux session, so a new request for the same session ends the old process.
    ffmpeg_jobs: Arc<Mutex<HashMap<String, oneshot::Sender<()>>>>,
}

pub struct MediaBridge {
    state: BridgeAppState,
    /// Where the bridge listens: the computer's address on the TV's network, and the port.
    addr: std::sync::Mutex<Option<(Ipv4Addr, u16)>>,
    server: Mutex<Option<tokio::task::JoinHandle<()>>>,
}

impl MediaBridge {
    /// Nothing listens until a cast starts ([`Self::listen_for`]).
    pub async fn start(http: SafeHttpClient) -> Result<Self, CastError> {
        let local_client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .build()
            .map_err(|e| CastError::MediaBridge(format!("Failed to build HTTP client: {}", e.without_url())))?;

        let ffmpeg_path = resolve_ffmpeg_binary();
        if let Some(ref path) = ffmpeg_path {
            info!(ffmpeg = %path.display(), "FFmpeg binary detected for Chromecast remuxing");
        } else {
            info!("FFmpeg binary not found; on-the-fly remuxing disabled until FFmpeg is available");
        }

        let state = BridgeAppState {
            streams: Arc::new(RwLock::new(HashMap::new())),
            remuxes: Arc::new(RwLock::new(HashMap::new())),
            subtitles: Arc::new(RwLock::new(HashMap::new())),
            http,
            stream_proxy: Arc::new(Mutex::new(None)),
            local_client,
            ffmpeg_path,
            peer: Arc::new(std::sync::RwLock::new(None)),
            ffmpeg_jobs: Arc::new(Mutex::new(HashMap::new())),
        };
        Ok(Self { state, addr: std::sync::Mutex::new(None), server: Mutex::new(None) })
    }

    /// Start answering on this computer's address on the TV's network, and only to the TV. Called before every load;
    /// a bridge already listening there keeps its port.
    pub async fn listen_for(&self, device_ip: Ipv4Addr) -> Result<(), CastError> {
        self.listen_on(resolve_lan_ipv4_for_target(device_ip)?, device_ip).await
    }

    async fn listen_on(&self, lan_ip: Ipv4Addr, device_ip: Ipv4Addr) -> Result<(), CastError> {
        *self.state.peer.write().unwrap_or_else(|e| e.into_inner()) = Some(device_ip);
        let mut server = self.server.lock().await;
        if server.is_some() && self.addr.lock().map(|a| a.is_some_and(|(ip, _)| ip == lan_ip)).unwrap_or(false) {
            return Ok(());
        }
        if let Some(old) = server.take() {
            old.abort();
        }

        let state = self.state.clone();
        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods([Method::GET, Method::HEAD, Method::OPTIONS])
            .allow_headers(Any)
            .expose_headers([header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ACCEPT_RANGES]);

        let router = Router::new()
            .route("/stream/{session_id}", get(proxy_stream_handler).head(proxy_stream_handler))
            .route("/remux/{file}", get(remux_stream_handler).head(remux_stream_handler))
            .route("/subtitles/{file}", get(subtitle_handler))
            .layer(axum::middleware::from_fn_with_state(state.clone(), only_the_cast_device))
            .layer(cors)
            .with_state(state);

        // The LAN address only: not reachable from other interfaces, and not from loopback.
        let listener = TcpListener::bind(SocketAddr::from((lan_ip, 0)))
            .await
            .map_err(|e| CastError::MediaBridge(format!("Failed to bind media bridge: {e}")))?;

        let port = listener.local_addr()?.port();
        info!(%lan_ip, port, "Chromecast LAN media bridge listening");

        *server = Some(tokio::spawn(serve_connections(listener, router)));
        *self.addr.lock().unwrap_or_else(|e| e.into_inner()) = Some((lan_ip, port));
        Ok(())
    }

    /// Stop listening, cut off what is still being sent, and forget which device was allowed. Nothing the cast started
    /// is left running.
    pub async fn shutdown(&self) {
        if let Some(task) = self.server.lock().await.take() {
            task.abort();
            let _ = task.await;
        }
        self.clear_sessions().await;
        // Only FFmpeg reads through it; the next remux starts another.
        drop(self.state.stream_proxy.lock().await.take());
        *self.addr.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.state.peer.write().unwrap_or_else(|e| e.into_inner()) = None;
    }

    fn base_url(&self) -> Result<String, CastError> {
        let (ip, port) = (*self.addr.lock().unwrap_or_else(|e| e.into_inner()))
            .ok_or_else(|| CastError::MediaBridge("The media bridge isn't listening".into()))?;
        Ok(format!("http://{ip}:{port}"))
    }

    pub fn is_ffmpeg_available(&self) -> bool {
        self.state.ffmpeg_path.is_some()
    }

    pub async fn register_stream(&self, session: StreamSession) -> Result<String, CastError> {
        check_upstream(&session.upstream_url)?;
        let session_id = Uuid::new_v4().to_string();
        self.state.streams.write().await.insert(session_id.clone(), session);
        Ok(session_id)
    }

    async fn ensure_stream_proxy(&self) -> Result<Arc<StreamProxy>, CastError> {
        let mut slot = self.state.stream_proxy.lock().await;
        if let Some(proxy) = slot.as_ref() {
            return Ok(proxy.clone());
        }
        let proxy = StreamProxy::start(self.state.http.clone())
            .await
            .map_err(|e| CastError::MediaBridge(format!("Failed to start stream policy proxy: {e}")))?;
        *slot = Some(proxy.clone());
        Ok(proxy)
    }

    pub async fn register_remux(&self, session: RemuxSession) -> Result<String, CastError> {
        if self.state.ffmpeg_path.is_none() {
            return Err(CastError::MediaBridge("FFmpeg binary not found (set NIMBUS_FFMPEG or place ffmpeg in PATH)".into()));
        }
        let stored = self.prepare_remux_session(session).await?;
        let session_id = Uuid::new_v4().to_string();
        self.state.remuxes.write().await.insert(session_id.clone(), stored);
        Ok(session_id)
    }

    async fn prepare_remux_session(&self, session: RemuxSession) -> Result<StoredRemuxSession, CastError> {
        check_upstream(&session.upstream_url)?;
        // Reject CRLF / control characters in all header keys and values before anything touches FFmpeg or the proxy.
        let validated_headers = validate_remux_headers(&session.headers)?;
        let (input_url, headers) = if session.local {
            let parsed = url::Url::parse(&session.upstream_url).map_err(|e| CastError::MediaBridge(format!("Invalid local URL: {e}")))?;
            if parsed.scheme() != "http" || !matches!(parsed.host_str(), Some("127.0.0.1" | "localhost" | "[::1]")) {
                return Err(CastError::MediaBridge("Local remux inputs must be loopback http:// URLs".into()));
            }
            // Local torrent URLs carry no upstream headers.
            (session.upstream_url, HashMap::new())
        } else {
            let parsed =
                url::Url::parse(&session.upstream_url).map_err(|e| CastError::MediaBridge(format!("Invalid upstream URL: {e}")))?;
            let proxy = self.ensure_stream_proxy().await?;
            let proxy_session = proxy
                .register(parsed, validated_headers)
                .map_err(|e| CastError::MediaBridge(format!("Upstream URL rejected by policy proxy: {e}")))?;
            // StreamProxy injects the validated headers upstream; FFmpeg only sees the loopback capability URL.
            (proxy_session.url, HashMap::new())
        };
        Ok(StoredRemuxSession {
            input_url,
            headers,
            transcode_video_to_h264: session.transcode_video_to_h264,
            start_position_secs: session.start_position_secs,
            local: session.local,
        })
    }

    /// Keep a subtitle, already converted to WebVTT, for the TV to fetch.
    pub async fn register_subtitle(&self, vtt: String) -> String {
        let session_id = Uuid::new_v4().to_string();
        self.state.subtitles.write().await.insert(session_id.clone(), vtt);
        session_id
    }

    pub fn stream_url(&self, session_id: &str) -> Result<String, CastError> {
        Ok(format!("{}/stream/{}", self.base_url()?, session_id))
    }

    pub fn remux_url(&self, session_id: &str) -> Result<String, CastError> {
        Ok(format!("{}/remux/{}.mp4", self.base_url()?, session_id))
    }

    pub fn subtitle_url(&self, session_id: &str) -> Result<String, CastError> {
        Ok(format!("{}/subtitles/{}.vtt", self.base_url()?, session_id))
    }

    /// Forget every session and end the FFmpeg processes still running for them.
    pub async fn clear_sessions(&self) {
        self.state.streams.write().await.clear();
        self.state.remuxes.write().await.clear();
        self.state.subtitles.write().await.clear();
        if let Some(proxy) = self.state.stream_proxy.lock().await.as_ref() {
            proxy.revoke_all();
        }
        for (_, stop) in self.state.ffmpeg_jobs.lock().await.drain() {
            let _ = stop.send(());
        }
    }
}

/// Answers on `listener`. The connections belong to this task and end with it: one from a TV that was switched off, or
/// that never hangs up, would otherwise go on downloading the video after the cast (`axum::serve` lets them).
async fn serve_connections(listener: TcpListener, router: Router) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((socket, peer)) => {
                    let service = TowerToHyperService::new(router.clone().layer(axum::Extension(ConnectInfo(peer))));
                    connections.spawn(async move {
                        if let Err(e) = http1::Builder::new().serve_connection(TokioIo::new(socket), service).await {
                            debug!(error = %e, "Chromecast LAN media bridge connection ended early");
                        }
                    });
                }
                Err(e) => {
                    // Out of sockets, say: give it a moment rather than spin.
                    warn!(error = %e, "Chromecast LAN media bridge couldn't take a connection");
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
            },
            Some(_) = connections.join_next() => {} // forget the finished ones
        }
    }
}

/// Reject `\r`, `\n`, `\0`, control characters, or invalid header names before formatting FFmpeg `-headers`
/// or registering with [`StreamProxy`].
fn validate_remux_headers(headers: &HashMap<String, String>) -> Result<Vec<(String, String)>, CastError> {
    let mut validated = Vec::with_capacity(headers.len());
    for (k, v) in headers {
        if k.is_empty()
            || k.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0 || b == b':' || b <= 0x20 || b >= 0x7f)
            || v.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0 || b == 0x7f || (b < 0x20 && b != b'\t'))
        {
            return Err(CastError::MediaBridge("Invalid characters in stream header".into()));
        }
        let pair = nimbus_security::validate_header(k, v).map_err(|e| CastError::MediaBridge(e.to_string()))?;
        validated.push(pair);
    }
    Ok(validated)
}

/// Format validated headers for FFmpeg's `-headers` flag, rejecting any CR/LF/NUL injection in keys or values.
fn format_ffmpeg_headers(headers: &HashMap<String, String>) -> Result<String, CastError> {
    let mut raw_headers = String::new();
    for (k, v) in headers {
        if k.is_empty()
            || k.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0 || b == b':' || b <= 0x20 || b >= 0x7f)
            || v.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0 || b == 0x7f || (b < 0x20 && b != b'\t'))
        {
            return Err(CastError::MediaBridge("Rejected header containing control or CRLF characters".into()));
        }
        raw_headers.push_str(k);
        raw_headers.push_str(": ");
        raw_headers.push_str(v);
        raw_headers.push_str("\r\n");
    }
    Ok(raw_headers)
}

/// Only http(s) addresses may be relayed or handed to FFmpeg: no `file:`, `concat:` or other inputs.
fn check_upstream(url: &str) -> Result<(), CastError> {
    let ok = url::Url::parse(url).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
    if ok { Ok(()) } else { Err(CastError::MediaBridge("Only http and https links can be cast".into())) }
}

/// Answers only the TV that is being cast to; anything else on the network gets 403.
async fn only_the_cast_device(
    State(state): State<BridgeAppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
    next: Next,
) -> Response {
    let allowed = *state.peer.read().unwrap_or_else(|e| e.into_inner());
    match (allowed, peer.ip()) {
        (Some(a), IpAddr::V4(p)) if a == p => next.run(req).await,
        _ => {
            debug!(%peer, "media bridge refused a request from another machine");
            StatusCode::FORBIDDEN.into_response()
        }
    }
}

/// Checks `NIMBUS_FFMPEG`, next to the current executable, and finally `PATH`.
fn resolve_ffmpeg_binary() -> Option<PathBuf> {
    let bin_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };

    if let Some(env_path) = std::env::var_os("NIMBUS_FFMPEG") {
        let p = PathBuf::from(env_path);
        if p.is_file() {
            return Some(p);
        }
    }

    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sidecar = dir.join(bin_name);
        if sidecar.is_file() {
            return Some(sidecar);
        }
    }

    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    None
}

pub fn resolve_lan_ipv4_for_target(target_ip: Ipv4Addr) -> Result<Ipv4Addr, CastError> {
    let ifaces = get_if_addrs().map_err(|e| CastError::MediaBridge(format!("Failed to enumerate network interfaces: {e}")))?;

    let target_u32 = u32::from(target_ip);
    let mut fallback_rfc1918: Option<Ipv4Addr> = None;

    for iface in &ifaces {
        if iface.is_loopback() {
            continue;
        }
        if let IfAddr::V4(v4) = &iface.addr {
            let ip_u32 = u32::from(v4.ip);
            let mask_u32 = u32::from(v4.netmask);

            if mask_u32 != 0 && (ip_u32 & mask_u32) == (target_u32 & mask_u32) {
                return Ok(v4.ip);
            }

            if fallback_rfc1918.is_none() && v4.ip.is_private() {
                fallback_rfc1918 = Some(v4.ip);
            }
        }
    }

    fallback_rfc1918
        .ok_or_else(|| CastError::MediaBridge(format!("No active LAN IPv4 interface found matching target Chromecast {target_ip}")))
}

async fn remux_stream_handler(Path(file): Path<String>, State(state): State<BridgeAppState>, method: Method) -> Response {
    let session_id = file.strip_suffix(".mp4").unwrap_or(&file);

    let session = {
        let guard = state.remuxes.read().await;
        guard.get(session_id).cloned()
    };

    let Some(session) = session else {
        return (StatusCode::NOT_FOUND, "Unknown remux session").into_response();
    };

    let Some(ffmpeg_bin) = &state.ffmpeg_path else {
        return (StatusCode::SERVICE_UNAVAILABLE, "FFmpeg unavailable").into_response();
    };

    let mut headers = HeaderMap::new();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("video/mp4"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));

    // Chromecast often sends a HEAD probe before GET; answer without spawning FFmpeg
    if method == Method::HEAD {
        return (StatusCode::OK, headers, Body::empty()).into_response();
    }

    let mut cmd = Command::new(ffmpeg_bin);
    cmd.kill_on_drop(true).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).args(["-hide_banner", "-loglevel", "error"]);

    #[cfg(windows)]
    {
        // Prevent console window flashes on Windows when spawning FFmpeg
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if !session.headers.is_empty() {
        let raw_headers = match format_ffmpeg_headers(&session.headers) {
            Ok(h) => h,
            Err(e) => {
                warn!(%session_id, error = %e, "Refused remux with unsafe headers");
                return (StatusCode::BAD_REQUEST, "Invalid stream headers").into_response();
            }
        };
        cmd.args(["-headers", &raw_headers]);
    }

    if let Some(pos) = session.start_position_secs.filter(|&t| t > 0.0) {
        cmd.args(["-ss", &format!("{pos:.3}")]);
    }

    // Both StreamProxy (remote) and the torrent server (local) serve over loopback HTTP; crypto/hls remain
    // allowed for AES-128 encrypted HLS playlists rewritten by StreamProxy.
    let whitelist = if session.local { "http,tcp" } else { "http,tcp,crypto,hls" };
    cmd.args(["-protocol_whitelist", whitelist]);
    cmd.args(["-i", &session.input_url]);

    // Map primary video + optional primary audio; drop embedded PGS/ASS tracks that break MP4 muxing
    cmd.args(["-map", "0:v:0", "-map", "0:a:0?"]);

    if session.transcode_video_to_h264 {
        cmd.args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "22", "-pix_fmt", "yuv420p"]);
    } else {
        cmd.args(["-c:v", "copy"]);
    }

    // Transcode DTS/TrueHD/E-AC-3/FLAC to universally supported stereo AAC-LC
    cmd.args(["-c:a", "aac", "-b:a", "192k", "-ac", "2"]);

    // Fragmented MP4 flags required for streaming over an unseekable HTTP pipe
    cmd.args(["-f", "mp4", "-movflags", "frag_keyframe+empty_moov+default_base_moof", "pipe:1"]);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            warn!(%session_id, error = %e, "Failed to spawn FFmpeg remux process");
            return (StatusCode::BAD_GATEWAY, "Failed to start FFmpeg remux").into_response();
        }
    };

    let Some(stdout) = child.stdout.take() else {
        return (StatusCode::INTERNAL_SERVER_ERROR, "Missing FFmpeg stdout").into_response();
    };

    let stderr = child.stderr.take();
    let sid_log = session_id.to_string();
    // Set when the TV drops the connection before FFmpeg is done (stopped, seeked, or closed the app).
    let hung_up = Arc::new(AtomicBool::new(false));
    let at_eof = Arc::new(AtomicBool::new(false));
    let hang_up_guard = HangUpGuard { hung_up: hung_up.clone(), at_eof: at_eof.clone() };
    // One FFmpeg per session: a new request for it (the TV re-probing, a seek) ends the one still running, and so does
    // stopping the cast. Dropping `child` kills the process (kill_on_drop).
    let (stop_tx, stop_rx) = oneshot::channel::<()>();
    if let Some(old) = state.ffmpeg_jobs.lock().await.insert(session_id.to_string(), stop_tx) {
        let _ = old.send(());
    }
    tokio::spawn(async move {
        let run = async move {
            let mut err_buf = Vec::new();
            if let Some(mut se) = stderr {
                let _ = se.read_to_end(&mut err_buf).await;
            }
            (child.wait().await, err_buf)
        };
        tokio::select! {
            (status, err_buf) = run => {
                if let Ok(status) = status
                    && !status.success()
                {
                    let msg = String::from_utf8_lossy(&err_buf);
                    let trimmed = msg.trim();
                    if hung_up.load(Ordering::Relaxed) {
                        // FFmpeg can't write once the TV has closed the stream, which is how every stop and seek ends.
                        info!(session_id = %sid_log, "Chromecast closed the remux stream");
                    } else if !trimmed.is_empty() {
                        // FFmpeg's own message can quote the input address, token included.
                        warn!(session_id = %sid_log, %status, stderr = %redact_urls(trimmed), "FFmpeg remux exited with error");
                    }
                }
            }
            _ = stop_rx => {
                info!(session_id = %sid_log, "Ended the FFmpeg remux of a cast that was replaced or stopped");
            }
        }
    });

    info!(%session_id, "Streaming on-the-fly fMP4 remux to Chromecast");

    // The guard comes first in the state so it is dropped before the pipe closes.
    let byte_stream = stream::unfold((hang_up_guard, stdout), |(guard, mut reader)| async move {
        let mut buf = BytesMut::with_capacity(64 * 1024);
        match reader.read_buf(&mut buf).await {
            Ok(0) => {
                guard.at_eof.store(true, Ordering::Relaxed);
                None
            }
            Ok(_) => Some((Ok::<Bytes, std::io::Error>(buf.freeze()), (guard, reader))),
            Err(e) => Some((Err(e), (guard, reader))),
        }
    });

    (StatusCode::OK, headers, Body::from_stream(byte_stream)).into_response()
}

/// Notes that the HTTP response was dropped before FFmpeg's output ended (the receiver hung up).
struct HangUpGuard {
    hung_up: Arc<AtomicBool>,
    at_eof: Arc<AtomicBool>,
}

impl Drop for HangUpGuard {
    fn drop(&mut self) {
        if !self.at_eof.load(Ordering::Relaxed) {
            self.hung_up.store(true, Ordering::Relaxed);
        }
    }
}

async fn proxy_stream_handler(
    Path(session_id): Path<String>,
    State(state): State<BridgeAppState>,
    method: Method,
    req_headers: HeaderMap,
) -> Response {
    let session = {
        let guard = state.streams.read().await;
        guard.get(&session_id).cloned()
    };

    let Some(session) = session else {
        return (StatusCode::NOT_FOUND, "Unknown stream session").into_response();
    };

    let range = req_headers.get(header::RANGE).and_then(|v| v.to_str().ok());
    let if_range = req_headers.get(header::IF_RANGE).and_then(|v| v.to_str().ok());
    if let Some(r) = range {
        debug!(%session_id, range = r, "Forwarding Range request to upstream stream");
    }

    // A HEAD is answered from a GET whose body is dropped: the checked client only issues GETs.
    let upstream_resp = if session.local {
        let mut req = state.local_client.get(&session.upstream_url);
        if let Some(r) = range {
            req = req.header(reqwest::header::RANGE, r);
        }
        if let Some(r) = if_range {
            req = req.header(reqwest::header::IF_RANGE, r);
        }
        req.send().await.map_err(|e| e.without_url().to_string())
    } else {
        let headers: Vec<(String, String)> = session.headers.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        state.http.open_stream(&session.upstream_url, &headers, range, if_range).await.map(|(_, r)| r).map_err(|e| e.to_string())
    };
    let upstream_resp = match upstream_resp {
        Ok(resp) => resp,
        Err(e) => {
            // Neither the log nor the answer to the LAN carries the link: its path or query can hold an access token.
            warn!(%session_id, error = %redact_urls(&e), "Upstream stream request failed");
            return (StatusCode::BAD_GATEWAY, "Upstream stream error").into_response();
        }
    };

    let status = StatusCode::from_u16(upstream_resp.status().as_u16()).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));

    let forward_headers = [header::CONTENT_TYPE, header::CONTENT_LENGTH, header::CONTENT_RANGE, header::ETAG, header::LAST_MODIFIED];

    for h in forward_headers {
        if let Some(val) = upstream_resp.headers().get(h.as_str())
            && let Ok(hv) = HeaderValue::from_bytes(val.as_bytes())
        {
            resp_headers.insert(h, hv);
        }
    }

    if let Some(ref ct) = session.content_type
        && let Ok(hv) = HeaderValue::from_str(ct)
    {
        resp_headers.insert(header::CONTENT_TYPE, hv);
    }

    let body = if method == Method::HEAD { Body::empty() } else { Body::from_stream(upstream_resp.bytes_stream()) };

    (status, resp_headers, body).into_response()
}

async fn subtitle_handler(Path(file): Path<String>, State(state): State<BridgeAppState>) -> Response {
    let session_id = file.strip_suffix(".vtt").unwrap_or(&file);

    let vtt = {
        let guard = state.subtitles.read().await;
        guard.get(session_id).cloned()
    };

    let Some(vtt) = vtt else {
        return (StatusCode::NOT_FOUND, "Unknown subtitle session").into_response();
    };

    let mut headers = HeaderMap::new();
    headers.insert(HeaderName::from_static("content-type"), HeaderValue::from_static("text/vtt; charset=utf-8"));

    (StatusCode::OK, headers, vtt).into_response()
}

/// `text` with every http(s) address in it reduced to its host, for logs.
fn redact_urls(text: &str) -> String {
    text.split_whitespace()
        .map(|w| {
            if w.starts_with("http://") || w.starts_with("https://") {
                nimbus_security::redact_url(w.trim_end_matches([',', ';', ')', '"', '\'']))
            } else {
                w.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn convert_to_webvtt(input: &str) -> String {
    let normalized = input.trim_start_matches('\u{feff}').replace("\r\n", "\n");

    if normalized.trim_start().starts_with("WEBVTT") {
        return normalized;
    }

    if normalized.contains("[Script Info]") || normalized.lines().any(|l| l.starts_with("Dialogue:")) {
        return ass_to_webvtt(&normalized);
    }

    srt_to_webvtt(&normalized)
}

fn srt_to_webvtt(srt: &str) -> String {
    let mut out = String::from("WEBVTT\n\n");

    for block in srt.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim_end).collect();
        if lines.is_empty() {
            continue;
        }

        let time_idx = if lines[0].contains("-->") {
            0
        } else if lines.len() > 1 && lines[1].contains("-->") {
            1
        } else {
            continue;
        };

        let timestamp_line = lines[time_idx].replace(',', ".");
        out.push_str(&timestamp_line);
        out.push('\n');

        for text_line in &lines[(time_idx + 1)..] {
            out.push_str(text_line);
            out.push('\n');
        }
        out.push('\n');
    }

    out
}

fn ass_to_webvtt(ass: &str) -> String {
    let mut out = String::from("WEBVTT\n\n");

    for line in ass.lines() {
        let Some(rest) = line.strip_prefix("Dialogue:") else {
            continue;
        };

        let parts: Vec<&str> = rest.splitn(10, ',').collect();
        if parts.len() < 10 {
            continue;
        }

        let start = format_ass_timestamp(parts[1].trim());
        let end = format_ass_timestamp(parts[2].trim());
        let clean_text = strip_ass_tags(parts[9].trim());

        if clean_text.is_empty() {
            continue;
        }

        out.push_str(&format!("{start} --> {end}\n{clean_text}\n\n"));
    }

    out
}

fn format_ass_timestamp(ts: &str) -> String {
    let mut hms_cs = ts.split('.');
    let hms = hms_cs.next().unwrap_or("0:00:00");
    let cs = hms_cs.next().unwrap_or("00");

    let mut parts = hms.split(':');
    let h: u32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let m: u32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let s: u32 = parts.next().and_then(|v| v.parse().ok()).unwrap_or(0);
    let ms: u32 = cs.parse::<u32>().unwrap_or(0) * 10;

    format!("{h:02}:{m:02}:{s:02}.{ms:03}")
}

fn strip_ass_tags(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut in_brace = false;

    for ch in text.chars() {
        match ch {
            '{' => in_brace = true,
            '}' => in_brace = false,
            _ if !in_brace => result.push(ch),
            _ => {}
        }
    }

    result.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_security::NetworkPolicy;

    #[test]
    fn ffmpeg_header_formatting_rejects_crlf_and_control_chars() {
        let mut ok = HashMap::new();
        ok.insert("User-Agent".into(), "Nimbus/0.5".into());
        assert_eq!(format_ffmpeg_headers(&ok).unwrap(), "User-Agent: Nimbus/0.5\r\n");
        assert!(validate_remux_headers(&ok).is_ok());

        for (k, v) in [
            ("User-Agent", "ok\r\nX-Injected: evil"),
            ("User-Agent", "ok\nX-Injected: evil"),
            ("User-Agent", "ok\0null"),
            ("Bad\r\nKey", "val"),
            ("Bad:Key", "val"),
            ("", "val"),
        ] {
            let mut bad = HashMap::new();
            bad.insert(k.to_owned(), v.to_owned());
            assert!(format_ffmpeg_headers(&bad).is_err(), "format should reject ({k:?}, {v:?})");
            assert!(validate_remux_headers(&bad).is_err(), "validate should reject ({k:?}, {v:?})");
        }
    }

    #[tokio::test]
    async fn remux_routes_remote_inputs_through_stream_proxy_and_revokes_on_clear() {
        let http = SafeHttpClient::new(NetworkPolicy::default().shared());
        let bridge = MediaBridge::start(http).await.unwrap();
        let mut headers = HashMap::new();
        headers.insert("Authorization".into(), "Bearer top-secret".into());

        let stored = bridge
            .prepare_remux_session(RemuxSession {
                upstream_url: "https://cdn.example.com/movie.mkv".into(),
                headers,
                transcode_video_to_h264: false,
                start_position_secs: None,
                local: false,
            })
            .await
            .unwrap();

        assert!(stored.input_url.starts_with("http://127.0.0.1:") && stored.input_url.contains("/s/"), "{}", stored.input_url);
        assert!(stored.headers.is_empty(), "headers must stay inside StreamProxy, not passed to FFmpeg");

        // CRLF headers are rejected before proxy registration.
        let mut crlf = HashMap::new();
        crlf.insert("Referer".into(), "https://ok.example\r\nHost: evil".into());
        assert!(
            bridge
                .prepare_remux_session(RemuxSession {
                    upstream_url: "https://cdn.example.com/movie.mkv".into(),
                    headers: crlf,
                    transcode_video_to_h264: false,
                    start_position_secs: None,
                    local: false,
                })
                .await
                .is_err()
        );

        // Shutting down revokes the proxy capability URL cleanly.
        bridge.shutdown().await;
    }

    /// Whether anything on this computer still answers on `port`, waiting a moment for it to let go.
    async fn still_answers(port: u16) -> bool {
        for _ in 0..40 {
            if tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_err() {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        true
    }

    #[tokio::test]
    async fn stopping_the_cast_ends_a_download_the_tv_never_finishes() {
        use futures::StreamExt;
        use tokio::io::AsyncWriteExt;
        const SOON: std::time::Duration = std::time::Duration::from_secs(5);
        // A video that never ends, and a word when nobody is reading it any more.
        let video = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let upstream_url = format!("http://{}/film.mp4", video.local_addr().unwrap());
        let (let_go, was_let_go) = oneshot::channel();
        tokio::spawn(async move {
            let (mut s, _) = video.accept().await.unwrap();
            s.write_all(b"HTTP/1.1 200 OK\r\ncontent-type: video/mp4\r\nconnection: close\r\n\r\n").await.unwrap();
            while s.write_all(&[7u8; 4096]).await.is_ok() {}
            let _ = let_go.send(());
        });

        let bridge = MediaBridge::start(SafeHttpClient::new(NetworkPolicy::default().shared())).await.unwrap();
        bridge.listen_on(Ipv4Addr::LOCALHOST, Ipv4Addr::LOCALHOST).await.unwrap();
        let id =
            bridge.register_stream(StreamSession { upstream_url, headers: HashMap::new(), content_type: None, local: true }).await.unwrap();
        let tv = reqwest::Client::builder().no_proxy().build().unwrap();
        let mut film = tv.get(bridge.stream_url(&id).unwrap()).send().await.unwrap().bytes_stream();
        assert!(film.next().await.unwrap().unwrap().iter().all(|b| *b == 7));
        let port = bridge.addr.lock().unwrap().unwrap().1;

        // The TV has stopped reading, but keeps its connection.
        bridge.shutdown().await;
        tokio::time::timeout(SOON, was_let_go).await.expect("still downloading after the cast").unwrap();
        assert!(!still_answers(port).await, "still listening after the cast");
        drop(film);

        // The next cast works as the first did.
        bridge.listen_on(Ipv4Addr::LOCALHOST, Ipv4Addr::LOCALHOST).await.unwrap();
        let vtt = bridge.register_subtitle("WEBVTT\n\n".into()).await;
        let res = tv.get(bridge.subtitle_url(&vtt).unwrap()).send().await.unwrap();
        assert_eq!((res.status().as_u16(), res.text().await.unwrap().as_str()), (200, "WEBVTT\n\n"));
        // And still answers nobody but the TV.
        bridge.listen_on(Ipv4Addr::LOCALHOST, Ipv4Addr::new(192, 0, 2, 1)).await.unwrap();
        assert_eq!(tv.get(bridge.subtitle_url(&vtt).unwrap()).send().await.unwrap().status().as_u16(), 403);
        bridge.shutdown().await;
    }

    #[tokio::test]
    async fn the_stream_proxy_stops_with_the_cast() {
        let bridge = MediaBridge::start(SafeHttpClient::new(NetworkPolicy::default().shared())).await.unwrap();
        for _ in 0..2 {
            let stored = bridge
                .prepare_remux_session(RemuxSession {
                    upstream_url: "https://cdn.example.com/movie.mkv".into(),
                    headers: HashMap::new(),
                    transcode_video_to_h264: false,
                    start_position_secs: None,
                    local: false,
                })
                .await
                .unwrap();
            let port = url::Url::parse(&stored.input_url).unwrap().port().unwrap();
            assert!(tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_ok());
            // Between two videos of one cast it stays; with the cast it goes.
            bridge.clear_sessions().await;
            assert!(tokio::net::TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await.is_ok());
            bridge.shutdown().await;
            assert!(!still_answers(port).await, "the proxy outlived the cast");
        }
    }
}
