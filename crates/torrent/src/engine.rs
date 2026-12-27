use crate::disk;
use crate::http::{self, BadRange};
use crate::ring_storage::{self, AdaptiveStorageFactory, RingCore};
use futures::future::BoxFuture;
use librqbit::api::TorrentIdOrHash;
use librqbit::limits::LimitsConfig;
use librqbit::storage::StorageFactoryExt;
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, ManagedTorrent, Session, SessionOptions};
use nimbus_application::{
    AdapterFingerprint, AdapterHealth, SwarmStats, TorrentBackend, TorrentProfile, TorrentRequest, TorrentStream,
    compare_adapter_fingerprint,
};
use std::collections::{HashMap, HashSet};
use std::io::SeekFrom;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Semaphore, watch};

/// How long to wait for peers and the torrent's file list before giving up.
const OPEN_TIMEOUT: Duration = Duration::from_secs(75);
const MAX_CONNECTIONS: usize = 8;
const SUPERSEDED: &str = "Torrent open was superseded or closed";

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
    /// Optional default ring-buffer cache budget in bytes.
    /// `None` = Auto (switches to bounded ring storage up to 1536 MiB when free disk is tight),
    /// `Some(0)` = Full file (never use ring storage), `Some(b)` = bounded ring budget (floored at 512 MiB).
    pub default_cache_budget_bytes: Option<u64>,
}

impl TorrentConfig {
    /// Resolve the effective network adapter binding with precedence:
    /// `NIMBUS_TORRENT_BIND` (non-empty) > saved UI adapter (when enabled) > `None`.
    pub fn resolve_bind_device(env_override: Option<&str>, saved_enabled: bool, saved_adapter: Option<&str>) -> Option<String> {
        if let Some(env) = env_override.map(str::trim).filter(|v| !v.is_empty()) {
            return Some(env.to_owned());
        }
        if saved_enabled {
            return saved_adapter.map(str::trim).filter(|v| !v.is_empty()).map(str::to_owned);
        }
        None
    }

    /// 256 KiB/s upload, no interface binding. Override with `NIMBUS_TORRENT_UPLOAD_KBPS`
    /// (0 turns uploading off as far as the protocol allows), `NIMBUS_TORRENT_BIND`,
    /// and `NIMBUS_TORRENT_CACHE_MB` (0 = full file).
    pub fn from_env(cache_dir: PathBuf) -> Self {
        Self::from_env_with_saved(cache_dir, false, None)
    }

    /// Same as [`Self::from_env`], applying a saved per-device adapter when `NIMBUS_TORRENT_BIND` is unset.
    pub fn from_env_with_saved(cache_dir: PathBuf, saved_enabled: bool, saved_adapter: Option<&str>) -> Self {
        let kbps: u32 = std::env::var("NIMBUS_TORRENT_UPLOAD_KBPS").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(256);
        let default_cache_budget_bytes = std::env::var("NIMBUS_TORRENT_CACHE_MB")
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(|mb| if mb == 0 { 0 } else { mb.saturating_mul(1024 * 1024) });
        let env_bind = std::env::var("NIMBUS_TORRENT_BIND").ok();
        let bind_device = Self::resolve_bind_device(env_bind.as_deref(), saved_enabled, saved_adapter);
        Self {
            cache_dir,
            upload_bytes_per_sec: Some(kbps.saturating_mul(1024).max(1024)),
            bind_device,
            enable_dht: std::env::var("NIMBUS_TORRENT_DHT").map(|v| v.trim() != "0").unwrap_or(true),
            dht_persistence: std::env::var("NIMBUS_TORRENT_DHT_PERSIST").map(|v| v.trim() != "0").unwrap_or(true),
            default_cache_budget_bytes,
        }
    }
}

type ActiveHandle = Arc<Mutex<Option<(String, Arc<ManagedTorrent>)>>>;

struct RouteInner {
    token: String,
    session: Arc<Session>,
    torrent_id: Arc<AtomicUsize>,
    handle: Mutex<Arc<ManagedTorrent>>,
    active_handle: ActiveHandle,
    closed: AtomicBool,
    ring: Option<Arc<RingCore>>,
    factory: Option<AdaptiveStorageFactory>,
    trackers: Vec<String>,
    profile: TorrentProfile,
    upload_bps: Option<u32>,
    refetch_lock: tokio::sync::Mutex<()>,
    file_idx: usize,
    len: u64,
    mime: &'static str,
}

struct Route {
    inner: Arc<RouteInner>,
    /// Dropped with the route, which ends the connections still reading from it immediately.
    open: watch::Sender<()>,
}

struct Shared {
    port: u16,
    routes: Mutex<HashMap<String, Route>>,
}

pub struct TorrentEngine {
    cache_dir: PathBuf,
    upload_bps: Option<u32>,
    bind_device: Option<String>,
    bound_adapter_fingerprint: Option<AdapterFingerprint>,
    /// Set by `halt`: the session is cut off, and nothing more may be opened.
    halted: AtomicBool,
    default_cache_budget_bytes: Option<u64>,
    session: Arc<Session>,
    shared: Arc<Shared>,
    /// The accept loop, stopped when the engine is dropped.
    server_task: tokio::task::AbortHandle,
    /// Bumped by every `open` and `close`; an `open` that finds it changed has been superseded and backs out.
    generation: watch::Sender<u64>,
    /// The torrent being played.
    current: tokio::sync::Mutex<Option<Active>>,
    /// Handle of the currently playing torrent (keyed by route token), readable without blocking on async locks for live swarm telemetry.
    active_handle: ActiveHandle,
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
    id: Arc<AtomicUsize>,
    /// The info hash it was opened with, lowercase.
    hash: String,
    /// The key of its entry in `Shared::routes`.
    token: String,
    /// Shared route state so teardown serializes with in-flight `refetch_route`.
    route: Arc<RouteInner>,
}

/// Peer IP blocklist (P2P plaintext format) blocking non-public IPv4 and IPv6 ranges
/// (unspecified, RFC1918, CGNAT, loopback, link-local / cloud metadata, ULA, IPv4-mapped private,
/// multicast, and reserved). Loaded by `librqbit` v9 via `SessionOptions::blocklist_url` (`file://`),
/// which blocks both incoming and outgoing BitTorrent peer connections.
///
/// Note on trackers: `AppCore` pre-filters tracker URLs through `SafeHttpClient::allowed_trackers()`
/// before `TorrentEngine::open`, but upstream `librqbit` v9's internal HTTP/UDP tracker client does
/// not expose a custom DNS resolver or HTTP redirect hook.
const PEER_BLOCKLIST_IPV4: &str = "\
unspecified:0.0.0.0-0.255.255.255\n\
rfc1918_10:10.0.0.0-10.255.255.255\n\
cgnat:100.64.0.0-100.127.255.255\n\
loopback:127.0.0.0-127.255.255.255\n\
link_local_metadata:169.254.0.0-169.254.255.255\n\
rfc1918_172:172.16.0.0-172.31.255.255\n\
rfc1918_192:192.168.0.0-192.168.255.255\n\
multicast_reserved:224.0.0.0-255.255.255.254\n";

