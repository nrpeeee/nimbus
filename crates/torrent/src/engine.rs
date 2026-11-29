use crate::http::{self, BadRange};
use futures::future::BoxFuture;
use librqbit::api::TorrentIdOrHash;
use librqbit::limits::LimitsConfig;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent, Session, SessionOptions};
use nimbus_application::{TorrentBackend, TorrentRequest, TorrentStream};
use std::collections::{HashMap, HashSet};
use std::io::SeekFrom;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Semaphore;

/// How long to wait for peers and the torrent's file list before giving up.
const OPEN_TIMEOUT: Duration = Duration::from_secs(75);
const MAX_CONNECTIONS: usize = 8;

#[derive(Debug, Clone)]
pub struct TorrentConfig {
    /// Where torrent data lives while it plays. Emptied at start-up.
    pub cache_dir: PathBuf,
    /// Upload cap while downloading (bytes per second); `None` is unlimited.
    pub upload_bytes_per_sec: Option<u32>,
    /// Network interface to bind to (for example a VPN adapter), so traffic can't leave any other way.
    pub bind_device: Option<String>,
    /// Use the DHT for peer discovery.
    pub enable_dht: bool,
    /// Persist the DHT routing table between runs. The Android TV build disables
    /// this: librqbit's persistent DHT fails to initialize there, while an
    /// in-memory DHT still provides peer discovery.
    pub dht_persistence: bool,
}

impl TorrentConfig {
    /// 256 KiB/s upload, no interface binding. Override with `NIMBUS_TORRENT_UPLOAD_KBPS`
    /// (0 turns uploading off as far as the protocol allows) and `NIMBUS_TORRENT_BIND`.
    pub fn from_env(cache_dir: PathBuf) -> Self {
        let kbps: u32 = std::env::var("NIMBUS_TORRENT_UPLOAD_KBPS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(256);
        Self {
            cache_dir,
            upload_bytes_per_sec: Some(kbps.saturating_mul(1024).max(1024)),
            bind_device: std::env::var("NIMBUS_TORRENT_BIND").ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty()),
            enable_dht: std::env::var("NIMBUS_TORRENT_DHT").map(|v| v.trim() != "0").unwrap_or(true),
            dht_persistence: std::env::var("NIMBUS_TORRENT_DHT_PERSIST").map(|v| v.trim() != "0").unwrap_or(true),
        }
    }
}

struct Route {
    handle: Arc<ManagedTorrent>,
    file_idx: usize,
    len: u64,
    mime: &'static str,
}

struct Shared {
    port: u16,
    routes: Mutex<HashMap<String, Route>>,
}

pub struct TorrentEngine {
    upload_bps: Option<u32>,
    session: Arc<Session>,
    shared: Arc<Shared>,
    /// The accept loop, stopped when the engine is dropped.
    server_task: tokio::task::AbortHandle,
    /// Bumped by every `open` and `close`; an `open` that finds it changed has been superseded and backs out.
    generation: AtomicU64,
    /// The torrent being played.
    current: tokio::sync::Mutex<Option<Active>>,
    /// Torrents replaced by a newer `open` whose player has not switched over yet. They keep serving until
    /// `finish_switch` (or the next `open`/`close`), so switching quality doesn't cut the picture while the new
    /// torrent is still looking for peers.
    retired: tokio::sync::Mutex<Vec<Active>>,
}

impl Drop for TorrentEngine {
    fn drop(&mut self) {
        self.server_task.abort();
    }
}

struct Active {
    id: usize,
    /// The info hash it was opened with, lowercase.
    hash: String,
    /// The key of its entry in `Shared::routes`.
    token: String,
}

