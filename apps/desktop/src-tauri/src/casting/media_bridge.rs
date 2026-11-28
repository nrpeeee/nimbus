use crate::casting::{CastError, SubtitleTrackRequest};
use axum::{
    body::Body,
    extract::{Path, State},
    http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode},
    response::{IntoResponse, Response},
    routing::get,
    Router,
};
use bytes::{Bytes, BytesMut};
use futures::stream;
use if_addrs::{get_if_addrs, IfAddr};
use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tokio::process::Command;
use tokio::sync::RwLock;
use tower_http::cors::{Any, CorsLayer};
use tracing::{debug, info, warn};
use uuid::Uuid;

#[derive(Clone)]
pub struct StreamSession {
    pub upstream_url: String,
    pub headers: HashMap<String, String>,
    pub content_type: Option<String>,
}

#[derive(Clone)]
pub struct RemuxSession {
    pub upstream_url: String,
    pub headers: HashMap<String, String>,
    /// false = `-c:v copy` (H.264/HEVC passthrough); true = transcode video to H.264 for legacy Cast devices
    pub transcode_video_to_h264: bool,
    /// Optional start offset passed as `-ss` before `-i`
    pub start_position_secs: Option<f64>,
}

#[derive(Clone)]
pub struct SubtitleSession {
    pub track: SubtitleTrackRequest,
}

#[derive(Clone)]
struct BridgeAppState {
    streams: Arc<RwLock<HashMap<String, StreamSession>>>,
    remuxes: Arc<RwLock<HashMap<String, RemuxSession>>>,
    subtitles: Arc<RwLock<HashMap<String, SubtitleSession>>>,
    http_client: reqwest::Client,
    ffmpeg_path: Option<PathBuf>,
}

pub struct MediaBridge {
    port: u16,
    state: BridgeAppState,
}

impl MediaBridge {
    pub async fn start() -> Result<Self, CastError> {
        let http_client = reqwest::Client::builder()
            .build()
            .map_err(|e| CastError::MediaBridge(format!("Failed to build HTTP client: {e}")))?;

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
            http_client,
            ffmpeg_path,
        };

        let cors = CorsLayer::new()
            .allow_origin(Any)
            .allow_methods([Method::GET, Method::HEAD, Method::OPTIONS])
            .allow_headers(Any)
            .expose_headers([
                header::CONTENT_LENGTH,
                header::CONTENT_RANGE,
                header::ACCEPT_RANGES,
            ]);

        let router = Router::new()
            .route(
                "/stream/{session_id}",
                get(proxy_stream_handler).head(proxy_stream_handler),
            )
            .route(
                "/remux/{file}",
                get(remux_stream_handler).head(remux_stream_handler),
            )
            .route("/subtitles/{file}", get(subtitle_handler))
            .layer(cors)
            .with_state(state.clone());