const PEER_BLOCKLIST_IPV6: &str = "\
v6_loopback:::-::1\n\
v6_v4mapped_unspec:::ffff:0.0.0.0-::ffff:0.255.255.255\n\
v6_v4mapped_10:::ffff:10.0.0.0-::ffff:10.255.255.255\n\
v6_v4mapped_cgnat:::ffff:100.64.0.0-::ffff:100.127.255.255\n\
v6_v4mapped_loopback:::ffff:127.0.0.0-::ffff:127.255.255.255\n\
v6_v4mapped_meta:::ffff:169.254.0.0-::ffff:169.254.255.255\n\
v6_v4mapped_172:::ffff:172.16.0.0-::ffff:172.31.255.255\n\
v6_v4mapped_192:::ffff:192.168.0.0-::ffff:192.168.255.255\n\
v6_ula:fc00::-fdff:ffff:ffff:ffff:ffff:ffff:ffff:ffff\n\
v6_link_local:fe80::-febf:ffff:ffff:ffff:ffff:ffff:ffff:ffff\n\
v6_multicast:ff00::-ffff:ffff:ffff:ffff:ffff:ffff:ffff:fffe\n";

fn write_peer_blocklist(cache_dir: &std::path::Path, include_ipv6: bool) -> Result<String, String> {
    let path = cache_dir.join("p2p-blocklist.txt");
    let mut content = String::from(PEER_BLOCKLIST_IPV4);
    if include_ipv6 {
        content.push_str(PEER_BLOCKLIST_IPV6);
    }
    std::fs::write(&path, content).map_err(|e| format!("can't write torrent peer blocklist: {e}"))?;
    let abs = std::fs::canonicalize(&path).unwrap_or(path);
    // On Windows, `std::fs::canonicalize` returns a `\\?\C:\...` verbatim path which `Url::from_file_path`
    // rejects; strip the verbatim prefix cleanly so `file:///C:/...` is always valid.
    #[cfg(windows)]
    let abs = {
        let s = abs.to_string_lossy();
        s.strip_prefix(r"\\?\").map(PathBuf::from).unwrap_or(abs)
    };
    url::Url::from_file_path(&abs).map(|u| u.to_string()).map_err(|()| format!("can't form file:// URL for blocklist {}", abs.display()))
}

/// Ensure UPnP port forwarding is explicitly disabled whenever `bind_device` is configured so
/// `librqbit` never sends SSDP multicast probes to the local router.
fn enforce_bound_listener_options(bind_device: Option<&str>, listen: &mut Option<librqbit::ListenerOptions>) {
    if bind_device.is_some()
        && let Some(l) = listen.as_mut()
    {
        l.enable_upnp_port_forwarding = false;
    }
}

fn build_session_options(cfg: &TorrentConfig, blocklist_url: String) -> SessionOptions {
    let mut opts = SessionOptions {
        bind_device_name: cfg.bind_device.clone(),
        ratelimits: LimitsConfig { upload_bps: cfg.upload_bytes_per_sec.and_then(NonZeroU32::new), download_bps: None },
        // How many disk jobs may run at once (it starts no threads). Every open stream holds one of these for as long
        // as it lives, so the default of 8 would leave none for writing downloaded pieces, and playback would hang.
        runtime_worker_threads: Some(MAX_CONNECTIONS + 8),
        blocklist_url: Some(blocklist_url),
        // Disable LAN peer discovery multicast so private-network hosts are not probed.
        disable_local_service_discovery: true,
        // Outbound-only by default (no listener, no UPnP port forwarding).
        listen: None,
        ..Default::default()
    };
    enforce_bound_listener_options(cfg.bind_device.as_deref(), &mut opts.listen);
    if cfg.enable_dht {
        opts.dht = Some(librqbit::DhtSessionConfig { persistence: cfg.dht_persistence.then(Default::default), ..Default::default() });
    } else {
        opts.dht = None;
    }
    opts
}

/// Only treat errors originating from loading the peer blocklist as eligible for the IPv4-only blocklist retry.
/// Bind-device and socket initialization errors must fail fast so missing/disconnected VPN adapters never retry.
fn is_blocklist_error(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| cause.to_string().to_ascii_lowercase().contains("error reading blocklist"))
}

fn format_session_init_error(bind_device: Option<&str>, err: &anyhow::Error) -> String {
    if let Some(dev) = bind_device {
        let is_bind_err = err.chain().any(|cause| {
            let msg = cause.to_string().to_ascii_lowercase();
            msg.contains("bind device") || msg.contains("binddevice")
        });
        if is_bind_err {
            return format!("VPN adapter '{dev}' is unavailable or disconnected — torrents are blocked until it reconnects ({err:#})");
        }
    }
    format!("torrent engine: {err:#}")
}

/// Filter tracker URLs before handing them to `librqbit`.
///
/// Upstream `librqbit` v9.1.0 binds its `reqwest` HTTP(S) tracker client via `.interface(bd)` on Linux/macOS,
/// but explicitly skips interface binding on Windows (`#[cfg(not(windows))]`). When adapter binding is active
/// on Windows, drop `http://`/`https://` trackers so announces cannot leak outside the pinned VPN interface;
/// `udp://` trackers and DHT remain bound via our vendored `BindDevice` (`IP_UNICAST_IF` / `IPV6_UNICAST_IF`).
fn effective_trackers(trackers: &[String], strip_http_trackers: bool) -> (Vec<String>, usize) {
    if !strip_http_trackers {
        return (trackers.to_vec(), 0);
    }
    let mut kept = Vec::with_capacity(trackers.len());
    let mut skipped = 0usize;
    for tr in trackers {
        let lower = tr.trim().to_ascii_lowercase();
        if lower.starts_with("http://") || lower.starts_with("https://") {
            skipped += 1;
        } else {
            kept.push(tr.clone());
        }
    }
    (kept, skipped)
}

fn is_link_local(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(v4) => v4.is_link_local(),
        std::net::IpAddr::V6(v6) => v6.is_unicast_link_local(),
    }
}

fn adapter_name_matches(candidate: &str, target: &str) -> bool {
    if cfg!(windows) { candidate.eq_ignore_ascii_case(target) } else { candidate == target }
}

fn fingerprint_from_interfaces(name: &str, interfaces: &[network_interface::NetworkInterface]) -> Option<AdapterFingerprint> {
    let target = name.trim();
    if target.is_empty() {
        return None;
    }
    let mut if_indices = Vec::new();
    let mut ips = Vec::new();
    let mut matched = false;
    for nic in interfaces {
        let nic_name = nic.name.trim();
        if !adapter_name_matches(nic_name, target) {
            continue;
        }
        matched = true;
        if nic.index != 0 && !if_indices.contains(&nic.index) {
            if_indices.push(nic.index);
        }
        for addr in &nic.addr {
            let ip = addr.ip();
            if !ip.is_unspecified() && !is_link_local(ip) && !ips.contains(&ip) {
                ips.push(ip);
            }
        }
    }
    if !matched || ips.is_empty() {
        return None;
    }
    if_indices.sort_unstable();
    ips.sort_unstable();
    Some(AdapterFingerprint { if_indices, ips })
}