impl TorrentEngine {
    pub async fn start(cfg: TorrentConfig) -> Result<Arc<Self>, String> {
        // Nothing is kept between runs: start from an empty cache.
        let _ = std::fs::remove_dir_all(&cfg.cache_dir);
        std::fs::create_dir_all(&cfg.cache_dir).map_err(|e| format!("can't create the torrent cache: {e}"))?;

        let mut opts = SessionOptions {
            bind_device_name: cfg.bind_device.clone(),
            ratelimits: LimitsConfig { upload_bps: cfg.upload_bytes_per_sec.and_then(NonZeroU32::new), download_bps: None },
            ..Default::default()
        };
        if cfg.enable_dht {
            opts.dht = Some(librqbit::DhtSessionConfig { persistence: cfg.dht_persistence.then(Default::default), ..Default::default() });
        } else {
            opts.dht = None;
        }
        let session = Session::new_with_opts(cfg.cache_dir.clone(), opts).await.map_err(|e| format!("torrent engine: {e}"))?;

        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| format!("torrent server: {e}"))?;
        let port = listener.local_addr().map_err(|e| format!("torrent server: {e}"))?.port();
        let shared = Arc::new(Shared { port, routes: Mutex::new(HashMap::new()) });
        let server_task = tokio::spawn(accept_loop(listener, shared.clone())).abort_handle();
        tracing::info!(port, "torrent streaming ready");
        Ok(Arc::new(Self {
            upload_bps: cfg.upload_bytes_per_sec,
            session,
            shared,
            server_task,
            generation: AtomicU64::new(0),
            current: tokio::sync::Mutex::new(None),
            retired: tokio::sync::Mutex::new(Vec::new()),
        }))
    }

    async fn open_inner(&self, req: TorrentRequest) -> Result<TorrentStream, String> {
        // Hex and base32 spell the same hash; compare and add it in one form.
        let Some(norm_hash) = http::normalize_info_hash(&req.info_hash) else {
            return Err("The add-on gave an invalid torrent hash".into());
        };
        let ticket = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        // Anything still kept from the last switch is done with; what is playing now stays until the new one is ready.
        self.drop_retired().await;
        // Opening the same torrent again (a retry, another episode from a season pack) starts it afresh, as it always has.
        let same_old = {
            let mut cur = self.current.lock().await;
            if cur.as_ref().is_some_and(|a| a.hash == norm_hash) { cur.take() } else { None }
        };
        if let Some(a) = same_old {
            self.remove_route(&a.token);
            self.delete_torrent(a.id).await;
        }
        let magnet = format!("magnet:?xt=urn:btih:{norm_hash}");
        let opts = AddTorrentOptions {
            overwrite: true,
            only_files: req.file_idx.map(|i| vec![i as usize]),
            trackers: (!req.trackers.is_empty()).then(|| req.trackers.clone()),
            // The speed profile: how many peers, and how fast, for this torrent.
            peer_limit: Some(req.profile.peer_limit()),
            ratelimits: LimitsConfig {
                upload_bps: self.upload_bps.and_then(NonZeroU32::new),
                download_bps: req.profile.download_bytes_per_sec().and_then(NonZeroU32::new),
            },
            ..Default::default()
        };
        // For a magnet link, adding waits until the torrent's file list has been found.
        let added = tokio::time::timeout(OPEN_TIMEOUT, self.session.add_torrent(AddTorrent::from_url(magnet), Some(opts)))
            .await
            .map_err(|_| "Couldn't find any peers for this torrent".to_owned())?
            .map_err(|e| format!("Couldn't open the torrent: {e}"))?;
        // Only a torrent this call added is this call's to delete; an already-managed one belongs to another open.
        let (id, handle, ours) = match added {
            AddTorrentResponse::Added(id, h) => (id, h, true),
            AddTorrentResponse::AlreadyManaged(id, h) => (id, h, false),
            AddTorrentResponse::ListOnly(_) => return Err("Couldn't open the torrent".into()),
        };
        if self.generation.load(Ordering::SeqCst) != ticket {
            if ours {
                self.delete_torrent(id).await;
            }
            return Err("Torrent open was superseded or closed".into());
        }
        match self.start_stream(&handle, &req).await {
            Ok((stream, token)) => {
                // Checked under the lock `close` and the next `open` also take, so only one of them wins.
                let mut cur = self.current.lock().await;
                if self.generation.load(Ordering::SeqCst) != ticket {
                    drop(cur);
                    self.remove_route(&token);
                    if ours {
                        self.delete_torrent(id).await;
                    }
                    return Err("Torrent open was superseded or closed".into());
                }
                let old = cur.replace(Active { id, hash: norm_hash, token });
                drop(cur);
                if let Some(old) = old {
                    if old.id == id {
                        self.remove_route(&old.token);
                    } else {
                        self.retired.lock().await.push(old);
                    }
                }
                Ok(stream)
            }
            Err(e) => {
                // Only the torrent this call started is cleaned up; what was playing goes on.
                if ours {
                    self.delete_torrent(id).await;
                }
                Err(e)
            }
        }
    }

    /// Wait for the torrent to be ready and publish the file to play. Returns the address and its route key.
    async fn start_stream(&self, handle: &Arc<ManagedTorrent>, req: &TorrentRequest) -> Result<(TorrentStream, String), String> {
        tokio::time::timeout(OPEN_TIMEOUT, handle.wait_until_initialized())
            .await
            .map_err(|_| "The torrent took too long to start".to_owned())?
            .map_err(|e| format!("Couldn't start the torrent: {e}"))?;

        let files: Vec<(u64, String)> = handle
            .with_metadata(|m| m.file_infos.iter().map(|f| (f.len, f.relative_filename.to_string_lossy().into_owned())).collect())
            .map_err(|e| format!("Couldn't read the torrent's files: {e}"))?;
        let idx = match req.file_idx {
            Some(i) if (i as usize) < files.len() => i as usize,
            Some(_) => return Err("The add-on pointed at a file that isn't in this torrent".into()),
            None => http::pick_main_file(&files).ok_or_else(|| "This torrent has no files".to_owned())?,
        };
        let (len, name) = files[idx].clone();
        if len == 0 {
            return Err("This torrent file is empty".into());
        }
        if files.len() > 1 {
            // Narrow the fetch to the one file being watched, also when reusing a torrent that was already managed.
            self.session
                .update_only_files(handle, &HashSet::from([idx]))
                .await
                .map_err(|e| format!("Couldn't select the video file: {e}"))?;
        }

        let token = uuid::Uuid::new_v4().simple().to_string();
        let leaf = http::safe_name(&name);
        let mime = http::mime_for(&leaf);
        if let Ok(mut routes) = self.shared.routes.lock() {
            routes.insert(token.clone(), Route { handle: handle.clone(), file_idx: idx, len, mime });
        }
        let stream = TorrentStream { url: format!("http://127.0.0.1:{}/t/{token}/{leaf}", self.shared.port), title: handle.name() };
        Ok((stream, token))
    }

    fn remove_route(&self, token: &str) {
        if let Ok(mut routes) = self.shared.routes.lock() {
            routes.remove(token);
        }
    }

    async fn delete_torrent(&self, id: usize) {
        if let Err(e) = self.session.delete(TorrentIdOrHash::Id(id), true).await {
            tracing::warn!("couldn't remove torrent data: {e}");
        }
    }

    /// Stop serving and delete the torrents a newer `open` replaced.
    async fn drop_retired(&self) {
        let old: Vec<Active> = std::mem::take(&mut *self.retired.lock().await);
        for a in old {
            self.remove_route(&a.token);
            self.delete_torrent(a.id).await;
        }
    }

    async fn close_inner(&self) {
        // Any `open` still in flight is now stale.
        self.generation.fetch_add(1, Ordering::SeqCst);
        if let Ok(mut routes) = self.shared.routes.lock() {
            routes.clear();
        }
        let current = self.current.lock().await.take();
        let retired = std::mem::take(&mut *self.retired.lock().await);
        for id in current.into_iter().chain(retired).map(|a| a.id) {
            self.delete_torrent(id).await;
        }
    }
}

