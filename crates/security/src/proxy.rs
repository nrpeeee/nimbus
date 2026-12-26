//! Loopback HTTP/HLS policy proxy for media playback.
//!
//! Players (`libmpv`, Android Media3 `ExoPlayer`) open media URLs directly,
//! which normally introduces a second DNS lookup outside [`SafeHttpClient`] and
//! lets HLS playlists reference arbitrary private/metadata URLs. Routing
//! playback through [`StreamProxy`] closes that gap:
//!
//! * Listens strictly on `127.0.0.1:<ephemeral>` and verifies `peer.is_loopback()`.
//! * Uses 128-bit cryptographic capability tokens (`/s/<token>/...`).
//! * Rejects browser headers (`Origin`, any `Sec-Fetch-*`) and non-loopback
//!   `Host` headers with `403 Forbidden`.
//! * Proxies every upstream request (`Range`, headers, status codes) through
//!   [`SafeHttpClient`], pinning DNS on every connection and redirect hop.
//! * Parses and rewrites HLS playlists (`.m3u8`, bounded to 2 MiB) so every
//!   variant playlist, segment, `#EXT-X-KEY` URI, `#EXT-X-MAP` URI, and other
//!   `URI="..."` attribute points back to a scoped loopback capability URL.
//! * Meters exact proxied byte throughput per session so `AppCore` reports
//!   accurate `NetStats` byte rates across all players.

use crate::{SafeHttpClient, SecurityError};
use futures::StreamExt;
use reqwest::header::{AUTHORIZATION, COOKIE, HeaderMap, ORIGIN, PROXY_AUTHORIZATION, WWW_AUTHENTICATE};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};
use url::Url;

/// Largest HTTP request head accepted by the loopback proxy.
pub const MAX_HEAD: usize = 16 * 1024;
/// Maximum HLS playlist size buffered and rewritten in memory (2 MiB).
pub const MAX_HLS_PLAYLIST_BYTES: usize = 2 * 1024 * 1024;
/// Maximum leading bytes peeked to sniff `#EXTM3U` / `<MPD` magic bytes before streaming.
const MANIFEST_SNIFF_BYTES: usize = 1024;
/// Maximum concurrent proxy connections (covers video + parallel HLS segment fetches).
const MAX_CONNECTIONS: usize = 16;
/// Maximum rewritten child resources cached per session (FIFO eviction bounds memory for live TV).
const MAX_RESOURCES_PER_SESSION: usize = 16_384;
/// Sliding window for calculating rolling byte throughput.
const RATE_WINDOW: Duration = Duration::from_secs(3);

/// A registered playback session served by [`StreamProxy`].
#[derive(Debug, Clone)]
pub struct ProxySession {
    pub id: u64,
    pub token: String,
    pub url: String,
}

#[derive(Debug, Clone)]
struct UpstreamTarget {
    url: Url,
    headers: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
enum ResourceTarget {
    Upstream(UpstreamTarget),
    /// A URI inside an HLS playlist that was disallowed at rewrite time (e.g. `file://`, credentials).
    Blocked(&'static str),
}

struct RateTracker {
    samples: VecDeque<(Instant, u64)>,
    total_bytes: u64,
}

impl RateTracker {
    fn new() -> Self {
        Self { samples: VecDeque::new(), total_bytes: 0 }
    }

    fn record(&mut self, now: Instant, bytes: u64) {
        if bytes == 0 {
            return;
        }
        self.total_bytes = self.total_bytes.saturating_add(bytes);
        self.samples.push_back((now, bytes));
        self.prune(now);
    }

    fn prune(&mut self, now: Instant) {
        while let Some((ts, _)) = self.samples.front() {
            if now.duration_since(*ts) > RATE_WINDOW {
                self.samples.pop_front();
            } else {
                break;
            }
        }
    }

    fn bytes_per_sec(&mut self, now: Instant) -> u64 {
        self.prune(now);
        let Some((oldest, _)) = self.samples.front() else {
            return 0;
        };
        let total: u64 = self.samples.iter().map(|(_, n)| *n).sum();
        let elapsed = now.duration_since(*oldest).as_secs_f64().max(0.25);
        (total as f64 / elapsed) as u64
    }
}

struct SessionState {
    id: u64,
    root: UpstreamTarget,
    resources: Mutex<ChildTable>,
    rate: Mutex<RateTracker>,
    bytes_transferred: AtomicU64,
    /// Dropped when the session is revoked, cancelling active upstream reads immediately.
    open: watch::Sender<()>,
}

struct ChildTable {
    by_token: HashMap<String, ResourceTarget>,
    by_url: HashMap<String, String>,
    order: VecDeque<(String, Option<String>)>,
}

impl ChildTable {
    fn new() -> Self {
        Self { by_token: HashMap::new(), by_url: HashMap::new(), order: VecDeque::new() }
    }

    fn insert(&mut self, url_key: Option<String>, target: ResourceTarget) -> Result<String, SecurityError> {
        if let Some(ref k) = url_key
            && let Some(existing) = self.by_url.get(k)
        {
            return Ok(existing.clone());
        }
        let token = new_capability_token()?;
        while self.by_token.len() >= MAX_RESOURCES_PER_SESSION
            && let Some((old_tok, old_url)) = self.order.pop_front()
        {
            self.by_token.remove(&old_tok);
            if let Some(u) = old_url {
                self.by_url.remove(&u);
            }
        }
        self.by_token.insert(token.clone(), target);
        if let Some(ref k) = url_key {
            self.by_url.insert(k.clone(), token.clone());
        }
        self.order.push_back((token.clone(), url_key));
        Ok(token)
    }
}

struct Shared {
    port: u16,
    http: SafeHttpClient,
    sessions: Mutex<HashMap<String, Arc<SessionState>>>,
    session_id_to_token: Mutex<HashMap<u64, String>>,
    next_id: AtomicU64,
}

impl Shared {
    fn register_child(
        &self,
        session: &SessionState,
        url_key: Option<String>,
        target: ResourceTarget,
        leaf: &str,
    ) -> Result<String, SecurityError> {
        let child_token = session.resources.lock().unwrap_or_else(|e| e.into_inner()).insert(url_key, target)?;
        let session_token = self.token_for_session(session.id).unwrap_or_default();
        Ok(format!("http://127.0.0.1:{}/s/{session_token}/r/{child_token}/{leaf}", self.port))
    }