fn probe_adapter_fingerprint(name: &str) -> Result<Option<AdapterFingerprint>, String> {
    use network_interface::NetworkInterfaceConfig;
    let interfaces = network_interface::NetworkInterface::show().map_err(|e| format!("could not list network interfaces: {e}"))?;
    Ok(fingerprint_from_interfaces(name, &interfaces))
}

impl TorrentEngine {
    pub async fn start(cfg: TorrentConfig) -> Result<Arc<Self>, String> {
        // Nothing is kept between runs: start from an empty cache.
        let _ = std::fs::remove_dir_all(&cfg.cache_dir);
        std::fs::create_dir_all(&cfg.cache_dir).map_err(|e| format!("can't create the torrent cache: {e}"))?;

        let blocklist_url = write_peer_blocklist(&cfg.cache_dir, true)?;
        let session = match Session::new_with_opts(cfg.cache_dir.clone(), build_session_options(&cfg, blocklist_url)).await {
            Ok(s) => s,
            Err(e) if is_blocklist_error(&e) => {
                // Fall back to IPv4-only blocklist only when the upstream blocklist parser rejects an IPv6 range line.
                tracing::warn!(error = %e, "torrent session init with IPv4+IPv6 blocklist failed; retrying with IPv4-only blocklist");
                let v4_url = write_peer_blocklist(&cfg.cache_dir, false)?;
                Session::new_with_opts(cfg.cache_dir.clone(), build_session_options(&cfg, v4_url))
                    .await
                    .map_err(|e| format_session_init_error(cfg.bind_device.as_deref(), &e))?
            }
            Err(e) => return Err(format_session_init_error(cfg.bind_device.as_deref(), &e)),
        };

        let bound_adapter_fingerprint = match cfg.bind_device.as_deref() {
            Some(name) => {
                let name_owned = name.to_owned();
                match tokio::task::spawn_blocking(move || probe_adapter_fingerprint(&name_owned)).await {
                    Ok(Ok(fp)) => fp,
                    Ok(Err(e)) => {
                        tracing::warn!(bind_device = name, error = %e, "could not record bound adapter fingerprint at startup");
                        None
                    }
                    Err(e) => {
                        tracing::warn!(bind_device = name, error = %e, "adapter fingerprint task failed at startup");
                        None
                    }
                }
            }
            None => None,
        };

        let listener = TcpListener::bind(("127.0.0.1", 0)).await.map_err(|e| format!("torrent server: {e}"))?;
        let port = listener.local_addr().map_err(|e| format!("torrent server: {e}"))?.port();
        let shared = Arc::new(Shared { port, routes: Mutex::new(HashMap::new()) });
        let server_task = tokio::spawn(accept_loop(listener, shared.clone())).abort_handle();
        tracing::info!(
            port,
            bind_device = cfg.bind_device.as_deref().unwrap_or("unbound"),
            adapter_if_indices = ?bound_adapter_fingerprint.as_ref().map(|fp| &fp.if_indices),
            "torrent streaming ready"
        );
        Ok(Arc::new(Self {
            cache_dir: cfg.cache_dir,
            upload_bps: cfg.upload_bytes_per_sec,
            bind_device: cfg.bind_device,
            bound_adapter_fingerprint,
            halted: AtomicBool::new(false),
            default_cache_budget_bytes: cfg.default_cache_budget_bytes,
            session,
            shared,
            server_task,
            generation: watch::Sender::new(0),
            current: tokio::sync::Mutex::new(None),
            active_handle: Arc::new(Mutex::new(None)),
            retired: tokio::sync::Mutex::new(Vec::new()),
        }))
    }

    /// Make every `open` still in flight stale, and return the number of the request that did it.
    fn next_ticket(&self) -> u64 {
        let mut ticket = 0;
        self.generation.send_modify(|g| {
            *g += 1;
            ticket = *g;
        });
        ticket
    }

    fn is_stale(&self, ticket: u64) -> bool {
        *self.generation.borrow() != ticket
    }

    /// Fails as soon as the `open` with this ticket is stale.
    async fn superseded<T>(&self, ticket: u64) -> Result<T, String> {
        let mut rx = self.generation.subscribe();
        let _ = rx.wait_for(|g| *g != ticket).await;
        Err(SUPERSEDED.into())
    }