impl TorrentBackend for TorrentEngine {
    fn open<'a>(&'a self, request: TorrentRequest) -> BoxFuture<'a, Result<TorrentStream, String>> {
        Box::pin(async move { self.open_inner(request).await })
    }

    fn finish_switch<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(self.drop_retired())
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(self.close_inner())
    }
}

// ───────────────────────────── the loopback server ─────────────────────────────

async fn accept_loop(listener: TcpListener, shared: Arc<Shared>) {
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (sock, peer) = match listener.accept().await {
            Ok(c) => c,
            Err(_) => {
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        // Bound to loopback already; this is a second lock on the same door.
        if !peer.ip().is_loopback() {
            continue;
        }
        let Ok(permit) = permits.clone().try_acquire_owned() else {
            // Every slot is busy: say so instead of just closing the connection.
            tokio::spawn(async move {
                let mut sock = sock;
                let busy = b"HTTP/1.1 503 Service Unavailable\r\nretry-after: 1\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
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
            if buf.len() > http::MAX_HEAD {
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
    let Some(head) = read_head(&mut sock).await? else { return reply(&mut sock, "400 Bad Request", "").await };
    let Some(req) = http::parse_request(&head) else { return reply(&mut sock, "400 Bad Request", "").await };
    if req.method != "GET" && req.method != "HEAD" {
        return reply(&mut sock, "405 Method Not Allowed", "Allow: GET, HEAD\r\n").await;
    }
    if req.browser_headers || !http::host_ok(req.host.as_deref(), shared.port) {
        return reply(&mut sock, "403 Forbidden", "").await;
    }
    let route = http::route_token(&req.path)
        .and_then(|t| shared.routes.lock().ok().and_then(|r| r.get(t).map(|r| (r.handle.clone(), r.file_idx, r.len, r.mime))));
    let Some((handle, idx, len, mime)) = route else { return reply(&mut sock, "404 Not Found", "").await };

    let (start, end, partial) = match http::resolve_range(req.range.as_deref(), len) {
        Ok(r) => r,
        Err(BadRange) => return reply(&mut sock, "416 Range Not Satisfiable", &format!("Content-Range: bytes */{len}\r\n")).await,
    };
    let body_len = end - start + 1;
    let status = if partial { "206 Partial Content" } else { "200 OK" };
    let content_range = if partial { format!("Content-Range: bytes {start}-{end}/{len}\r\n") } else { String::new() };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {mime}\r\nContent-Length: {body_len}\r\nAccept-Ranges: bytes\r\n{content_range}Cache-Control: no-store\r\nConnection: close\r\n\r\n"
    );
    sock.write_all(head.as_bytes()).await?;
    if req.method == "HEAD" {
        return Ok(());
    }

    let stream = handle.stream(idx).await.map_err(std::io::Error::other)?;
    let mut stream = Box::pin(stream);
    stream.seek(SeekFrom::Start(start)).await?;
    let mut remaining = body_len;
    let mut buf = vec![0u8; 64 * 1024];
    while remaining > 0 {
        let want = remaining.min(buf.len() as u64) as usize;
        let n = stream.read(&mut buf[..want]).await?;
        if n == 0 {
            break;
        }
        sock.write_all(&buf[..n]).await?;
        remaining -= n as u64;
    }
    Ok(())
}