    fn token_for_session(&self, id: u64) -> Option<String> {
        self.session_id_to_token.lock().unwrap_or_else(|e| e.into_inner()).get(&id).cloned()
    }

    fn session_by_id(&self, id: u64) -> Option<Arc<SessionState>> {
        let token = self.token_for_session(id)?;
        self.sessions.lock().unwrap_or_else(|e| e.into_inner()).get(&token).cloned()
    }
}

/// Lightweight loopback HTTP/HLS gateway that enforces [`crate::NetworkPolicy`] on every
/// media request made by external decoders (`libmpv`, `ExoPlayer`).
pub struct StreamProxy {
    shared: Arc<Shared>,
    server_task: tokio::task::AbortHandle,
}

impl Drop for StreamProxy {
    fn drop(&mut self) {
        self.server_task.abort();
    }
}

impl StreamProxy {
    /// Start listening on an ephemeral `127.0.0.1` port.
    pub async fn start(http: SafeHttpClient) -> std::io::Result<Arc<Self>> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let port = listener.local_addr()?.port();
        let shared = Arc::new(Shared {
            port,
            http,
            sessions: Mutex::new(HashMap::new()),
            session_id_to_token: Mutex::new(HashMap::new()),
            next_id: AtomicU64::new(1),
        });
        let server_task = tokio::spawn(accept_loop(listener, shared.clone())).abort_handle();
        tracing::info!(port, "loopback stream policy proxy ready");
        Ok(Arc::new(Self { shared, server_task }))
    }

    pub fn port(&self) -> u16 {
        self.shared.port
    }

    /// Register a validated `http`/`https` playback URL and return its scoped loopback capability URL.
    pub fn register(&self, url: Url, headers: Vec<(String, String)>) -> Result<ProxySession, SecurityError> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(SecurityError::SchemeNotAllowed(url.scheme().to_owned()));
        }
        let id = self.shared.next_id.fetch_add(1, Ordering::Relaxed);
        let token = new_capability_token()?;
        let leaf = safe_name(url.path());
        let state = Arc::new(SessionState {
            id,
            root: UpstreamTarget { url, headers },
            resources: Mutex::new(ChildTable::new()),
            rate: Mutex::new(RateTracker::new()),
            bytes_transferred: AtomicU64::new(0),
            open: watch::Sender::new(()),
        });
        self.shared.sessions.lock().unwrap_or_else(|e| e.into_inner()).insert(token.clone(), state);
        self.shared.session_id_to_token.lock().unwrap_or_else(|e| e.into_inner()).insert(id, token.clone());
        let proxy_url = format!("http://127.0.0.1:{}/s/{token}/{leaf}", self.shared.port);
        Ok(ProxySession { id, token, url: proxy_url })
    }

    /// Revoke a session and immediately cancel any in-flight upstream transfers belonging to it.
    pub fn revoke(&self, session_id: u64) {
        let token = self.shared.session_id_to_token.lock().unwrap_or_else(|e| e.into_inner()).remove(&session_id);
        if let Some(tok) = token {
            self.shared.sessions.lock().unwrap_or_else(|e| e.into_inner()).remove(&tok);
        }
    }

    /// Revoke all active sessions (for example on shutdown or full stop).
    pub fn revoke_all(&self) {
        self.shared.session_id_to_token.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.shared.sessions.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Total upstream bytes proxied for `session_id` since it was registered.
    pub fn session_bytes_transferred(&self, session_id: u64) -> u64 {
        self.shared.session_by_id(session_id).map_or(0, |s| s.bytes_transferred.load(Ordering::Relaxed))
    }

    /// Rolling byte download rate (bytes/sec) for `session_id` over the recent window.
    pub fn session_bytes_per_sec(&self, session_id: u64) -> u64 {
        self.shared.session_by_id(session_id).map_or(0, |s| s.rate.lock().unwrap_or_else(|e| e.into_inner()).bytes_per_sec(Instant::now()))
    }
}

/// Generate a 128-bit cryptographically random capability token (32 lowercase hex digits).
pub fn new_capability_token() -> Result<String, SecurityError> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(|e| SecurityError::Random(e.to_string()))?;
    let mut out = String::with_capacity(32);
    for b in bytes {
        out.push(hex_digit(b >> 4));
        out.push(hex_digit(b & 0x0f));
    }
    Ok(out)
}

fn hex_digit(n: u8) -> char {
    match n {
        0..=9 => (b'0' + n) as char,
        10..=15 => (b'a' + (n - 10)) as char,
        _ => '0',
    }
}

fn is_token(s: &str) -> bool {
    s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedRequest {
    method: String,
    path: String,
    host: Option<String>,
    range: Option<String>,
    if_range: Option<String>,
    browser_headers: bool,
}

fn parse_request(head: &str) -> Option<ParsedRequest> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let method = first.next()?.to_owned();
    let path = first.next()?.to_owned();
    let version = first.next()?;
    if !matches!(version, "HTTP/1.1" | "HTTP/1.0") || first.next().is_some() {
        return None;
    }
    let (mut host, mut range, mut if_range, mut browser_headers) = (None, None, None, false);
    for line in lines {
        if line.is_empty() {
            break;
        }
        let (k, v) = line.split_once(':')?;
        let kl = k.to_ascii_lowercase();
        let v = v.trim();
        match kl.as_str() {
            "host" => host = Some(v.to_owned()),
            "range" => range = Some(v.to_owned()),
            "if-range" => if_range = Some(v.to_owned()),
            "origin" => browser_headers = true,
            _ if kl.starts_with("sec-fetch-") => browser_headers = true,
            _ => {}
        }
    }
    Some(ParsedRequest { method, path, host, range, if_range, browser_headers })
}