    async fn open_inner(&self, req: TorrentRequest) -> Result<TorrentStream, String> {
        // Hex and base32 spell the same hash; compare and add it in one form.
        let Some(norm_hash) = http::normalize_info_hash(&req.info_hash) else {
            return Err("The add-on gave an invalid torrent hash".into());
        };
        let ticket = self.next_ticket();
        if self.halted.load(Ordering::Acquire) {
            return Err("The torrent engine was stopped".into());
        }
        // Anything still kept from the last switch is done with; what is playing now stays until the new one is ready.
        self.drop_retired().await;
        // Opening the same torrent again (a retry, another episode from a season pack) starts it afresh, as it always has.
        let same_old = {
            let mut cur = self.current.lock().await;
            if cur.as_ref().is_some_and(|a| a.hash == norm_hash) {
                *self.active_handle.lock().unwrap_or_else(|e| e.into_inner()) = None;
                cur.take()
            } else {
                None
            }
        };
        if let Some(a) = same_old {
            self.teardown_active(a).await;
        }
        let deadline = tokio::time::Instant::now() + req.open_timeout.unwrap_or(OPEN_TIMEOUT);
        let strip_http = cfg!(windows) && self.bind_device.is_some();
        let (safe_trackers, skipped_http) = effective_trackers(&req.trackers, strip_http);
        if skipped_http > 0 {
            tracing::info!(
                skipped_http,
                kept = safe_trackers.len(),
                bind_device = self.bind_device.as_deref().unwrap_or(""),
                "skipped HTTP/HTTPS tracker(s) while VPN adapter binding is active on Windows (librqbit reqwest does not bind Windows interfaces); using bound UDP trackers and DHT"
            );
        }
        let mut effective_req = req;
        effective_req.trackers = safe_trackers;
        // `librqbit` v9 reads magnet trackers from `&tr=` query pairs (not `AddTorrentOptions::trackers`).
        let mut magnet_url = url::Url::parse(&format!("magnet:?xt=urn:btih:{norm_hash}")).expect("valid magnet URI");
        for tr in &effective_req.trackers {
            magnet_url.query_pairs_mut().append_pair("tr", tr);
        }
        let magnet: String = magnet_url.into();
        let effective_budget = effective_req.cache_budget_bytes.or(self.default_cache_budget_bytes);
        let storage_factory = AdaptiveStorageFactory::new(
            self.cache_dir.clone(),
            norm_hash.clone(),
            effective_req.file_idx.map(|i| i as usize),
            effective_budget,
        );
        let opts = AddTorrentOptions {
            overwrite: true,
            only_files: effective_req.file_idx.map(|i| vec![i as usize]),
            trackers: (!effective_req.trackers.is_empty()).then(|| effective_req.trackers.clone()),
            // The speed profile: how many peers, and how fast, for this torrent.
            peer_limit: Some(effective_req.profile.peer_limit()),
            ratelimits: LimitsConfig {
                upload_bps: self.upload_bps.and_then(NonZeroU32::new),
                download_bps: effective_req.profile.download_bytes_per_sec().and_then(NonZeroU32::new),
            },
            storage_factory: Some(storage_factory.clone().boxed()),
            ..Default::default()
        };
        // For a magnet link, adding waits until the torrent's file list has been found.
        // Dropping that wait leaves nothing behind: without session persistence, librqbit registers a torrent and
        // returns it in one step.
        let added = tokio::select! {
            biased;
            stale = self.superseded(ticket) => return stale,
            r = tokio::time::timeout_at(deadline, self.session.add_torrent(AddTorrent::from_url(magnet), Some(opts))) => r
                .map_err(|_| "Couldn't find any peers for this torrent".to_owned())?
                .map_err(|e| format!("Couldn't open the torrent: {e}"))?,
        };
        // Only a torrent this call added is this call's to delete; an already-managed one belongs to another open.
        let (id, handle, ours) = match added {
            AddTorrentResponse::Added(id, h) => (id, h, true),
            AddTorrentResponse::AlreadyManaged(id, h) => (id, h, false),
            AddTorrentResponse::ListOnly(_) => return Err("Couldn't open the torrent".into()),
        };
        let id_cell = Arc::new(AtomicUsize::new(id));
        // (`start_stream` publishes its route as its last act, so one dropped part-way hasn't published any.)
        let started = tokio::select! {
            biased;
            stale = self.superseded(ticket) => stale,
            r = self.start_stream(&handle, id_cell.clone(), Some(storage_factory), &effective_req, deadline) => r,
        };
        match started {
            Ok((stream, token, route)) => {
                // Checked under the lock `close` and the next `open` also take, so only one of them wins.
                let mut cur = self.current.lock().await;
                if self.is_stale(ticket) {
                    drop(cur);
                    self.remove_route(&token);
                    route.closed.store(true, Ordering::Release);
                    let _guard = route.refetch_lock.lock().await;
                    let final_id = id_cell.load(Ordering::Acquire);
                    drop(_guard);
                    if ours && final_id != usize::MAX {
                        self.delete_torrent(final_id).await;
                    }
                    return Err(SUPERSEDED.into());
                }
                let old = cur.replace(Active { id: id_cell, hash: norm_hash, token: token.clone(), route });
                *self.active_handle.lock().unwrap_or_else(|e| e.into_inner()) = Some((token, handle.clone()));
                drop(cur);
                if let Some(old) = old {
                    if old.id.load(Ordering::Acquire) == id {
                        self.remove_route(&old.token);
                        old.route.closed.store(true, Ordering::Release);
                    } else {
                        self.retired.lock().await.push(old);
                    }
                }
                Ok(stream)
            }
            Err(e) => {
                // Only the torrent this call started is cleaned up; what was playing goes on.
                if ours {
                    self.delete_torrent(id_cell.load(Ordering::Acquire)).await;
                }
                Err(e)
            }
        }
    }

    /// Wait for the torrent to be ready and publish the file to play. Returns the address, route key, and route handle.
    async fn start_stream(
        &self,
        handle: &Arc<ManagedTorrent>,
        torrent_id: Arc<AtomicUsize>,
        factory: Option<AdaptiveStorageFactory>,
        req: &TorrentRequest,
        deadline: tokio::time::Instant,
    ) -> Result<(TorrentStream, String, Arc<RouteInner>), String> {
        tokio::time::timeout_at(deadline, handle.wait_until_initialized())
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
        // Check room using the configured (or Auto bounded ring-buffer) budget rather than always requiring the full file.
        let dir = self.cache_dir.clone();
        let budget = req.cache_budget_bytes.or(self.default_cache_budget_bytes);
        tokio::task::spawn_blocking(move || disk::check_room(&dir, len, budget)).await.map_err(|e| e.to_string())??;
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
        let ring = factory.as_ref().and_then(AdaptiveStorageFactory::ring_core);
        let inner = Arc::new(RouteInner {
            token: token.clone(),
            session: self.session.clone(),
            torrent_id,
            handle: Mutex::new(handle.clone()),
            active_handle: self.active_handle.clone(),
            closed: AtomicBool::new(false),
            ring,
            factory,
            trackers: req.trackers.clone(),
            profile: req.profile,
            upload_bps: self.upload_bps,
            refetch_lock: tokio::sync::Mutex::new(()),
            file_idx: idx,
            len,
            mime,
        });
        if let Ok(mut routes) = self.shared.routes.lock() {
            routes.insert(token.clone(), Route { inner: inner.clone(), open: watch::Sender::new(()) });
        }
        let stream = TorrentStream { url: format!("http://127.0.0.1:{}/t/{token}/{leaf}", self.shared.port), title: handle.name() };
        Ok((stream, token, inner))
    }

    fn remove_route(&self, token: &str) {
        if let Ok(mut routes) = self.shared.routes.lock()
            && let Some(route) = routes.remove(token)
        {
            route.inner.closed.store(true, Ordering::Release);
        }
    }

    async fn delete_torrent(&self, id: usize) {
        if let Err(e) = self.session.delete(TorrentIdOrHash::Id(id), true).await {
            tracing::warn!("couldn't remove torrent data: {e}");
        }
    }

    /// Close a route, serialize against any in-flight `refetch_route`, and delete its final torrent id.
    async fn teardown_active(&self, active: Active) {
        self.remove_route(&active.token);
        active.route.closed.store(true, Ordering::Release);
        let _guard = active.route.refetch_lock.lock().await;
        let id = active.id.load(Ordering::Acquire);
        drop(_guard);
        if id != usize::MAX {
            self.delete_torrent(id).await;
        }
    }

    /// Stop serving and delete the torrents a newer `open` replaced.
    async fn drop_retired(&self) {
        let old: Vec<Active> = std::mem::take(&mut *self.retired.lock().await);
        for a in old {
            self.teardown_active(a).await;
        }
    }

    async fn close_inner(&self) {
        // Any `open` still in flight is now stale.
        self.next_ticket();
        let removed_routes: Vec<Arc<RouteInner>> = if let Ok(mut routes) = self.shared.routes.lock() {
            routes
                .drain()
                .map(|(_, r)| {
                    r.inner.closed.store(true, Ordering::Release);
                    r.inner
                })
                .collect()
        } else {
            Vec::new()
        };
        *self.active_handle.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let current = self.current.lock().await.take();
        let retired = std::mem::take(&mut *self.retired.lock().await);
        let to_wait: Vec<Arc<RouteInner>> = {
            let mut seen: HashSet<usize> = HashSet::new();
            removed_routes
                .into_iter()
                .chain(current.iter().chain(retired.iter()).map(|a| a.route.clone()))
                .filter(|r| {
                    r.closed.store(true, Ordering::Release);
                    seen.insert(Arc::as_ptr(r) as usize)
                })
                .collect()
        };
        // Serialize with every in-flight `refetch_route` so closing cannot race and leak orphan torrents.
        let mut ids = HashSet::new();
        for r in to_wait {
            let _guard = r.refetch_lock.lock().await;
            let id = r.torrent_id.load(Ordering::Acquire);
            if id != usize::MAX {
                ids.insert(id);
            }
        }
        for a in current.into_iter().chain(retired) {
            let id = a.id.load(Ordering::Acquire);
            if id != usize::MAX {
                ids.insert(id);
            }
        }
        for id in ids {
            self.delete_torrent(id).await;
        }
    }
    async fn shutdown_inner(&self) {
        self.close_inner().await;
        self.server_task.abort();
        self.session.stop().await;
    }
}