        let listener = TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], 0)))
            .await
            .map_err(|e| CastError::MediaBridge(format!("Failed to bind media bridge: {e}")))?;

        let port = listener.local_addr()?.port();
        info!(port, "Chromecast LAN media bridge listening");

        tokio::spawn(async move {
            if let Err(err) = axum::serve(listener, router).await {
                warn!(error = %err, "Chromecast LAN media bridge exited with error");
            }
        });

        Ok(Self { port, state })
    }

    pub fn is_ffmpeg_available(&self) -> bool {
        self.state.ffmpeg_path.is_some()
    }

    pub async fn register_stream(&self, session: StreamSession) -> String {
        let session_id = Uuid::new_v4().to_string();
        self.state
            .streams
            .write()
            .await
            .insert(session_id.clone(), session);
        session_id
    }

    pub async fn register_remux(&self, session: RemuxSession) -> Result<String, CastError> {
        if self.state.ffmpeg_path.is_none() {
            return Err(CastError::MediaBridge(
                "FFmpeg binary not found (set NIMBUS_FFMPEG or place ffmpeg in PATH)".into(),
            ));
        }
        let session_id = Uuid::new_v4().to_string();
        self.state
            .remuxes
            .write()
            .await
            .insert(session_id.clone(), session);
        Ok(session_id)
    }

    pub async fn register_subtitle(&self, track: SubtitleTrackRequest) -> String {
        let session_id = Uuid::new_v4().to_string();
        self.state
            .subtitles
            .write()
            .await
            .insert(session_id.clone(), SubtitleSession { track });
        session_id
    }

    pub fn stream_url_for(&self, target_device_ip: Ipv4Addr, session_id: &str) -> Result<String, CastError> {
        let lan_ip = resolve_lan_ipv4_for_target(target_device_ip)?;
        Ok(format!("http://{}:{}/stream/{}", lan_ip, self.port, session_id))
    }

    pub fn remux_url_for(&self, target_device_ip: Ipv4Addr, session_id: &str) -> Result<String, CastError> {
        let lan_ip = resolve_lan_ipv4_for_target(target_device_ip)?;
        Ok(format!("http://{}:{}/remux/{}.mp4", lan_ip, self.port, session_id))
    }

    pub fn subtitle_url_for(&self, target_device_ip: Ipv4Addr, session_id: &str) -> Result<String, CastError> {
        let lan_ip = resolve_lan_ipv4_for_target(target_device_ip)?;
        Ok(format!("http://{}:{}/subtitles/{}.vtt", lan_ip, self.port, session_id))
    }

    pub async fn clear_sessions(&self) {
        self.state.streams.write().await.clear();
        self.state.remuxes.write().await.clear();
        self.state.subtitles.write().await.clear();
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
    let ifaces = get_if_addrs()
        .map_err(|e| CastError::MediaBridge(format!("Failed to enumerate network interfaces: {e}")))?;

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

    fallback_rfc1918.ok_or_else(|| {
        CastError::MediaBridge(format!(
            "No active LAN IPv4 interface found matching target Chromecast {target_ip}"
        ))
    })
}