fn host_ok(host: Option<&str>, port: u16) -> bool {
    host.is_some_and(|h| h.eq_ignore_ascii_case(&format!("127.0.0.1:{port}")) || h.eq_ignore_ascii_case(&format!("localhost:{port}")))
}

#[derive(Debug, PartialEq, Eq)]
enum ParsedRoute<'a> {
    Root(&'a str),
    Child { session_token: &'a str, child_token: &'a str },
}

fn parse_route(path: &str) -> Option<ParsedRoute<'_>> {
    let path_only = path.split(['?', '#']).next()?;
    let rest = path_only.strip_prefix("/s/")?;
    let mut segs = rest.split('/');
    let session_token = segs.next()?;
    if !is_token(session_token) {
        return None;
    }
    match segs.next() {
        Some("r") => {
            let child_token = segs.next()?;
            is_token(child_token).then_some(ParsedRoute::Child { session_token, child_token })
        }
        _ => Some(ParsedRoute::Root(session_token)),
    }
}

fn safe_name(path: &str) -> String {
    let leaf = path.rsplit(['/', '\\']).next().unwrap_or("stream");
    let cleaned: String = leaf.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') { c } else { '_' }).collect();
    if cleaned.is_empty() || cleaned == "." || cleaned == ".." { "stream".into() } else { cleaned.chars().take(80).collect() }
}

fn same_origin(a: &Url, b: &Url) -> bool {
    a.scheme() == b.scheme() && a.host_str() == b.host_str() && a.port_or_known_default() == b.port_or_known_default()
}

fn headers_for_child(parent_url: &Url, child_url: &Url, parent_headers: &HeaderMap) -> Vec<(String, String)> {
    let crossed = !same_origin(parent_url, child_url);
    parent_headers
        .iter()
        .filter_map(|(k, v)| {
            if crossed && matches!(*k, AUTHORIZATION | COOKIE | ORIGIN | PROXY_AUTHORIZATION | WWW_AUTHENTICATE) {
                return None;
            }
            if *k == reqwest::header::RANGE || *k == reqwest::header::IF_RANGE {
                return None;
            }
            let name = k.as_str();
            let val = v.to_str().ok()?;
            crate::validate_header(name, val).ok()
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ManifestKind {
    None,
    Hls,
    Dash,
}

fn is_hls_hint(url: &Url, content_type: Option<&str>) -> bool {
    if let Some(ct) = content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("mpegurl") {
            return true;
        }
    }
    let path = url.path().to_ascii_lowercase();
    path.ends_with(".m3u8") || path.ends_with(".m3u")
}

fn is_dash_hint(url: &Url, content_type: Option<&str>) -> bool {
    if let Some(ct) = content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("dash+xml") {
            return true;
        }
    }
    url.path().to_ascii_lowercase().ends_with(".mpd")
}

fn strip_bom_and_ws(buf: &[u8]) -> &[u8] {
    let mut s = buf.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(buf);
    while let Some((&b, rest)) = s.split_first() {
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            s = rest;
        } else {
            break;
        }
    }
    s
}