impl TorrentBackend for TorrentEngine {
    fn open<'a>(&'a self, request: TorrentRequest) -> BoxFuture<'a, Result<TorrentStream, String>> {
        Box::pin(async move { self.open_inner(request).await })
    }

    fn cancel_open(&self) {
        self.next_ticket();
    }

    fn free_disk_bytes(&self) -> Option<u64> {
        disk::free_space(&self.cache_dir)
    }

    fn swarm_stats(&self) -> Option<SwarmStats> {
        let handle = self.active_handle.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, h)| h.clone())?;
        let live = handle.stats().live?;
        let download_bytes_per_sec =
            if live.download_speed.mbps.is_finite() && live.download_speed.mbps > 0.0 { live.download_speed.as_bytes() } else { 0 };
        Some(SwarmStats {
            connected_peers: live.snapshot.peer_stats.live,
            seen_peers: live.snapshot.peer_stats.seen,
            download_bytes_per_sec,
        })
    }

    fn check_bound_adapter(&self) -> AdapterHealth {
        let Some(name) = self.bind_device.as_deref() else {
            return AdapterHealth::Healthy;
        };
        match probe_adapter_fingerprint(name) {
            Ok(current) => compare_adapter_fingerprint(name, self.bound_adapter_fingerprint.as_ref(), current.as_ref()),
            Err(e) => {
                tracing::warn!(bind_device = name, error = %e, "could not probe bound adapter health");
                AdapterHealth::Unknown
            }
        }
    }

    fn halt<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.halted.store(true, Ordering::Release);
            self.next_ticket();
            // Pauses every torrent and cancels listeners, DHT, trackers and discovery.
            self.session.stop().await;
        })
    }

    fn finish_switch<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(self.drop_retired())
    }

    fn close<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(self.close_inner())
    }

    fn shutdown<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(self.shutdown_inner())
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
        .and_then(|t| shared.routes.lock().ok().and_then(|r| r.get(t).map(|r| (r.inner.clone(), r.open.subscribe()))));
    let Some((route, mut open)) = route else { return reply(&mut sock, "404 Not Found", "").await };

    let (start, end, partial) = match http::resolve_range(req.range.as_deref(), route.len) {
        Ok(r) => r,
        Err(BadRange) => return reply(&mut sock, "416 Range Not Satisfiable", &format!("Content-Range: bytes */{}\r\n", route.len)).await,
    };
    let body_len = end - start + 1;
    let status = if partial { "206 Partial Content" } else { "200 OK" };
    let content_range = if partial { format!("Content-Range: bytes {start}-{end}/{}\r\n", route.len) } else { String::new() };
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {body_len}\r\nAccept-Ranges: bytes\r\n{content_range}Cache-Control: no-store\r\nConnection: close\r\n\r\n",
        route.mime
    );
    sock.write_all(head.as_bytes()).await?;
    if req.method == "HEAD" {
        return Ok(());
    }

    // Waiting for a piece can take forever (no peers have it), and a player opens a new connection for every seek. So give
    // up as soon as the player hangs up or the torrent is closed, or the abandoned ones would use up every slot.
    let (mut from_player, mut to_player) = sock.split();
    tokio::select! {
        r = send_file(&route, start, body_len, &mut to_player) => r,
        _ = hung_up(&mut from_player) => Ok(()),
        _ = open.changed() => Ok(()), // only ever "fails", when the route is dropped
    }
}

/// Build minimal bencoded `.torrent` bytes from raw `info` dictionary bytes and tracker URLs so an evicted-piece
/// seek can re-initialize the torrent against the same [`RingCore`] without waiting on magnet metadata again.
fn build_torrent_bytes(info_bytes: &[u8], trackers: &[String]) -> Vec<u8> {
    let mut out = Vec::with_capacity(info_bytes.len() + 256);
    out.push(b'd');
    if !trackers.is_empty() {
        out.extend_from_slice(b"13:announce-listl");
        for tr in trackers {
            out.extend_from_slice(format!("l{}:{}e", tr.len(), tr).as_bytes());
        }
        out.push(b'e');
    }
    out.extend_from_slice(b"4:info");
    out.extend_from_slice(info_bytes);
    out.push(b'e');
    out
}