async fn remux_stream_handler(
    Path(file): Path<String>,
    State(state): State<BridgeAppState>,
    method: Method,
) -> Response {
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
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .args(["-hide_banner", "-loglevel", "error"]);

    #[cfg(windows)]
    {
        // Prevent console window flashes on Windows when spawning FFmpeg
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    if !session.headers.is_empty()
        && (session.upstream_url.starts_with("http://")
            || session.upstream_url.starts_with("https://"))
    {
        let mut raw_headers = String::new();
        for (k, v) in &session.headers {
            raw_headers.push_str(k);
            raw_headers.push_str(": ");
            raw_headers.push_str(v);
            raw_headers.push_str("\r\n");
        }
        cmd.args(["-headers", &raw_headers]);
    }

    if let Some(pos) = session.start_position_secs.filter(|&t| t > 0.0) {
        cmd.args(["-ss", &format!("{pos:.3}")]);
    }

    cmd.args(["-i", &session.upstream_url]);

    // Map primary video + optional primary audio; drop embedded PGS/ASS tracks that break MP4 muxing
    cmd.args(["-map", "0:v:0", "-map", "0:a:0?"]);

    if session.transcode_video_to_h264 {
        cmd.args([
            "-c:v", "libx264", "-preset", "veryfast", "-crf", "22", "-pix_fmt", "yuv420p",
        ]);
    } else {
        cmd.args(["-c:v", "copy"]);
    }

    // Transcode DTS/TrueHD/E-AC-3/FLAC to universally supported stereo AAC-LC
    cmd.args(["-c:a", "aac", "-b:a", "192k", "-ac", "2"]);

    // Fragmented MP4 flags required for streaming over an unseekable HTTP pipe
    cmd.args([
        "-f",
        "mp4",
        "-movflags",
        "frag_keyframe+empty_moov+default_base_moof",
        "pipe:1",
    ]);

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            warn!(%session_id, error = %e, "Failed to spawn FFmpeg remux process");
            return (
                StatusCode::BAD_GATEWAY,
                format!("Failed to start FFmpeg remux: {e}"),
            )
                .into_response();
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
    tokio::spawn(async move {
        let mut err_buf = Vec::new();
        if let Some(mut se) = stderr {
            let _ = se.read_to_end(&mut err_buf).await;
        }
        if let Ok(status) = child.wait().await
            && !status.success()
        {
            let msg = String::from_utf8_lossy(&err_buf);
            let trimmed = msg.trim();
            if hung_up.load(Ordering::Relaxed) {
                // FFmpeg can't write once the TV has closed the stream, which is how every stop and seek ends.
                info!(session_id = %sid_log, "Chromecast closed the remux stream");
            } else if !trimmed.is_empty() {
                warn!(session_id = %sid_log, %status, stderr = trimmed, "FFmpeg remux exited with error");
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

    let reqwest_method = if method == Method::HEAD {
        reqwest::Method::HEAD
    } else {
        reqwest::Method::GET
    };

    let mut upstream_req = state.http_client.request(reqwest_method, &session.upstream_url);

    for (k, v) in &session.headers {
        upstream_req = upstream_req.header(k, v);
    }

    if let Some(range) = req_headers.get(header::RANGE) {
        if let Ok(range_str) = range.to_str() {
            debug!(%session_id, range = range_str, "Forwarding Range request to upstream stream");
            upstream_req = upstream_req.header(reqwest::header::RANGE, range_str);
        }
    }
    if let Some(if_range) = req_headers.get(header::IF_RANGE) {
        if let Ok(val_str) = if_range.to_str() {
            upstream_req = upstream_req.header(reqwest::header::IF_RANGE, val_str);
        }
    }

    let upstream_resp = match upstream_req.send().await {
        Ok(resp) => resp,
        Err(e) => {
            warn!(%session_id, error = %e, "Upstream stream request failed");
            return (
                StatusCode::BAD_GATEWAY,
                format!("Upstream stream error: {e}"),
            )
                .into_response();
        }
    };

    let status = StatusCode::from_u16(upstream_resp.status().as_u16())
        .unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);

    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));

    let forward_headers = [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ETAG,
        header::LAST_MODIFIED,
    ];

    for h in forward_headers {
        if let Some(val) = upstream_resp.headers().get(h.as_str()) {
            if let Ok(hv) = HeaderValue::from_bytes(val.as_bytes()) {
                resp_headers.insert(h, hv);
            }
        }
    }

    if let Some(ref ct) = session.content_type {
        if let Ok(hv) = HeaderValue::from_str(ct) {
            resp_headers.insert(header::CONTENT_TYPE, hv);
        }
    }

    let body = if method == Method::HEAD {
        Body::empty()
    } else {
        Body::from_stream(upstream_resp.bytes_stream())
    };

    (status, resp_headers, body).into_response()
}

async fn subtitle_handler(
    Path(file): Path<String>,
    State(state): State<BridgeAppState>,
) -> Response {
    let session_id = file.strip_suffix(".vtt").unwrap_or(&file);

    let sub_session = {
        let guard = state.subtitles.read().await;
        guard.get(session_id).cloned()
    };

    let Some(sub_session) = sub_session else {
        return (StatusCode::NOT_FOUND, "Unknown subtitle session").into_response();
    };

    let raw_text = match load_subtitle_raw(&state.http_client, &sub_session.track.source).await {
        Ok(txt) => txt,
        Err(e) => return (StatusCode::BAD_GATEWAY, e.to_string()).into_response(),
    };

    let vtt = convert_to_webvtt(&raw_text);

    let mut headers = HeaderMap::new();
    headers.insert(
        HeaderName::from_static("content-type"),
        HeaderValue::from_static("text/vtt; charset=utf-8"),
    );

    (StatusCode::OK, headers, vtt).into_response()
}

async fn load_subtitle_raw(client: &reqwest::Client, source: &str) -> Result<String, CastError> {
    if source.starts_with("http://") || source.starts_with("https://") {
        let resp = client
            .get(source)
            .send()
            .await
            .map_err(|e| CastError::Subtitle(format!("Failed to download subtitle: {e}")))?;
        resp.text()
            .await
            .map_err(|e| CastError::Subtitle(format!("Failed to decode subtitle body: {e}")))
    } else {
        let path = PathBuf::from(source);
        tokio::fs::read_to_string(&path)
            .await
            .map_err(|e| CastError::Subtitle(format!("Failed to read subtitle file: {e}")))
    }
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