/// Returns `true` if `slice` contains an `<MPD` (or namespaced `<...:MPD`) opening tag.
fn contains_mpd_tag(slice: &[u8]) -> bool {
    let mut i = 0;
    while i < slice.len() {
        if slice[i] == b'<' {
            let mut j = i + 1;
            // Allow optional XML namespace prefix (e.g. `<mpd:MPD ...>`).
            let mut tag_start = j;
            while j < slice.len() && (slice[j].is_ascii_alphanumeric() || matches!(slice[j], b'_' | b'-' | b'.')) {
                j += 1;
            }
            if j < slice.len() && slice[j] == b':' {
                tag_start = j + 1;
            }
            if let Some(tag) = slice.get(tag_start..tag_start + 3)
                && tag.eq_ignore_ascii_case(b"mpd")
            {
                let after = slice.get(tag_start + 3).copied();
                if matches!(after, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

/// Sniff `#EXTM3U` (HLS) or `<MPD` (DASH, including after `<?xml ...?>` / comments) from leading bytes.
fn sniff_manifest(buf: &[u8]) -> ManifestKind {
    let s = strip_bom_and_ws(buf);
    if s.get(..7).is_some_and(|p| p.eq_ignore_ascii_case(b"#extm3u")) {
        return ManifestKind::Hls;
    }
    if s.starts_with(b"<") && contains_mpd_tag(s) {
        return ManifestKind::Dash;
    }
    ManifestKind::None
}

/// Whether `buf` could still turn into an `#EXTM3U` or `<MPD` manifest once more leading bytes arrive.
/// Returns `false` immediately on the first chunk for binary media (MP4/MKV/TS) and non-manifest text.
fn could_still_be_manifest(buf: &[u8]) -> bool {
    if buf.len() >= MANIFEST_SNIFF_BYTES {
        return false;
    }
    if buf == [0xEF] || buf == [0xEF, 0xBB] {
        return true;
    }
    let s = strip_bom_and_ws(buf);
    if s.is_empty() {
        return true;
    }
    if s.len() < 7 && b"#extm3u"[..s.len()].eq_ignore_ascii_case(s) {
        return true;
    }
    if s.starts_with(b"<") {
        // Could be `<MPD...`, `<?xml ...?>\n<MPD...`, or `<!-- ... -->\n<MPD...`.
        if s.len() < 5
            && (b"<?xml"[..s.len()].eq_ignore_ascii_case(s)
                || b"<mpd"[..s.len().min(4)].eq_ignore_ascii_case(&s[..s.len().min(4)])
                || b"<!--"[..s.len().min(4)].eq_ignore_ascii_case(&s[..s.len().min(4)]))
        {
            return true;
        }
        if s.get(..5).is_some_and(|p| p.eq_ignore_ascii_case(b"<?xml"))
            || s.get(..4).is_some_and(|p| p == b"<!--")
            || s.get(..4).is_some_and(|p| p.eq_ignore_ascii_case(b"<mpd"))
        {
            return true;
        }
    }
    false
}

fn strip_prefix_ignore_ascii_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix).then(|| &s[prefix.len()..])
}

/// Rewrite an HLS playlist body so every variant playlist, segment, `#EXT-X-KEY` URI,
/// `#EXT-X-MAP` URI, `#EXT-X-PREFETCH:` URI, and other tag `URI="..."` attribute points to a scoped loopback capability URL.
pub fn rewrite_hls_playlist(body: &str, base_url: &Url, mut rewrite_uri: impl FnMut(&str, &Url) -> String) -> String {
    let mut out = String::with_capacity(body.len() + 256);
    for raw_line in body.lines() {
        let line = raw_line.trim_end_matches('\r');
        let trimmed = line.trim();
        if trimmed.is_empty() {
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            if let Some(prefetch_uri) = strip_prefix_ignore_ascii_case(trimmed, "#EXT-X-PREFETCH:") {
                out.push_str("#EXT-X-PREFETCH:");
                out.push_str(&rewrite_uri(prefetch_uri.trim(), base_url));
            } else if trimmed.contains("URI=\"") {
                out.push_str(&rewrite_tag_uris(line, base_url, &mut rewrite_uri));
            } else {
                out.push_str(line);
            }
            out.push('\n');
        } else {
            out.push_str(&rewrite_uri(trimmed, base_url));
            out.push('\n');
        }
    }
    out
}

fn rewrite_tag_uris(line: &str, base_url: &Url, rewrite_uri: &mut impl FnMut(&str, &Url) -> String) -> String {
    let mut result = String::with_capacity(line.len() + 64);
    let mut rest = line;
    while let Some(pos) = rest.find("URI=\"") {
        let after_marker = pos + 5;
        result.push_str(&rest[..after_marker]);
        let tail = &rest[after_marker..];
        let Some(end_quote) = tail.find('"') else {
            result.push_str(tail);
            return result;
        };
        let raw_uri = &tail[..end_quote];
        result.push_str(&rewrite_uri(raw_uri, base_url));
        result.push('"');
        rest = &tail[end_quote + 1..];
    }
    result.push_str(rest);
    result
}

fn map_child_uri(
    shared: &Shared,
    session: &SessionState,
    base_url: &Url,
    parent_headers: &HeaderMap,
    raw_uri: &str,
) -> Result<String, SecurityError> {
    let resolved = match base_url.join(raw_uri.trim()) {
        Ok(u) => u,
        Err(_) => return shared.register_child(session, None, ResourceTarget::Blocked("invalid URI in playlist"), "blocked"),
    };
    if !matches!(resolved.scheme(), "http" | "https") {
        return shared.register_child(session, None, ResourceTarget::Blocked("URI scheme not allowed"), "blocked");
    }
    if !resolved.username().is_empty() || resolved.password().is_some() {
        return shared.register_child(session, None, ResourceTarget::Blocked("credentials in URI not allowed"), "blocked");
    }
    let headers = headers_for_child(base_url, &resolved, parent_headers);
    let leaf = safe_name(resolved.path());
    let key = resolved.as_str().to_owned();
    shared.register_child(session, Some(key), ResourceTarget::Upstream(UpstreamTarget { url: resolved, headers }), &leaf)
}

async fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (sock, peer) = match listener.accept().await {
            Ok(c) => c,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        if !peer.ip().is_loopback() {
            continue;
        }
        let Ok(permit) = permits.clone().try_acquire_owned() else {
            tokio::spawn(async move {
                let mut sock = sock;
                let busy = b"HTTP/1.1 503 Service Unavailable\r\nRetry-After: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                let _ = tokio::time::timeout(Duration::from_secs(2), sock.write_all(busy)).await;
            });
            continue;
        };
        let shared = shared.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = tokio::time::timeout(Duration::from_secs(12 * 3600), serve(shared, sock)).await;
        });
    }
}

async fn read_head(sock: &mut TcpStream) -> std::io::Result<Option<String>> {
    async fn inner(sock: &mut TcpStream) -> std::io::Result<Option<String>> {
        let mut buf: Vec<u8> = Vec::with_capacity(1024);
        let mut chunk = [0u8; 1024];
        loop {
            let n = sock.read(&mut chunk).await?;
            if n == 0 {
                return Ok(None);
            }
            buf.extend_from_slice(&chunk[..n]);
            if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                buf.truncate(i + 4);
                return Ok(Some(String::from_utf8_lossy(&buf).into_owned()));
            }
            if buf.len() > MAX_HEAD {
                return Ok(None);
            }
        }
    }
    tokio::time::timeout(Duration::from_secs(10), inner(sock)).await.unwrap_or(Ok(None))
}

async fn reply(sock: &mut TcpStream, status: &str, extra: &str) -> std::io::Result<()> {
    let head = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n{extra}Connection: close\r\n\r\n");
    sock.write_all(head.as_bytes()).await
}