/// Re-add the torrent using the existing [`AdaptiveStorageFactory`] / [`RingCore`] so `librqbit` resets its
/// in-memory `have` bitfield for evicted pieces and re-fetches the sought region cleanly.
///
/// Runs inside a non-cancellable spawned task serialized by `route.refetch_lock` so HTTP connection hangup or
/// concurrent `close_inner` cannot abandon a newly added torrent and leak it in `Session`.
async fn refetch_route(route: &Arc<RouteInner>, failed_handle_id: usize) -> std::io::Result<Arc<ManagedTorrent>> {
    let route = route.clone();
    tokio::spawn(async move {
        let _guard = route.refetch_lock.lock().await;
        if route.closed.load(Ordering::Acquire) {
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "torrent route closed"));
        }
        let current_id = route.torrent_id.load(Ordering::Acquire);
        if current_id == usize::MAX {
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "torrent route closed"));
        }
        if current_id != failed_handle_id {
            // Another concurrent range request already refreshed this route.
            return Ok(route.handle.lock().unwrap_or_else(|e| e.into_inner()).clone());
        }
        let Some(factory) = route.factory.clone() else {
            return Err(std::io::Error::other("cannot refetch without ring storage factory"));
        };
        let old_handle = route.handle.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let info_bytes = old_handle
            .with_metadata(|m| m.info_bytes.clone())
            .map_err(|e| std::io::Error::other(format!("missing metadata for refetch: {e}")))?;
        let torrent_bytes = build_torrent_bytes(&info_bytes, &route.trackers);
        let _ = route.session.delete(TorrentIdOrHash::Id(current_id), false).await;
        if route.closed.load(Ordering::Acquire) {
            route.torrent_id.store(usize::MAX, Ordering::Release);
            if let Some(ring) = &route.ring {
                ring.remove_backing_file();
            }
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "torrent route closed"));
        }

        let opts = AddTorrentOptions {
            overwrite: true,
            only_files: Some(vec![route.file_idx]),
            trackers: (!route.trackers.is_empty()).then(|| route.trackers.clone()),
            peer_limit: Some(route.profile.peer_limit()),
            ratelimits: LimitsConfig {
                upload_bps: route.upload_bps.and_then(NonZeroU32::new),
                download_bps: route.profile.download_bytes_per_sec().and_then(NonZeroU32::new),
            },
            storage_factory: Some(factory.boxed()),
            ..Default::default()
        };
        let added = match route.session.add_torrent(AddTorrent::from_bytes(torrent_bytes), Some(opts)).await {
            Ok(a) => a,
            Err(e) => {
                route.torrent_id.store(usize::MAX, Ordering::Release);
                return Err(std::io::Error::other(e));
            }
        };
        let (new_id, new_handle) = match added {
            AddTorrentResponse::Added(id, h) | AddTorrentResponse::AlreadyManaged(id, h) => (id, h),
            AddTorrentResponse::ListOnly(_) => {
                route.torrent_id.store(usize::MAX, Ordering::Release);
                return Err(std::io::Error::other("refetch returned ListOnly"));
            }
        };
        if route.closed.load(Ordering::Acquire) {
            let _ = route.session.delete(TorrentIdOrHash::Id(new_id), true).await;
            route.torrent_id.store(usize::MAX, Ordering::Release);
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "torrent route closed"));
        }
        if let Err(e) = new_handle.wait_until_initialized().await {
            let delete_files = route.closed.load(Ordering::Acquire);
            let _ = route.session.delete(TorrentIdOrHash::Id(new_id), delete_files).await;
            route.torrent_id.store(usize::MAX, Ordering::Release);
            return Err(std::io::Error::other(e));
        }
        if route.closed.load(Ordering::Acquire) {
            let _ = route.session.delete(TorrentIdOrHash::Id(new_id), true).await;
            route.torrent_id.store(usize::MAX, Ordering::Release);
            return Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, "torrent route closed"));
        }
        route.torrent_id.store(new_id, Ordering::Release);
        *route.handle.lock().unwrap_or_else(|e| e.into_inner()) = new_handle.clone();
        {
            let mut active = route.active_handle.lock().unwrap_or_else(|e| e.into_inner());
            if !route.closed.load(Ordering::Acquire) && active.as_ref().is_some_and(|(tok, _)| tok == &route.token) {
                *active = Some((route.token.clone(), new_handle.clone()));
            }
        }
        Ok(new_handle)
    })
    .await
    .map_err(std::io::Error::other)?
}

async fn send_file(
    route: &Arc<RouteInner>,
    mut start: u64,
    mut remaining: u64,
    out: &mut (impl AsyncWrite + Unpin),
) -> std::io::Result<()> {
    const MAX_REFETCHES: usize = 4;
    let mut refetches = 0usize;
    let mut buf = vec![0u8; 64 * 1024];

    'outer: loop {
        if let Some(ring) = &route.ring {
            ring.set_playhead(route.file_idx, start);
        }
        let handle = route.handle.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let handle_id = handle.id();
        let mut stream = Box::pin(handle.stream(route.file_idx).await.map_err(std::io::Error::other)?);
        stream.seek(SeekFrom::Start(start)).await?;
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            match stream.read(&mut buf[..want]).await {
                Ok(0) => return Ok(()),
                Ok(n) => {
                    out.write_all(&buf[..n]).await?;
                    start += n as u64;
                    remaining -= n as u64;
                    if let Some(ring) = &route.ring {
                        ring.set_playhead(route.file_idx, start);
                    }
                }
                Err(e) if ring_storage::is_evicted_piece_error(&e) && refetches < MAX_REFETCHES => {
                    refetches += 1;
                    drop(stream);
                    tracing::info!(offset = start, attempt = refetches, "ring piece evicted on seek; re-fetching from peers");
                    refetch_route(route, handle_id).await?;
                    continue 'outer;
                }
                Err(e) => return Err(e),
            }
        }
        return Ok(());
    }
}