async fn serve(shared: Arc<Shared>, mut sock: TcpStream) -> std::io::Result<()> {
    let Some(head) = read_head(&mut sock).await? else {
        return reply(&mut sock, "400 Bad Request", "").await;
    };
    let Some(req) = parse_request(&head) else {
        return reply(&mut sock, "400 Bad Request", "").await;
    };
    if req.method != "GET" && req.method != "HEAD" {
        return reply(&mut sock, "405 Method Not Allowed", "Allow: GET, HEAD\r\n").await;
    }
    if req.browser_headers || !host_ok(req.host.as_deref(), shared.port) {
        return reply(&mut sock, "403 Forbidden", "").await;
    }
    let Some(route) = parse_route(&req.path) else {
        return reply(&mut sock, "404 Not Found", "").await;
    };
    let found = {
        let sessions = shared.sessions.lock().unwrap_or_else(|e| e.into_inner());
        match route {
            ParsedRoute::Root(tok) => sessions.get(tok).cloned().map(|s| {
                let target = ResourceTarget::Upstream(s.root.clone());
                (s, target)
            }),
            ParsedRoute::Child { session_token, child_token } => sessions.get(session_token).cloned().and_then(|s| {
                let target = s.resources.lock().unwrap_or_else(|e| e.into_inner()).by_token.get(child_token).cloned()?;
                Some((s, target))
            }),
        }
    };
    let Some((session, target)) = found else {
        return reply(&mut sock, "404 Not Found", "").await;
    };
    let upstream = match target {
        ResourceTarget::Upstream(u) => u,
        ResourceTarget::Blocked(reason) => {
            tracing::debug!(reason, "stream proxy blocked rewritten HLS URI");
            return reply(&mut sock, "403 Forbidden", "").await;
        }
    };

    let upstream_method = if req.method == "HEAD" { reqwest::Method::HEAD } else { reqwest::Method::GET };
    let (final_url, resp, sent_headers) = match shared
        .http
        .open_stream_raw(upstream_method, upstream.url.as_str(), &upstream.headers, req.range.as_deref(), req.if_range.as_deref())
        .await
    {
        Ok(r) => r,
        Err(
            SecurityError::DestinationBlocked { .. }
            | SecurityError::HostBlocked(_)
            | SecurityError::SchemeNotAllowed(_)
            | SecurityError::CredentialsInUrl,
        ) => {
            return reply(&mut sock, "403 Forbidden", "").await;
        }
        Err(SecurityError::Timeout { .. }) => {
            return reply(&mut sock, "504 Gateway Timeout", "").await;
        }
        Err(e) => {
            tracing::debug!(error = %e, "stream proxy upstream request failed");
            return reply(&mut sock, "502 Bad Gateway", "").await;
        }
    };

    let status = resp.status();
    let content_type = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let content_length = resp.content_length();
    let relay_head = build_relay_head(status, resp.headers());

    // Fail closed on DASH manifests so raw upstream MPD XML never reaches libmpv/ExoPlayer unproxied.
    if status.is_success() && is_dash_hint(&final_url, content_type.as_deref()) {
        tracing::warn!("stream proxy blocked unproxied DASH manifest by URL/Content-Type");
        return reply(&mut sock, "403 Forbidden", "").await;
    }

    if req.method == "HEAD" {
        if status.is_success() && is_hls_hint(&final_url, content_type.as_deref()) {
            let head =
                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n";
            return sock.write_all(head.as_bytes()).await;
        }
        return sock.write_all(relay_head.as_bytes()).await;
    }

    let mut open = session.open.subscribe();
    let mut stream = resp.bytes_stream();
    let mut prefix: Vec<u8> = Vec::new();
    let mut eof = false;

    // For 2xx responses, sniff the leading bytes so playlists disguised with generic Content-Type or
    // extensionless URLs are still caught (HLS rewritten; DASH blocked), without delaying binary media.
    if status.is_success() {
        let hls_hint = is_hls_hint(&final_url, content_type.as_deref());
        let mut sniffed = ManifestKind::None;
        if hls_hint && content_length.is_some_and(|n| n > MAX_HLS_PLAYLIST_BYTES as u64) {
            return reply(&mut sock, "502 Bad Gateway", "").await;
        }
        while !eof {
            tokio::select! {
                _ = open.changed() => return Ok(()),
                item = stream.next() => match item {
                    Some(Ok(chunk)) => {
                        let n = chunk.len() as u64;
                        session.bytes_transferred.fetch_add(n, Ordering::Relaxed);
                        session.rate.lock().unwrap_or_else(|e| e.into_inner()).record(Instant::now(), n);
                        prefix.extend_from_slice(&chunk);
                        sniffed = sniff_manifest(&prefix);
                        if sniffed != ManifestKind::None || !could_still_be_manifest(&prefix) {
                            break;
                        }
                        if hls_hint && prefix.len() > MAX_HLS_PLAYLIST_BYTES {
                            return reply(&mut sock, "502 Bad Gateway", "").await;
                        }
                    }
                    Some(Err(_)) => return reply(&mut sock, "502 Bad Gateway", "").await,
                    None => {
                        eof = true;
                        sniffed = sniff_manifest(&prefix);
                        break;
                    }
                }
            }
        }

        if sniffed == ManifestKind::Dash {
            tracing::warn!("stream proxy blocked unproxied DASH manifest by magic bytes");
            return reply(&mut sock, "403 Forbidden", "").await;
        }

        if sniffed == ManifestKind::Hls {
            if content_length.is_some_and(|n| n > MAX_HLS_PLAYLIST_BYTES as u64) || prefix.len() > MAX_HLS_PLAYLIST_BYTES {
                return reply(&mut sock, "502 Bad Gateway", "").await;
            }
            if !eof {
                loop {
                    tokio::select! {
                        _ = open.changed() => return Ok(()),
                        item = stream.next() => match item {
                            Some(Ok(chunk)) => {
                                if chunk.len() > MAX_HLS_PLAYLIST_BYTES.saturating_sub(prefix.len()) {
                                    return reply(&mut sock, "502 Bad Gateway", "").await;
                                }
                                let n = chunk.len() as u64;
                                session.bytes_transferred.fetch_add(n, Ordering::Relaxed);
                                session.rate.lock().unwrap_or_else(|e| e.into_inner()).record(Instant::now(), n);
                                prefix.extend_from_slice(&chunk);
                            }
                            Some(Err(_)) => return reply(&mut sock, "502 Bad Gateway", "").await,
                            None => break,
                        }
                    }
                }
            }
            let text = String::from_utf8_lossy(&prefix);
            let mut rewrite_err: Option<SecurityError> = None;
            let rewritten = rewrite_hls_playlist(&text, &final_url, |uri, base| {
                if rewrite_err.is_some() {
                    return String::new();
                }
                match map_child_uri(&shared, &session, base, &sent_headers, uri) {
                    Ok(u) => u,
                    Err(e) => {
                        rewrite_err = Some(e);
                        String::new()
                    }
                }
            });
            if let Some(err) = rewrite_err {
                tracing::error!(error = %err, "stream proxy failed to mint child capability token");
                return reply(&mut sock, "500 Internal Server Error", "").await;
            }
            let body = rewritten.into_bytes();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
                body.len()
            );
            sock.write_all(head.as_bytes()).await?;
            sock.write_all(&body).await?;
            return Ok(());
        }
    }

    // Standard media stream relay (preserving status code, Content-Range, Content-Length, Content-Type, Accept-Ranges, ETag).
    sock.write_all(relay_head.as_bytes()).await?;
    if !prefix.is_empty() && sock.write_all(&prefix).await.is_err() {
        return Ok(());
    }
    if eof {
        return Ok(());
    }

    let (mut from_player, mut to_player) = sock.split();
    loop {
        tokio::select! {
            item = stream.next() => match item {
                Some(Ok(chunk)) => {
                    if to_player.write_all(&chunk).await.is_err() {
                        break;
                    }
                    let n = chunk.len() as u64;
                    session.bytes_transferred.fetch_add(n, Ordering::Relaxed);
                    session.rate.lock().unwrap_or_else(|e| e.into_inner()).record(Instant::now(), n);
                }
                Some(Err(_)) | None => break,
            },
            _ = hung_up(&mut from_player) => break,
            _ = open.changed() => break,
        }
    }
    Ok(())
}

fn build_relay_head(status: reqwest::StatusCode, headers: &HeaderMap) -> String {
    let reason = status.canonical_reason().unwrap_or("OK");
    let mut head = format!("HTTP/1.1 {} {reason}\r\n", status.as_u16());
    for hdr in [
        reqwest::header::CONTENT_TYPE,
        reqwest::header::CONTENT_LENGTH,
        reqwest::header::CONTENT_RANGE,
        reqwest::header::ACCEPT_RANGES,
        reqwest::header::ETAG,
    ] {
        if let Some(val) = headers.get(&hdr).and_then(|v| v.to_str().ok())
            && !val.bytes().any(|b| b == b'\r' || b == b'\n' || b == 0)
        {
            head.push_str(&format!("{}: {val}\r\n", hdr.as_str()));
        }
    }
    head.push_str("Cache-Control: no-store\r\nConnection: close\r\n\r\n");
    head
}

async fn hung_up(from: &mut (impl AsyncRead + Unpin)) {
    let mut ignored = [0u8; 256];
    while matches!(from.read(&mut ignored).await, Ok(n) if n > 0) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NetworkPolicy;

    fn test_client(approved: &[&str]) -> SafeHttpClient {
        SafeHttpClient::new(NetworkPolicy::from_strings(approved).0.shared())
    }

    async fn start_upstream(handler: impl Fn(String) -> String + Send + Sync + 'static) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let handler = Arc::new(handler);
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = listener.accept().await else { break };
                let h = handler.clone();
                tokio::spawn(async move {
                    let mut buf = [0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                    let resp = h(req);
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });
        port
    }

    async fn raw_get(port: u16, request: &str) -> (String, Vec<u8>) {
        let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        s.write_all(request.as_bytes()).await.unwrap();
        let mut data = Vec::new();
        s.read_to_end(&mut data).await.unwrap();
        let split = data.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(data.len());
        let head = String::from_utf8_lossy(&data[..split]).into_owned();
        let body = if split + 4 <= data.len() { data[split + 4..].to_vec() } else { Vec::new() };
        (head, body)
    }

    #[tokio::test]
    async fn enforces_capability_tokens_and_rejects_browser_headers_and_bad_hosts() {
        let upstream =
            start_upstream(|_| "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndata".into())
                .await;
        let proxy = StreamProxy::start(test_client(&[&format!("127.0.0.1:{upstream}")])).await.unwrap();
        let session = proxy.register(Url::parse(&format!("http://127.0.0.1:{upstream}/video.mp4")).unwrap(), vec![]).unwrap();
        let path = Url::parse(&session.url).unwrap().path().to_owned();
        let p = proxy.port();

        // Missing/wrong token -> 404.
        let (head, _) = raw_get(p, &format!("GET /s/not-a-valid-token/video.mp4 HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 404"), "{head}");

        // Origin header -> 403.
        let (head, _) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nOrigin: http://evil.example\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 403"), "{head}");

        // Sec-Fetch-* header -> 403.
        let (head, _) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nSec-Fetch-Site: cross-site\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 403"), "{head}");

        // DNS rebinding Host -> 403.
        let (head, _) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: attacker.example:{p}\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 403"), "{head}");

        // Valid request succeeds and meters exact bytes.
        let (head, body) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert_eq!(body, b"data");
        assert_eq!(proxy.session_bytes_transferred(session.id), 4);
        assert!(proxy.session_bytes_per_sec(session.id) > 0);

        // Revocation invalidates the token immediately.
        proxy.revoke(session.id);
        let (head, _) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 404"), "{head}");
        assert_eq!(proxy.session_bytes_transferred(session.id), 0);
    }

    #[tokio::test]
    async fn forwards_range_requests_and_status_codes() {
        let payload = b"0123456789abcdef";
        let upstream = start_upstream(move |req| {
            let lower = req.to_ascii_lowercase();
            if lower.contains("range: bytes=4-7") {
                format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Type: video/mp4\r\nContent-Range: bytes 4-7/16\r\nContent-Length: 4\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n{}",
                    std::str::from_utf8(&payload[4..8]).unwrap()
                )
            } else if lower.contains("range: bytes=999-") {
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */16\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
            } else {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 16\r\nConnection: close\r\n\r\n{}",
                    std::str::from_utf8(payload).unwrap()
                )
            }
        })
        .await;
        let proxy = StreamProxy::start(test_client(&[&format!("127.0.0.1:{upstream}")])).await.unwrap();
        let session = proxy.register(Url::parse(&format!("http://127.0.0.1:{upstream}/movie.mp4")).unwrap(), vec![]).unwrap();
        let path = Url::parse(&session.url).unwrap().path().to_owned();
        let p = proxy.port();

        let (head, body) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nRange: bytes=4-7\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 206"), "{head}");
        assert!(head.to_ascii_lowercase().contains("content-range: bytes 4-7/16"), "{head}");
        assert_eq!(body, b"4567");

        let (head, _) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\nRange: bytes=999-\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 416"), "{head}");
    }

    #[tokio::test]
    async fn rewrites_hls_playlists_and_blocks_ssrf_segments_keys_and_maps() {
        let secret_hits = Arc::new(AtomicU64::new(0));
        let hits = secret_hits.clone();
        let unapproved_private = start_upstream(move |_| {
            hits.fetch_add(1, Ordering::Relaxed);
            "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nSECRET".into()
        })
        .await;
        let playlist = format!(
            "#EXTM3U\n\
             #EXT-X-VERSION:7\n\
             #EXT-X-KEY:METHOD=AES-128,URI=\"http://169.254.169.254/latest/meta-data/\"\n\
             #EXT-X-MAP:URI=\"http://127.0.0.1:{unapproved_private}/init.mp4\"\n\
             #EXTINF:4.0,\n\
             seg0.ts\n\
             #EXTINF:4.0,\n\
             http://192.168.1.1/admin\n\
             #EXT-X-STREAM-INF:BANDWIDTH=800000\n\
             sub/variant.m3u8\n\
             #EXTINF:4.0,\n\
             file:///etc/passwd\n"
        );
        let playlist_clone = playlist.clone();
        let origin = start_upstream(move |req| {
            let line = req.lines().next().unwrap_or("");
            if line.contains("/master.m3u8") {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/vnd.apple.mpegurl\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{playlist_clone}",
                    playlist_clone.len()
                )
            } else if line.contains("/seg0.ts") {
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nContent-Length: 4\r\nConnection: close\r\n\r\nTS00".into()
            } else {
                "HTTP/1.1 302 Found\r\nLocation: http://169.254.169.254/secret\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into()
            }
        })
        .await;

        // Only `origin` is approved; `unapproved_private`, `192.168.1.1`, and metadata are blocked.
        let proxy = StreamProxy::start(test_client(&[&format!("127.0.0.1:{origin}")])).await.unwrap();
        let session = proxy.register(Url::parse(&format!("http://127.0.0.1:{origin}/hls/master.m3u8")).unwrap(), vec![]).unwrap();
        let path = Url::parse(&session.url).unwrap().path().to_owned();
        let p = proxy.port();

        let (head, body) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        let rewritten = String::from_utf8(body).unwrap();
        let prefix = format!("http://127.0.0.1:{p}/s/{}/r/", session.token);

        // No raw external or internal URLs remain anywhere in the playlist.
        for forbidden in ["169.254.169.254", "192.168.1.1", "file://", &format!("127.0.0.1:{unapproved_private}")] {
            assert!(!rewritten.contains(forbidden), "playlist leaked {forbidden}:\n{rewritten}");
        }

        // Collect all rewritten loopback URLs.
        let mut urls = Vec::new();
        for line in rewritten.lines() {
            if let Some(pos) = line.find("URI=\"") {
                let tail = &line[pos + 5..];
                let end = tail.find('"').unwrap();
                urls.push(tail[..end].to_owned());
            } else if !line.trim().is_empty() && !line.starts_with('#') {
                urls.push(line.trim().to_owned());
            }
        }
        assert_eq!(urls.len(), 6, "expected 6 rewritten URIs:\n{rewritten}");
        for u in &urls {
            assert!(u.starts_with(&prefix), "expected scoped loopback URL, got {u}");
        }

        // key (metadata) -> 403
        let key_path = Url::parse(&urls[0]).unwrap().path().to_owned();
        let (h, _) = raw_get(p, &format!("GET {key_path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(h.starts_with("HTTP/1.1 403"), "metadata key must be 403: {h}");

        // map (unapproved loopback) -> 403 and target never touched!
        let map_path = Url::parse(&urls[1]).unwrap().path().to_owned();
        let (h, _) = raw_get(p, &format!("GET {map_path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(h.starts_with("HTTP/1.1 403"), "unapproved map must be 403: {h}");
        assert_eq!(secret_hits.load(Ordering::Relaxed), 0, "blocked target must never be contacted");

        // allowed segment -> 200 and bytes metered
        let seg_path = Url::parse(&urls[2]).unwrap().path().to_owned();
        let (h, b) = raw_get(p, &format!("GET {seg_path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(h.starts_with("HTTP/1.1 200"), "{h}");
        assert_eq!(b, b"TS00");

        // private LAN segment -> 403
        let lan_path = Url::parse(&urls[3]).unwrap().path().to_owned();
        let (h, _) = raw_get(p, &format!("GET {lan_path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(h.starts_with("HTTP/1.1 403"), "LAN segment must be 403: {h}");

        // redirect to metadata -> 403
        let var_path = Url::parse(&urls[4]).unwrap().path().to_owned();
        let (h, _) = raw_get(p, &format!("GET {var_path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(h.starts_with("HTTP/1.1 403"), "redirect to metadata must be 403: {h}");

        // file:// URI -> 403
        let file_path = Url::parse(&urls[5]).unwrap().path().to_owned();
        let (h, _) = raw_get(p, &format!("GET {file_path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(h.starts_with("HTTP/1.1 403"), "file:// URI must be 403: {h}");
    }

    #[tokio::test]
    async fn sniffs_disguised_hls_magic_bytes_and_rewrites_ext_x_prefetch() {
        let playlist = "\u{feff}  \n#EXTM3U\n\
            #EXT-X-VERSION:7\n\
            #EXT-X-PREFETCH-DISCONTINUITY\n\
            #EXT-X-PREFETCH:http://169.254.169.254/latest/meta-data/\n\
            #EXT-X-PREFETCH:seg_prefetch.ts\n\
            #EXTINF:2.0,\n\
            seg0.ts\n";
        let pl = playlist.to_owned();
        let origin = start_upstream(move |req| {
            let line = req.lines().next().unwrap_or("");
            if line.contains("/live/stream") {
                // Disguised as text/plain with no .m3u8 extension.
                format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{pl}", pl.len())
            } else if line.contains("/seg_prefetch.ts") {
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nContent-Length: 4\r\nConnection: close\r\n\r\nPREF".into()
            } else {
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\nContent-Length: 4\r\nConnection: close\r\n\r\nSEG0".into()
            }
        })
        .await;

        let proxy = StreamProxy::start(test_client(&[&format!("127.0.0.1:{origin}")])).await.unwrap();
        let session = proxy.register(Url::parse(&format!("http://127.0.0.1:{origin}/live/stream")).unwrap(), vec![]).unwrap();
        let path = Url::parse(&session.url).unwrap().path().to_owned();
        let p = proxy.port();

        let (head, body) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(head.to_ascii_lowercase().contains("mpegurl"), "{head}");
        let rewritten = String::from_utf8(body).unwrap();
        assert!(!rewritten.contains("169.254.169.254"), "prefetch SSRF leaked:\n{rewritten}");
        assert!(rewritten.contains("#EXT-X-PREFETCH-DISCONTINUITY"), "discontinuity tag must stay intact:\n{rewritten}");

        let prefetch_urls: Vec<String> = rewritten.lines().filter_map(|l| l.strip_prefix("#EXT-X-PREFETCH:")).map(str::to_owned).collect();
        assert_eq!(prefetch_urls.len(), 2, "expected 2 rewritten prefetch URIs:\n{rewritten}");

        // First prefetch targets metadata -> 403.
        let meta_path = Url::parse(&prefetch_urls[0]).unwrap().path().to_owned();
        let (h, _) = raw_get(p, &format!("GET {meta_path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(h.starts_with("HTTP/1.1 403"), "metadata prefetch must be 403: {h}");

        // Second prefetch targets same origin -> 200.
        let ok_path = Url::parse(&prefetch_urls[1]).unwrap().path().to_owned();
        let (h, b) = raw_get(p, &format!("GET {ok_path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(h.starts_with("HTTP/1.1 200"), "{h}");
        assert_eq!(b, b"PREF");
    }

    #[tokio::test]
    async fn blocks_dash_mpd_manifests_by_extension_content_type_and_magic_bytes() {
        let mpd_direct = "<MPD xmlns=\"urn:mpeg:dash:schema:mpd:2011\"><BaseURL>http://169.254.169.254/</BaseURL></MPD>";
        let mpd_xml = "\u{feff} <?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- comment -->\n<MPD type=\"static\"></MPD>";
        let (d1, d2) = (mpd_direct.to_owned(), mpd_xml.to_owned());
        let origin = start_upstream(move |req| {
            let line = req.lines().next().unwrap_or("");
            if line.contains("/manifest.mpd") {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/dash+xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{d1}",
                    d1.len()
                )
            } else if line.contains("/disguised-direct") {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{d1}",
                    d1.len()
                )
            } else {
                format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{d2}", d2.len())
            }
        })
        .await;

        let proxy = StreamProxy::start(test_client(&[&format!("127.0.0.1:{origin}")])).await.unwrap();
        let p = proxy.port();
        for suffix in ["/manifest.mpd", "/disguised-direct", "/disguised-xml"] {
            let session = proxy.register(Url::parse(&format!("http://127.0.0.1:{origin}{suffix}")).unwrap(), vec![]).unwrap();
            let path = Url::parse(&session.url).unwrap().path().to_owned();
            let (head, body) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
            assert!(head.starts_with("HTTP/1.1 403"), "{suffix} must fail closed with 403, got: {head}");
            assert!(body.is_empty(), "{suffix} must not leak manifest body");
        }
    }

    #[tokio::test]
    async fn forwards_head_as_upstream_head_and_disables_gzip_for_stream_client() {
        let seen_requests = Arc::new(Mutex::new(Vec::<String>::new()));
        let sink = seen_requests.clone();
        let origin = start_upstream(move |req| {
            sink.lock().unwrap().push(req.clone());
            if req.starts_with("HEAD ") {
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 1024\r\nAccept-Ranges: bytes\r\nConnection: close\r\n\r\n"
                    .into()
            } else {
                "HTTP/1.1 200 OK\r\nContent-Type: video/mp4\r\nContent-Length: 4\r\nConnection: close\r\n\r\nBODY".into()
            }
        })
        .await;

        let proxy = StreamProxy::start(test_client(&[&format!("127.0.0.1:{origin}")])).await.unwrap();
        let session = proxy.register(Url::parse(&format!("http://127.0.0.1:{origin}/clip.mp4")).unwrap(), vec![]).unwrap();
        let path = Url::parse(&session.url).unwrap().path().to_owned();
        let p = proxy.port();

        let (head, body) = raw_get(p, &format!("HEAD {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(head.starts_with("HTTP/1.1 200"), "{head}");
        assert!(body.is_empty());

        let (get_head, get_body) = raw_get(p, &format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{p}\r\n\r\n")).await;
        assert!(get_head.starts_with("HTTP/1.1 200"), "{get_head}");
        assert_eq!(get_body, b"BODY");

        let reqs = seen_requests.lock().unwrap();
        assert!(reqs[0].starts_with("HEAD /clip.mp4"), "expected upstream HEAD, got: {}", reqs[0]);
        assert!(!reqs[0].to_ascii_lowercase().contains("accept-encoding: gzip"), "stream client must not advertise gzip: {}", reqs[0]);
        assert!(reqs[1].starts_with("GET /clip.mp4"), "expected upstream GET, got: {}", reqs[1]);
        assert!(!reqs[1].to_ascii_lowercase().contains("accept-encoding: gzip"), "stream client must not advertise gzip: {}", reqs[1]);
    }
}