/// Resolves when the other side closes the connection. Whatever it still sends is ignored: one request per connection.
async fn hung_up(from: &mut (impl AsyncRead + Unpin)) {
    let mut ignored = [0u8; 256];
    while matches!(from.read(&mut ignored).await, Ok(n) if n > 0) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_application::TorrentProfile;
    use std::time::Instant;

    /// An engine of its own, off the network: no DHT, and its cache in a fresh folder.
    async fn engine(name: &str) -> Arc<TorrentEngine> {
        let cache_dir = std::env::temp_dir().join(format!("nimbus-torrent-test-{name}-{}", uuid::Uuid::new_v4().simple()));
        TorrentEngine::start(TorrentConfig {
            cache_dir,
            upload_bytes_per_sec: None,
            bind_device: None,
            enable_dht: false,
            dht_persistence: false,
            default_cache_budget_bytes: None,
        })
        .await
        .unwrap()
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn halt_cuts_an_open_short_and_refuses_new_ones() {
        let engine = engine("halt").await;
        let (_tracker, request) = no_peers().await;
        let (opened, ()) = tokio::time::timeout(Duration::from_secs(20), async {
            tokio::join!(engine.open(request.clone()), async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                engine.halt().await;
            })
        })
        .await
        .expect("halt didn't end the open");
        assert!(opened.is_err());
        assert!(engine.open(request).await.is_err());
        tokio::time::timeout(Duration::from_secs(20), engine.shutdown()).await.expect("shutdown after halt hung");
        let _ = std::fs::remove_dir_all(&engine.cache_dir);
    }

    /// A torrent nobody has. Its one tracker accepts connections and never answers.
    async fn no_peers() -> (TcpListener, TorrentRequest) {
        let tracker = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let url = format!("http://{}/announce", tracker.local_addr().unwrap());
        let request = TorrentRequest {
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            file_idx: None,
            trackers: vec![url],
            profile: TorrentProfile::default(),
            open_timeout: None,
            cache_budget_bytes: None,
        };
        (tracker, request)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_open_still_looking_for_peers_ends_as_soon_as_it_is_called_off() {
        let engine = engine("cancel").await;
        let (_tracker, request) = no_peers().await;
        for close in [false, true] {
            let (e, r) = (engine.clone(), request.clone());
            let opening = tokio::spawn(async move { e.open(r).await.map(|s| s.url) });
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!opening.is_finished(), "still looking for peers");
            let asked = Instant::now();
            if close {
                engine.close().await;
            } else {
                engine.cancel_open();
            }
            let r = tokio::time::timeout(Duration::from_secs(5), opening).await.expect("ends at once, not after the peer timeout").unwrap();
            assert_eq!(r.unwrap_err(), SUPERSEDED);
            assert!(asked.elapsed() < Duration::from_secs(2));
        }
    }

    /// Serve a file whose data never arrives: the torrent is known, but nobody has it. Returns its route key.
    async fn stuck_file(engine: &TorrentEngine, content: u8) -> String {
        let dir = std::env::temp_dir().join(format!("nimbus-torrent-src-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let film = dir.join(format!("film-{content}.mp4"));
        std::fs::write(&film, vec![content; 300_000]).unwrap();
        let spawner = librqbit::spawn_utils::BlockingSpawner::new(1);
        let made = librqbit::create_torrent(&film, Default::default(), &spawner).await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let added = engine.session.add_torrent(AddTorrent::from_bytes(made.as_bytes().unwrap()), None).await.unwrap();
        let AddTorrentResponse::Added(id, handle) = added else { panic!("not added") };
        let request = TorrentRequest {
            info_hash: String::new(),
            file_idx: None,
            trackers: vec![],
            profile: TorrentProfile::default(),
            open_timeout: None,
            cache_budget_bytes: None,
        };
        let (_, token, _) = engine
            .start_stream(&handle, Arc::new(AtomicUsize::new(id)), None, &request, tokio::time::Instant::now() + OPEN_TIMEOUT)
            .await
            .unwrap();
        *engine.active_handle.lock().unwrap_or_else(|e| e.into_inner()) = Some((token.clone(), handle));
        token
    }

    /// Ask for the file; returns the connection once the answer's status line is in.
    async fn ask(engine: &TorrentEngine, token: &str) -> (TcpStream, String) {
        let port = engine.shared.port;
        let mut sock = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request = format!("GET /t/{token}/film.mp4 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        sock.write_all(request.as_bytes()).await.unwrap();
        let mut answer = vec![0u8; 1024];
        let n = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut answer)).await.expect("an answer").unwrap();
        (sock, String::from_utf8_lossy(&answer[..n]).lines().next().unwrap_or_default().to_owned())
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn connections_the_player_gave_up_on_do_not_use_up_the_slots() {
        let engine = engine("slots").await;
        let token = stuck_file(&engine, 1).await;
        // A player seeking around in a part that isn't there yet: twice as many connections as there are slots.
        for i in 0..MAX_CONNECTIONS * 2 {
            let (sock, status) = ask(&engine, &token).await;
            assert_eq!(status, "HTTP/1.1 200 OK", "connection {i}");
            drop(sock);
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn every_slot_can_wait_for_data_and_the_engine_can_still_write() {
        let engine = engine("permits").await;
        let token = stuck_file(&engine, 1).await;
        let mut open = Vec::new();
        for _ in 0..MAX_CONNECTIONS {
            open.push(ask(&engine, &token).await);
        }
        // Adding a torrent needs one of the same permits that saving a downloaded piece does.
        tokio::time::timeout(Duration::from_secs(5), stuck_file(&engine, 2)).await.expect("not out of permits");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn closing_a_torrent_ends_the_connections_reading_it() {
        let engine = engine("close").await;
        let token = stuck_file(&engine, 1).await;
        let (mut sock, _) = ask(&engine, &token).await;
        engine.remove_route(&token);
        let mut rest = [0u8; 16];
        let n = tokio::time::timeout(Duration::from_secs(5), sock.read(&mut rest)).await.expect("ends at once");
        assert!(matches!(n, Ok(0) | Err(_)));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn an_open_with_a_short_timeout_gives_up_promptly_when_there_are_no_peers() {
        let engine = engine("short-timeout").await;
        let (_tracker, mut request) = no_peers().await;
        request.open_timeout = Some(Duration::from_millis(300));
        let started = Instant::now();
        let err = engine.open(request).await.unwrap_err();
        assert_eq!(err, "Couldn't find any peers for this torrent");
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn reports_free_disk_space_and_clears_swarm_stats_on_close() {
        let engine = engine("swarm-stats").await;
        assert!(engine.free_disk_bytes().is_some_and(|b| b > 0));
        assert!(engine.swarm_stats().is_none());
        let _token = stuck_file(&engine, 7).await;
        // Wait briefly for librqbit to transition the managed torrent into its live state.
        let mut seen_stats = None;
        for _ in 0..40 {
            if let Some(st) = engine.swarm_stats() {
                seen_stats = Some(st);
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        if let Some(st) = seen_stats {
            assert_eq!(st.download_bytes_per_sec, 0);
        }
        engine.close().await;
        assert!(engine.swarm_stats().is_none());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn refetch_route_updates_active_handle_and_serializes_with_close() {
        let engine = engine("refetch-close").await;
        let dir = std::env::temp_dir().join(format!("nimbus-torrent-refetch-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let film = dir.join("film.mp4");
        std::fs::write(&film, vec![0x5Au8; 300_000]).unwrap();
        let spawner = librqbit::spawn_utils::BlockingSpawner::new(1);
        let made = librqbit::create_torrent(&film, Default::default(), &spawner).await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);

        let factory = AdaptiveStorageFactory::new(
            engine.cache_dir.clone(),
            "0123456789abcdef0123456789abcdef01234567".into(),
            Some(0),
            Some(512 * 1024 * 1024),
        );
        let opts = AddTorrentOptions { overwrite: true, storage_factory: Some(factory.clone().boxed()), ..Default::default() };
        let added = engine.session.add_torrent(AddTorrent::from_bytes(made.as_bytes().unwrap()), Some(opts)).await.unwrap();
        let AddTorrentResponse::Added(old_id, old_handle) = added else { panic!("not added") };
        let id_cell = Arc::new(AtomicUsize::new(old_id));
        let request = TorrentRequest {
            info_hash: "0123456789abcdef0123456789abcdef01234567".into(),
            file_idx: Some(0),
            trackers: vec![],
            profile: TorrentProfile::default(),
            open_timeout: None,
            cache_budget_bytes: Some(512 * 1024 * 1024),
        };
        let (_, token, route) = engine
            .start_stream(&old_handle, id_cell.clone(), Some(factory), &request, tokio::time::Instant::now() + OPEN_TIMEOUT)
            .await
            .unwrap();
        *engine.current.lock().await = Some(Active {
            id: id_cell,
            hash: "0123456789abcdef0123456789abcdef01234567".into(),
            token: token.clone(),
            route: route.clone(),
        });
        *engine.active_handle.lock().unwrap_or_else(|e| e.into_inner()) = Some((token.clone(), old_handle.clone()));

        // Refetch must update `active_handle` to the replacement ManagedTorrent.
        let new_handle = refetch_route(&route, old_id).await.unwrap();
        let active_id = engine.active_handle.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|(_, h)| h.id());
        assert_eq!(active_id, Some(new_handle.id()));
        assert_ne!(new_handle.id(), old_id);

        // Concurrent refetch + close must serialize cleanly and leave zero orphan torrents in `session`.
        let r_clone = route.clone();
        let new_id = new_handle.id();
        let refetch_fut = tokio::spawn(async move { refetch_route(&r_clone, new_id).await });
        engine.close().await;
        let _ = refetch_fut.await;
        assert!(engine.swarm_stats().is_none());
        let remaining = engine.session.with_torrents(|torrents| torrents.count());
        assert_eq!(remaining, 0, "close_inner must leave zero orphan torrents in session");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn peer_blocklist_blocks_private_loopback_link_local_and_metadata_ips() {
        let engine = engine("blocklist").await;
        for blocked in [
            "0.0.0.0",
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "224.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:192.168.1.1",
            "fc00::1",
            "fe80::1",
        ] {
            let ip: std::net::IpAddr = blocked.parse().unwrap();
            assert!(engine.session.blocklist.has(ip), "expected {blocked} to be blocked in librqbit blocklist");
        }
        for allowed in ["93.184.216.34", "1.1.1.1", "2606:2800:220:1:248:1893:25c8:1946"] {
            let ip: std::net::IpAddr = allowed.parse().unwrap();
            assert!(!engine.session.blocklist.has(ip), "expected public IP {allowed} to remain allowed");
        }
    }

    #[test]
    fn bind_device_resolution_prefers_env_over_saved_and_respects_toggle() {
        assert_eq!(TorrentConfig::resolve_bind_device(Some("wg0"), true, Some("wgpia0")), Some("wg0".into()));
        assert_eq!(TorrentConfig::resolve_bind_device(Some("  wg0  "), false, None), Some("wg0".into()));
        assert_eq!(TorrentConfig::resolve_bind_device(Some("   "), true, Some("wgpia0")), Some("wgpia0".into()));
        assert_eq!(TorrentConfig::resolve_bind_device(None, true, Some(" wgpia0 ")), Some("wgpia0".into()));
        assert_eq!(TorrentConfig::resolve_bind_device(None, false, Some("wgpia0")), None);
        assert_eq!(TorrentConfig::resolve_bind_device(None, true, Some("   ")), None);
        assert_eq!(TorrentConfig::resolve_bind_device(None, false, None), None);
    }

    #[test]
    fn bound_session_options_disable_upnp_and_lsd() {
        let cfg = TorrentConfig {
            cache_dir: std::env::temp_dir(),
            upload_bytes_per_sec: Some(128 * 1024),
            bind_device: Some("wgpia0".into()),
            enable_dht: true,
            dht_persistence: false,
            default_cache_budget_bytes: None,
        };
        let opts = build_session_options(&cfg, "file:///tmp/blocklist.txt".into());
        assert_eq!(opts.bind_device_name.as_deref(), Some("wgpia0"));
        assert!(opts.disable_local_service_discovery);
        assert!(opts.listen.is_none());

        let mut listen = Some(librqbit::ListenerOptions { enable_upnp_port_forwarding: true, ..Default::default() });
        enforce_bound_listener_options(Some("wgpia0"), &mut listen);
        assert!(!listen.unwrap().enable_upnp_port_forwarding);
    }

    #[test]
    fn blocklist_error_detection_separates_blocklist_from_bind_errors() {
        let blocklist_err = anyhow::anyhow!("bad line").context("error reading blocklist from file:///tmp/p2p.txt");
        assert!(is_blocklist_error(&blocklist_err));

        let bind_err = anyhow::anyhow!("invalid bind device: not found").context("error creating bind device wgpia0");
        assert!(!is_blocklist_error(&bind_err));
        let formatted = format_session_init_error(Some("wgpia0"), &bind_err);
        assert!(formatted.contains("wgpia0"), "unexpected message: {formatted}");
        assert!(formatted.contains("disconnected") || formatted.contains("unavailable"), "unexpected message: {formatted}");
    }

    #[test]
    fn effective_trackers_strips_http_trackers_when_requested_and_keeps_udp() {
        let trackers = vec![
            "udp://tracker.opentrackr.org:1337/announce".into(),
            "http://tracker.example.com/announce".into(),
            "HTTPS://secure.example.com/announce".into(),
            "UDP://open.stealth.si:80/announce".into(),
        ];
        let (kept_stripped, skipped) = effective_trackers(&trackers, true);
        assert_eq!(skipped, 2);
        assert_eq!(kept_stripped, vec!["udp://tracker.opentrackr.org:1337/announce", "UDP://open.stealth.si:80/announce"]);

        let (kept_all, skipped_none) = effective_trackers(&trackers, false);
        assert_eq!(skipped_none, 0);
        assert_eq!(kept_all.len(), 4);
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn start_fails_fast_when_bind_device_is_missing() {
        let cache_dir = std::env::temp_dir().join(format!("nimbus-torrent-missing-bind-{}", uuid::Uuid::new_v4().simple()));
        let err = match TorrentEngine::start(TorrentConfig {
            cache_dir: cache_dir.clone(),
            upload_bytes_per_sec: None,
            bind_device: Some("nonexistent_nimbus_vpn_adapter_999".into()),
            enable_dht: false,
            dht_persistence: false,
            default_cache_budget_bytes: None,
        })
        .await
        {
            Ok(_) => panic!("expected bind failure for nonexistent adapter"),
            Err(e) => e,
        };
        let _ = std::fs::remove_dir_all(&cache_dir);
        assert!(err.contains("nonexistent_nimbus_vpn_adapter_999"), "unexpected error: {err}");
        assert!(err.contains("torrents are blocked"), "unexpected error: {err}");
    }

    #[test]
    fn adapter_fingerprint_tracks_if_index_and_active_ips_across_reconnect() {
        use network_interface::NetworkInterface;
        use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

        let before = vec![
            NetworkInterface::new_afinet("Ethernet", Ipv4Addr::new(192, 168, 1, 10), None, None, 4, false),
            NetworkInterface::new_afinet6("wgpia0", "fe80::1".parse::<Ipv6Addr>().unwrap(), None, None, 42, false),
            NetworkInterface::new_afinet("wgpia0", Ipv4Addr::new(10, 126, 4, 145), None, None, 42, false),
        ];
        let fp_before = fingerprint_from_interfaces("wgpia0", &before).expect("wgpia0 should be active");
        assert_eq!(fp_before.if_indices, vec![42]);
        assert_eq!(fp_before.ips, vec![IpAddr::V4(Ipv4Addr::new(10, 126, 4, 145))]);

        // Disconnected (adapter absent or only link-local).
        let disconnected = vec![
            NetworkInterface::new_afinet("Ethernet", Ipv4Addr::new(192, 168, 1, 10), None, None, 4, false),
            NetworkInterface::new_afinet("wgpia0", Ipv4Addr::new(169, 254, 10, 20), None, None, 42, false),
        ];
        let fp_down = fingerprint_from_interfaces("wgpia0", &disconnected);
        assert_eq!(fp_down, None);
        assert_eq!(
            compare_adapter_fingerprint("wgpia0", Some(&fp_before), fp_down.as_ref()),
            AdapterHealth::Disconnected { adapter: "wgpia0".into() }
        );

        // Reconnected with new if_index and IP.
        let after = vec![
            NetworkInterface::new_afinet("Ethernet", Ipv4Addr::new(192, 168, 1, 10), None, None, 4, false),
            NetworkInterface::new_afinet("wgpia0", Ipv4Addr::new(10, 126, 8, 201), None, None, 47, false),
        ];
        let fp_after = fingerprint_from_interfaces("wgpia0", &after).expect("wgpia0 should be active after reconnect");
        assert_eq!(fp_after.if_indices, vec![47]);
        assert_eq!(
            compare_adapter_fingerprint("wgpia0", Some(&fp_before), Some(&fp_after)),
            AdapterHealth::Changed { adapter: "wgpia0".into() }
        );
    }
}
