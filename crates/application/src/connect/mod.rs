//! Nimbus Connect: zero-trust cross-device playback handoff and companion remote.
//!
//! Dual transport:
//! 1. **Offline LAN (primary):** `_nimbus-remote._tcp.local.` mDNS discovery +
//!    mutual TLS with pinned self-signed Ed25519 certificates (`ring` +
//!    `tokio-rustls`). Paired pins live in local SQLite (`connect_paired_devices`).
//!    Works 100% offline with zero internet or sync server.
//! 2. **Sync Server Presence (remote fallback):** ephemeral SSE stream
//!    (`GET /v1/presence/stream`) + command relay (`POST /v1/presence/command`)
//!    authenticated by OIDC JWT + `X-Nimbus-Device`.
//!
//! Security invariants:
//! * Pairing never sends the code: see [`pairing`] for how it is tied to both certificates.
//! * `HandoffRequest` NEVER carries raw stream URLs; the receiver resolves and
//!   validates streams locally via `AppCore::streams` + `SafeHttpClient`.
//! * If the requested `profile_id` has a PIN lock, the receiver emits
//!   `AppEvent::ProfileUnlockRequired` and waits for the PIN instead of
//!   bypassing the lock.

pub mod certs;
mod handoff;
mod pairing;
pub mod protocol;

use crate::{AppCore, AppError, AppEvent, AppResult, ErrorCode};
use certs::{DeviceIdentity, build_client_config, build_server_config, cert_fingerprint};
use chrono::{DateTime, Utc};
use mdns_sd::{IfKind, ServiceDaemon, ServiceEvent, ServiceInfo};
use nimbus_local_store::PairedDeviceRow;
use nimbus_playback::TrackKind;
use nimbus_sync_client::parse_sse_data;
use nimbus_sync_protocol::{
    CONNECT_MDNS_SERVICE_TYPE, CONNECT_PROTOCOL, ConnectCommand, ConnectTarget, HandoffRequest, PresenceCommandRequest, PresenceDevice,
    PresenceEvent, RemoteAction, RemotePlaybackStatus, TrackKindArg,
};
use protocol::{LanEnvelope, LanReply, PairHello, PairResult, read_frame, write_frame};
use rustls::pki_types::{IpAddr as PkiIpAddr, ServerName};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::AbortHandle;
use tokio_rustls::{TlsAcceptor, TlsConnector};
use uuid::Uuid;

const CONNECT_PREFS_KEY: &str = "connect";
const IDENTITY_FILE: &str = "connect-identity.json";
const PAIRING_TTL: Duration = Duration::from_secs(300);
const MAX_PAIR_ATTEMPTS: u32 = 5;
const UPDATE_OTHER_DEVICE: &str = "Update Nimbus on the other device, then pair again";
const NOT_PAIRED: &str = "Device is not paired";
const WRONG_CODE: &str = "Wrong pairing code";
const LAN_TIMEOUT: Duration = Duration::from_secs(5);
const PRESENCE_RETRY_BASE: Duration = Duration::from_secs(5);
const PRESENCE_RETRY_MAX: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct ConnectPrefs {
    enabled: bool,
}

#[derive(Debug, Clone)]
struct LanPeer {
    device_id: Uuid,
    device_name: String,
    platform: String,
    fingerprint: String,
    addr: SocketAddr,
}

/// Why a command over the local network got no status back.
enum LanFailure {
    /// It can't have reached the other device, or that one didn't look at it.
    NotDelivered(AppError),
    /// It was sent, but nothing came back.
    NoAnswer(AppError),
    /// The other device said no.
    Refused(AppError),
}

impl LanFailure {
    fn into_error(self) -> AppError {
        match self {
            Self::NotDelivered(e) | Self::NoAnswer(e) | Self::Refused(e) => e,
        }
    }
}

struct ActivePairing {
    code: String,
    expires_at: DateTime<Utc>,
    attempts: u32,
}

#[derive(Clone)]
pub(crate) struct PendingHandoff {
    pub request: HandoffRequest,
    pub from_device_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairedDeviceView {
    pub device_id: Uuid,
    pub device_name: String,
    pub platform: String,
    pub cert_fingerprint: String,
    pub paired_at: String,
    pub last_seen_at: String,
}

impl From<PairedDeviceRow> for PairedDeviceView {
    fn from(r: PairedDeviceRow) -> Self {
        Self {
            device_id: Uuid::parse_str(&r.device_id).unwrap_or_else(|_| Uuid::nil()),
            device_name: r.device_name,
            platform: r.platform,
            cert_fingerprint: r.cert_fingerprint,
            paired_at: r.paired_at,
            last_seen_at: r.last_seen_at,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PairingSessionView {
    pub code: String,
    pub qr: Vec<String>,
    pub expires_at: String,
    pub payload: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectStatusView {
    pub enabled: bool,
    pub device_id: Uuid,
    pub device_name: String,
    pub platform: String,
    pub cert_fingerprint: String,
    pub lan_port: Option<u16>,
    pub pairing: Option<PairingSessionView>,
    pub paired_devices: Vec<PairedDeviceView>,
    pub remote_control: Option<RemotePlaybackStatus>,
}

#[derive(Default)]
pub(crate) struct ConnectRuntime {
    identity: Option<DeviceIdentity>,
    lan_port: Option<u16>,
    lan_peers: HashMap<Uuid, LanPeer>,
    sync_peers: HashMap<Uuid, PresenceDevice>,
    pairing: Option<ActivePairing>,
    pending_handoff: Option<PendingHandoff>,
    received_handoff: Option<handoff::ReceivedHandoff>,
    awaited_handoff: Option<handoff::AwaitedHandoff>,
    remote_control: Option<RemotePlaybackStatus>,
    tasks: Vec<AbortHandle>,
    mdns: Option<ServiceDaemon>,
    mdns_fullname: Option<String>,
}

impl ConnectRuntime {
    fn stop_transports(&mut self) {
        for h in self.tasks.drain(..) {
            h.abort();
        }
        if let Some(daemon) = self.mdns.take() {
            if let Some(fullname) = self.mdns_fullname.take() {
                let _ = daemon.unregister(&fullname);
            }
            let _ = daemon.stop_browse(CONNECT_MDNS_SERVICE_TYPE);
            let _ = daemon.shutdown();
        }
        self.lan_port = None;
        self.lan_peers.clear();
        self.sync_peers.clear();
    }
}

fn generate_six_digit_code() -> AppResult<String> {
    // Rejection sampling avoids modulo bias while propagating OS RNG errors (never falling back to "000000").
    const LIMIT: u32 = (u32::MAX / 1_000_000) * 1_000_000;
    loop {
        let mut b = [0u8; 4];
        getrandom::getrandom(&mut b).map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't generate pairing code: {e}")))?;
        let n = u32::from_be_bytes(b);
        if n < LIMIT {
            return Ok(format!("{:06}", n % 1_000_000));
        }
    }
}

fn local_lan_ipv4() -> Option<Ipv4Addr> {
    lan_ipv4_of(&if_addrs::get_if_addrs().ok()?)
}

/// The address other devices at home most likely reach this one at: not a VPN tunnel's (a point-to-point link, or a
/// network of one) or a virtual machine switch's, unless there is nothing else.
fn lan_ipv4_of(ifaces: &[if_addrs::Interface]) -> Option<Ipv4Addr> {
    const VIRTUAL: &[&str] = &["vethernet", "docker", "br-", "veth", "virbr"];
    let usable = ifaces.iter().filter_map(|i| match &i.addr {
        if_addrs::IfAddr::V4(a) if !a.is_loopback() && !a.is_link_local() => Some((i, a)),
        _ => None,
    });
    let name = |i: &if_addrs::Interface| i.name.to_ascii_lowercase();
    usable.min_by_key(|(i, a)| i.is_p2p() || a.prefixlen == 32 || VIRTUAL.iter().any(|v| name(i).starts_with(v))).map(|(_, a)| a.ip)
}

/// What this device announces on the local network. mdns-sd fills in the addresses, sends each network only the ones
/// on it, and follows changes (a VPN going up or down, another Wi-Fi). IPv4 only, like the listener.
fn advertisement(instance_name: &str, port: u16, props: HashMap<String, String>) -> mdns_sd::Result<ServiceInfo> {
    let host_name = format!("{instance_name}.local.");
    let mut info = ServiceInfo::new(CONNECT_MDNS_SERVICE_TYPE, instance_name, &host_name, "", port, props)?.enable_addr_auto();
    info.set_interfaces(vec![IfKind::IPv4]);
    Ok(info)
}

fn pairing_qr_rows(payload: &str) -> Vec<String> {
    match qrcode::QrCode::with_error_correction_level(payload.as_bytes(), qrcode::EcLevel::M) {
        Ok(code) => {
            let w = code.width();
            code.to_colors().chunks(w).map(|row| row.iter().map(|c| if *c == qrcode::Color::Dark { '1' } else { '0' }).collect()).collect()
        }
        Err(_) => vec![],
    }
}

fn peer_cert_fingerprint_from_conn(conn: &rustls::ServerConnection) -> Option<String> {
    let cert = conn.peer_certificates()?.first()?;
    Some(cert_fingerprint(cert.as_ref()))
}

fn lang_matches(track_lang: Option<&str>, desired: &str) -> bool {
    let Some(t) = track_lang else { return false };
    let desired_iso = crate::settings::iso1_for(desired);
    let t_iso = crate::settings::iso1_for(t);
    t.eq_ignore_ascii_case(desired) || (desired_iso.is_some() && desired_iso == t_iso)
}

impl AppCore {
    async fn connect_prefs(&self) -> AppResult<ConnectPrefs> {
        Ok(self.db(|s| s.get_pref::<ConnectPrefs>(CONNECT_PREFS_KEY)).await?.unwrap_or_default())
    }

    async fn connect_device_uuid(&self) -> AppResult<Uuid> {
        let raw = self.db(|s| s.device_id()).await?;
        Uuid::parse_str(&raw).map_err(|_| AppError::new(ErrorCode::Storage, "invalid local device id"))
    }

    fn ensure_connect_identity(&self) -> AppResult<DeviceIdentity> {
        {
            let rt = self.connect.lock();
            if let Some(id) = &rt.identity {
                return Ok(id.clone());
            }
        }
        let (device_name, _) = self.connect_platform_info();
        let path = self.data_dir.join(IDENTITY_FILE);
        let id = DeviceIdentity::load_or_create(&path, &device_name)
            .map_err(|e| AppError::new(ErrorCode::Storage, format!("couldn't prepare Connect TLS identity: {e}")))?;
        self.connect.lock().identity = Some(id.clone());
        Ok(id)
    }

    /// Start Nimbus Connect transports if the user previously opted in (`connect_enabled`).
    pub async fn init_connect(self: &Arc<Self>) {
        if self.connect_prefs().await.is_ok_and(|p| p.enabled)
            && let Err(e) = self.start_connect_transports().await
        {
            tracing::warn!("Nimbus Connect couldn't start automatically: {}", e.message);
        }
    }

    /// Stop mDNS advertisement, TLS listener, and presence stream cleanly.
    pub fn connect_shutdown(&self) {
        self.connect.lock().stop_transports();
    }

    pub async fn connect_status(&self) -> AppResult<ConnectStatusView> {
        let prefs = self.connect_prefs().await?;
        let device_id = self.connect_device_uuid().await?;
        let (device_name, platform) = self.connect_platform_info();
        let identity = self.ensure_connect_identity()?;
        let paired_devices: Vec<PairedDeviceView> =
            self.db(|s| s.list_paired_devices()).await?.into_iter().map(PairedDeviceView::from).collect();
        let (lan_port, pairing, remote_control) = {
            let mut rt = self.connect.lock();
            // Expire old pairing sessions on read.
            if rt.pairing.as_ref().is_some_and(|p| Utc::now() >= p.expires_at) {
                rt.pairing = None;
            }
            let pairing = rt.pairing.as_ref().map(|p| {
                let host = local_lan_ipv4().map(|ip| ip.to_string()).unwrap_or_else(|| "127.0.0.1".into());
                let port = rt.lan_port.unwrap_or(0);
                let payload = format!("nimbus-pair://{device_id}/{}/{host}:{port}/{}", p.code, identity.fingerprint);
                PairingSessionView { code: p.code.clone(), qr: pairing_qr_rows(&payload), expires_at: p.expires_at.to_rfc3339(), payload }
            });
            (rt.lan_port, pairing, rt.remote_control.clone())
        };
        Ok(ConnectStatusView {
            enabled: prefs.enabled,
            device_id,
            device_name,
            platform,
            cert_fingerprint: identity.fingerprint,
            lan_port,
            pairing,
            paired_devices,
            remote_control,
        })
    }

    pub async fn connect_set_enabled(self: &Arc<Self>, enabled: bool) -> AppResult<ConnectStatusView> {
        self.db(move |s| s.set_pref(CONNECT_PREFS_KEY, &ConnectPrefs { enabled }, false)).await?;
        if enabled {
            self.start_connect_transports().await?;
        } else {
            self.connect.lock().stop_transports();
            self.connect.lock().pairing = None;
        }
        self.emit(AppEvent::ConnectChanged);
        self.connect_status().await
    }

    /// Unified, deduplicated list of LAN discovered peers, paired devices, and Sync presence peers.
    pub async fn connect_devices(&self) -> AppResult<Vec<ConnectTarget>> {
        let self_id = self.connect_device_uuid().await?;
        let paired_rows = self.db(|s| s.list_paired_devices()).await?;
        let mut by_id: HashMap<Uuid, ConnectTarget> = HashMap::new();

        for row in paired_rows {
            let Ok(id) = Uuid::parse_str(&row.device_id) else { continue };
            if id == self_id {
                continue;
            }
            by_id.insert(
                id,
                ConnectTarget {
                    device_id: id,
                    device_name: row.device_name,
                    platform: row.platform,
                    paired: true,
                    lan_reachable: false,
                    sync_online: false,
                    cert_fingerprint: Some(row.cert_fingerprint),
                    lan_addr: None,
                },
            );
        }

        {
            let rt = self.connect.lock();
            for p in rt.lan_peers.values() {
                if p.device_id == self_id {
                    continue;
                }
                let entry = by_id.entry(p.device_id).or_insert_with(|| ConnectTarget {
                    device_id: p.device_id,
                    device_name: p.device_name.clone(),
                    platform: p.platform.clone(),
                    paired: false,
                    lan_reachable: false,
                    sync_online: false,
                    cert_fingerprint: None,
                    lan_addr: None,
                });
                entry.device_name = p.device_name.clone();
                entry.platform = p.platform.clone();
                entry.lan_reachable = true;
                entry.lan_addr = Some(p.addr.to_string());
                if !entry.paired {
                    entry.cert_fingerprint = Some(p.fingerprint.clone());
                }
            }
            for s in rt.sync_peers.values() {
                if s.device_id == self_id {
                    continue;
                }
                let entry = by_id.entry(s.device_id).or_insert_with(|| ConnectTarget {
                    device_id: s.device_id,
                    device_name: s.name.clone(),
                    platform: s.platform.clone(),
                    paired: false,
                    lan_reachable: false,
                    sync_online: false,
                    cert_fingerprint: None,
                    lan_addr: None,
                });
                if !entry.lan_reachable {
                    entry.device_name = s.name.clone();
                    entry.platform = s.platform.clone();
                }
                entry.sync_online = true;
            }
        }

        let mut list: Vec<ConnectTarget> = by_id.into_values().collect();
        list.sort_by(|a, b| {
            let score = |t: &ConnectTarget| (t.lan_reachable as u8) * 4 + (t.sync_online as u8) * 2 + (t.paired as u8);
            score(b).cmp(&score(a)).then_with(|| a.device_name.to_ascii_lowercase().cmp(&b.device_name.to_ascii_lowercase()))
        });
        Ok(list)
    }

    /// Generate a one-time 6-digit pairing code (+ QR matrix) valid for 5 minutes.
    pub async fn connect_pair_start(&self) -> AppResult<PairingSessionView> {
        let device_id = self.connect_device_uuid().await?;
        let identity = self.ensure_connect_identity()?;
        let code = generate_six_digit_code()?;
        let expires_at = Utc::now() + chrono::Duration::from_std(PAIRING_TTL).unwrap_or_else(|_| chrono::Duration::minutes(5));
        let lan_port = {
            let mut rt = self.connect.lock();
            rt.pairing = Some(ActivePairing { code: code.clone(), expires_at, attempts: 0 });
            rt.lan_port
        };
        let host = local_lan_ipv4().map(|ip| ip.to_string()).unwrap_or_else(|| "127.0.0.1".into());
        let port = lan_port.unwrap_or(0);
        let payload = format!("nimbus-pair://{device_id}/{code}/{host}:{port}/{}", identity.fingerprint);
        let view = PairingSessionView { code, qr: pairing_qr_rows(&payload), expires_at: expires_at.to_rfc3339(), payload };
        self.emit(AppEvent::ConnectChanged);
        Ok(view)
    }

    /// Confirm pairing with a LAN-discovered peer by proving knowledge of the 6-digit code over TLS
    /// and pinning both peers' Ed25519 certificate fingerprints in `local-store`.
    pub async fn connect_pair_confirm(self: &Arc<Self>, target_device_id: Uuid, code: String) -> AppResult<PairedDeviceView> {
        let code = code.trim().to_owned();
        if code.len() != 6 || !code.bytes().all(|b| b.is_ascii_digit()) {
            return Err(AppError::invalid("Enter the 6-digit pairing code shown on the other device"));
        }
        let peer = self
            .connect
            .lock()
            .lan_peers
            .get(&target_device_id)
            .cloned()
            .ok_or_else(|| AppError::not_found("That device isn't currently reachable on your local network"))?;
        self.pair_with_addr(peer.addr, Some(peer.fingerprint), code).await
    }

    /// Low-level pairing helper targeting an explicit socket address (used by `connect_pair_confirm` and tests).
    pub(crate) async fn pair_with_addr(&self, addr: SocketAddr, expected_fp: Option<String>, code: String) -> AppResult<PairedDeviceView> {
        let identity = self.ensure_connect_identity()?;
        let self_id = self.connect_device_uuid().await?;
        let (self_name, self_platform) = self.connect_platform_info();
        let (cfg, captured_fp) =
            build_client_config(&identity, expected_fp).map_err(|e| AppError::new(ErrorCode::Network, format!("TLS setup failed: {e}")))?;
        let connector = TlsConnector::from(cfg);
        let server_name = ServerName::IpAddress(PkiIpAddr::from(addr.ip()));

        let failed = |e: String| AppError::new(ErrorCode::Network, e);
        let (entering, request) = pairing::start(&code).ok_or_else(|| failed("couldn't start pairing".into()))?;
        let (reply, server_fp): (LanReply, String) = tokio::time::timeout(LAN_TIMEOUT, async {
            let sock = TcpStream::connect(addr).await.map_err(|e| failed(format!("couldn't connect: {e}")))?;
            let mut tls = connector
                .connect(server_name, sock)
                .await
                .map_err(|e| AppError::new(ErrorCode::Blocked, format!("TLS verification failed: {e}")))?;
            // The certificate this connection really uses, not the one that was advertised.
            let server_fp = captured_fp
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone()
                .ok_or_else(|| AppError::new(ErrorCode::Blocked, "Peer certificate missing"))?;
            let hello = PairHello { device_id: self_id, device_name: self_name, platform: self_platform, request };
            write_frame(&mut tls, &LanEnvelope::PairStart { hello }).await.map_err(failed)?;
            // An older version can't read this and hangs up.
            let challenge: LanReply = read_frame(&mut tls).await.map_err(|_| AppError::invalid(UPDATE_OTHER_DEVICE))?;
            let reply = match challenge {
                LanReply::PairChallenge { reply } => reply,
                other => return Ok((other, server_fp)),
            };
            let bound = pairing::Bound { client: &identity.fingerprint, server: &server_fp };
            let proof = entering.finish(&code, bound, &reply).ok_or_else(|| AppError::invalid(WRONG_CODE))?;
            write_frame(&mut tls, &LanEnvelope::PairFinish { proof }).await.map_err(failed)?;
            let result: LanReply = read_frame(&mut tls).await.map_err(failed)?;
            let _ = tls.shutdown().await;
            Ok::<_, AppError>((result, server_fp))
        })
        .await
        .map_err(|_| AppError::new(ErrorCode::Network, "Pairing timed out"))??;

        let result = match reply {
            LanReply::PairResult { result } => result,
            LanReply::Error { message } => return Err(AppError::invalid(message)),
            _ => return Err(AppError::new(ErrorCode::Network, "Unexpected pairing reply")),
        };
        if !result.accepted {
            return Err(AppError::invalid(result.error.unwrap_or_else(|| "Pairing was rejected".into())));
        }
        let row = PairedDeviceRow {
            device_id: result.device_id.to_string(),
            device_name: result.device_name,
            platform: result.platform,
            cert_fingerprint: server_fp,
            paired_at: String::new(),
            last_seen_at: String::new(),
        };
        let row_copy = row.clone();
        self.db(move |s| s.upsert_paired_device(&row_copy)).await?;
        let saved = self
            .db(move |s| s.get_paired_device(&row.device_id))
            .await?
            .ok_or_else(|| AppError::new(ErrorCode::Storage, "failed to persist paired device"))?;
        self.emit(AppEvent::ConnectChanged);
        Ok(PairedDeviceView::from(saved))
    }

    pub async fn connect_unpair(&self, device_id: Uuid) -> AppResult<()> {
        let id = device_id.to_string();
        self.db(move |s| s.remove_paired_device(&id)).await?;
        {
            let mut rt = self.connect.lock();
            if rt.remote_control.as_ref().is_some_and(|r| r.device_id == device_id) {
                rt.remote_control = None;
            }
        }
        self.emit(AppEvent::ConnectChanged);
        Ok(())
    }

    pub fn connect_clear_remote(&self) {
        self.connect.lock().remote_control = None;
        self.emit(AppEvent::ConnectChanged);
    }

    pub fn connect_dismiss_pending_handoff(&self) {
        self.connect.lock().pending_handoff = None;
        self.emit(AppEvent::ConnectChanged);
    }

    /// Send a companion remote action (`Pause`, `Resume`, `Seek`, `SelectTrack`, `Stop`, `SendSearchQuery`).
    pub async fn connect_send_action(&self, target_device_id: Uuid, action: RemoteAction) -> AppResult<RemotePlaybackStatus> {
        action.validate().map_err(|e| AppError::invalid(e.to_string()))?;
        let status = self.dispatch_connect_command(target_device_id, ConnectCommand::Action { action }).await?;
        if let Some(s) = status {
            self.set_remote_status(s.clone());
            return Ok(s);
        }
        Ok(self.connect.lock().remote_control.clone().unwrap_or_else(|| self.remote_placeholder(target_device_id)))
    }

    fn remote_placeholder(&self, device_id: Uuid) -> RemotePlaybackStatus {
        let name = self
            .connect
            .lock()
            .sync_peers
            .get(&device_id)
            .map(|p| p.name.clone())
            .or_else(|| self.connect.lock().lan_peers.get(&device_id).map(|p| p.device_name.clone()))
            .unwrap_or_else(|| "Nimbus Device".into());
        RemotePlaybackStatus {
            device_id,
            device_name: name,
            state: "buffering".into(),
            title: None,
            position_ms: 0,
            duration_ms: 0,
            volume: 100.0,
            muted: false,
            handoff: None,
        }
    }

    fn set_remote_status(&self, status: RemotePlaybackStatus) {
        self.connect.lock().remote_control = Some(status.clone());
        self.emit(AppEvent::RemoteStatus { status });
        self.emit(AppEvent::ConnectChanged);
    }

    /// How `target_device_id` can be reached now: directly (its address and pinned certificate), and through the sync server.
    async fn connect_route(&self, target_device_id: Uuid) -> AppResult<(Option<(SocketAddr, String)>, bool)> {
        let target_str = target_device_id.to_string();
        let paired = self.db(move |s| s.get_paired_device(&target_str)).await?;
        let rt = self.connect.lock();
        let lan = rt.lan_peers.get(&target_device_id).zip(paired).map(|(peer, pin)| (peer.addr, pin.cert_fingerprint));
        Ok((lan, rt.sync_peers.contains_key(&target_device_id)))
    }

    async fn dispatch_connect_command(&self, target_device_id: Uuid, command: ConnectCommand) -> AppResult<Option<RemotePlaybackStatus>> {
        let (lan, sync_online) = self.connect_route(target_device_id).await?;

        // Prefer direct offline LAN mTLS when the peer is reachable and paired.
        if let Some((addr, pin)) = lan {
            match self.send_lan_command(addr, &pin, command.clone()).await {
                Ok(status) => return Ok(Some(status)),
                Err(e) if sync_online => {
                    tracing::debug!(error = %e.message, "LAN Connect command failed; falling back to Sync presence");
                }
                Err(e) => return Err(e),
            }
        }

        // Fall back to Sync server ephemeral presence relay.
        if sync_online {
            self.relay_connect_command(target_device_id, command).await?;
            return Ok(None);
        }

        Err(AppError::not_found("That Nimbus device isn't paired or online right now"))
    }

    /// Send `command` through the sync server. Whatever the target answers arrives on the presence stream.
    async fn relay_connect_command(&self, target_device_id: Uuid, command: ConnectCommand) -> AppResult<()> {
        let client = self.connect_sync_client();
        let req = PresenceCommandRequest { target_device_id, command };
        let (info, token, dev_id) = self.connect_sync_auth().await?;
        let sent = match client.send_presence_command(&info, &token, dev_id, &req).await {
            Err(nimbus_sync_client::SyncError::Unauthorized) => {
                let (info, token, dev_id) = self.connect_sync_auth_refresh().await?;
                client.send_presence_command(&info, &token, dev_id, &req).await
            }
            other => other,
        };
        sent.map_err(|e| AppError::new(ErrorCode::Network, e.to_string()))
    }

    pub(crate) async fn send_lan_command(
        &self,
        addr: SocketAddr,
        expected_fp: &str,
        command: ConnectCommand,
    ) -> AppResult<RemotePlaybackStatus> {
        self.lan_exchange(addr, expected_fp, command, LAN_TIMEOUT).await.map_err(LanFailure::into_error)
    }

    /// Send `command` and wait up to `answer_within` for the answer.
    async fn lan_exchange(
        &self,
        addr: SocketAddr,
        expected_fp: &str,
        command: ConnectCommand,
        answer_within: Duration,
    ) -> Result<RemotePlaybackStatus, LanFailure> {
        let network = |e: String| AppError::new(ErrorCode::Network, e);
        let late = |_| network("Device didn't answer in time".into());
        let identity = self.ensure_connect_identity().map_err(LanFailure::NotDelivered)?;
        let (cfg, _) = build_client_config(&identity, Some(expected_fp.to_owned()))
            .map_err(|e| LanFailure::NotDelivered(network(format!("TLS setup failed: {e}"))))?;
        let connector = TlsConnector::from(cfg);
        let server_name = ServerName::IpAddress(PkiIpAddr::from(addr.ip()));

        let connected = tokio::time::timeout(LAN_TIMEOUT, async {
            let sock = TcpStream::connect(addr).await.map_err(|e| network(format!("LAN unreachable: {e}")))?;
            connector
                .connect(server_name, sock)
                .await
                .map_err(|e| AppError::new(ErrorCode::Blocked, format!("Device certificate check failed: {e}")))
        });
        let mut tls = connected.await.map_err(late).flatten().map_err(LanFailure::NotDelivered)?;
        let answered = tokio::time::timeout(answer_within, async {
            write_frame(&mut tls, &LanEnvelope::Command { command }).await?;
            read_frame::<_, LanReply>(&mut tls).await
        });
        let reply = answered.await.map_err(late).and_then(|r| r.map_err(network)).map_err(LanFailure::NoAnswer)?;
        let _ = tokio::time::timeout(LAN_TIMEOUT, tls.shutdown()).await;

        match reply {
            LanReply::Status { status } => Ok(status),
            LanReply::Error { message } if message == NOT_PAIRED => Err(LanFailure::NotDelivered(AppError::invalid(message))),
            LanReply::Error { message } => Err(LanFailure::Refused(AppError::invalid(message))),
            LanReply::Ok | LanReply::PairChallenge { .. } | LanReply::PairResult { .. } => {
                Err(LanFailure::NoAnswer(network("Unexpected reply".into())))
            }
        }
    }

    // ──────────────────── Zero-Trust Receiver Execution ────────────────────

    pub async fn local_playback_status(&self) -> AppResult<RemotePlaybackStatus> {
        let raw = self.db(|s| s.device_id()).await?;
        let device_id = Uuid::parse_str(&raw).unwrap_or_else(|_| Uuid::nil());
        let (device_name, _) = self.connect_platform_info();
        let pv = self.player_view();
        let state = match pv.snapshot.state {
            nimbus_playback::PlaybackState::Idle => "idle",
            nimbus_playback::PlaybackState::Resolving => "resolving",
            nimbus_playback::PlaybackState::Ready => "ready",
            nimbus_playback::PlaybackState::Buffering => "buffering",
            nimbus_playback::PlaybackState::Playing => "playing",
            nimbus_playback::PlaybackState::Paused => "paused",
            nimbus_playback::PlaybackState::Ended => "ended",
            nimbus_playback::PlaybackState::Failed => "failed",
        };
        let title = pv.now_playing.as_ref().map(|np| match &np.video_title {
            Some(v) => format!("{} — {v}", np.summary.name),
            None => np.summary.name.clone(),
        });
        let position_ms = if pv.snapshot.position_ms > 0 {
            pv.snapshot.position_ms
        } else {
            pv.now_playing.as_ref().map(|_| self.now_playing.lock().as_ref().map(|n| n.position_ms).unwrap_or(0)).unwrap_or(0)
        };
        Ok(RemotePlaybackStatus {
            device_id,
            device_name,
            state: state.into(),
            title,
            position_ms,
            duration_ms: pv.snapshot.duration_ms,
            volume: pv.snapshot.volume,
            muted: pv.snapshot.muted,
            handoff: None,
        })
    }

    /// Execute a validated incoming command from either pinned LAN mTLS or authenticated Sync presence.
    pub(crate) async fn handle_incoming_connect_command(
        self: &Arc<Self>,
        from_device_id: Uuid,
        from_device_name: &str,
        command: ConnectCommand,
    ) -> AppResult<RemotePlaybackStatus> {
        command.validate().map_err(|e| AppError::invalid(e.to_string()))?;
        match command {
            ConnectCommand::Handoff { request } => self.answer_lan_handoff(from_device_id, from_device_name, request).await,
            ConnectCommand::Action { action } => {
                match action {
                    RemoteAction::Pause => {
                        self.pause()?;
                    }
                    RemoteAction::Resume => {
                        self.resume_playback()?;
                    }
                    RemoteAction::Seek { position_ms } => {
                        self.seek(position_ms)?;
                    }
                    RemoteAction::SelectTrack { track_kind, track_id } => match track_kind {
                        TrackKindArg::Audio => {
                            if let Some(id) = track_id {
                                self.select_audio_track(id)?;
                            }
                        }
                        TrackKindArg::Subtitle => {
                            self.select_subtitle_track(track_id)?;
                        }
                    },
                    RemoteAction::Stop => {
                        self.stop().await?;
                    }
                    RemoteAction::SendSearchQuery { query } => {
                        self.emit(AppEvent::RemoteSearch { query });
                    }
                }
                self.local_playback_status().await
            }
            ConnectCommand::RequestStatus => self.local_playback_status().await,
            ConnectCommand::Status { status } => {
                if status.device_id == from_device_id {
                    let awaited = {
                        let rt = self.connect.lock();
                        rt.awaited_handoff.as_ref().filter(|a| a.target == from_device_id).map(|a| a.statuses.clone())
                    };
                    match awaited {
                        // Shown once it is known how the handoff went.
                        Some(statuses) => drop(statuses.send(status.clone())),
                        None => self.set_remote_status(status.clone()),
                    }
                }
                Ok(status)
            }
            ConnectCommand::Ping | ConnectCommand::Pong => self.local_playback_status().await,
        }
    }

    /// Complete a PIN-gated handoff after the user enters the profile PIN on the receiver screen.
    pub async fn connect_accept_pending_handoff(&self, pin: String) -> AppResult<RemotePlaybackStatus> {
        let pending = self
            .connect
            .lock()
            .pending_handoff
            .clone()
            .ok_or_else(|| AppError::not_found("There is no pending handoff waiting for a PIN"))?;
        let status = self.execute_handoff(pending.request, &pending.from_device_name, Some(pin), None).await?;
        self.connect.lock().pending_handoff = None;
        self.emit(AppEvent::ConnectChanged);
        Ok(status)
    }

    /// Zero-trust handoff execution:
    /// 1. Enforces profile PIN lock (never bypasses a locked profile!).
    /// 2. Resolves streams LOCALLY via `self.streams(target)` (enforcing `SafeHttpClient` and `NetworkPolicy`).
    /// 3. Plays via `self.play_from(stream_id, false, Some(position_ms))`.
    /// 4. Applies requested `audio_lang`, `subtitle_lang`, and `sub_delay_ms`.
    ///
    /// `number` is the received handoff this is (see [`handoff`]), which gives way to a newer one.
    async fn execute_handoff(
        &self,
        req: HandoffRequest,
        from_device_name: &str,
        provided_pin: Option<String>,
        number: Option<u64>,
    ) -> AppResult<RemotePlaybackStatus> {
        req.validate().map_err(|e| AppError::invalid(e.to_string()))?;

        // Check profile existence & PIN lock before touching anything!
        let profiles = self.profiles_view_async().await;
        if let Some(target_profile) = profiles.profiles.iter().find(|p| p.id == req.profile_id) {
            let needs_unlock = target_profile.has_pin && (profiles.active_id != target_profile.id || profiles.needs_choice);
            if needs_unlock {
                match provided_pin {
                    Some(pin) => {
                        self.select_profile(&target_profile.id, Some(pin)).await?;
                    }
                    None => {
                        self.connect.lock().pending_handoff =
                            Some(PendingHandoff { request: req.clone(), from_device_name: from_device_name.to_owned() });
                        self.emit(AppEvent::ProfileUnlockRequired {
                            profile_id: target_profile.id.clone(),
                            from_device_name: from_device_name.to_owned(),
                            request: req,
                        });
                        self.emit(AppEvent::ConnectChanged);
                        return Err(AppError::new(ErrorCode::Blocked, "This profile is locked with a PIN on the receiving device"));
                    }
                }
            } else if profiles.active_id != target_profile.id {
                self.select_profile(&target_profile.id, None).await?;
            }
        }

        // Resolve & validate streams strictly locally (never trust a URL from the network!).
        let streams_view = self.streams(req.target.clone()).await?;
        let playable: Vec<_> = streams_view.streams.iter().filter(|s| s.playable).collect();
        let chosen = req
            .binge_group
            .as_deref()
            .and_then(|bg| {
                playable.iter().find(|s| {
                    s.stream.binge_group.as_deref() == Some(bg) && req.provider_hint.as_deref().is_none_or(|ph| s.stream.provider_id == ph)
                })
            })
            .or_else(|| req.binge_group.as_deref().and_then(|bg| playable.iter().find(|s| s.stream.binge_group.as_deref() == Some(bg))))
            .or_else(|| req.provider_hint.as_deref().and_then(|ph| playable.iter().find(|s| s.stream.provider_id == ph)))
            .or_else(|| playable.first())
            .ok_or_else(|| AppError::not_found("No playable source was found on this device for that title"))?;

        let stream_id = chosen.id.clone();
        if number.is_some_and(|n| !self.is_latest_handoff(n)) {
            return Err(AppError::invalid("Another video was sent to this device"));
        }
        self.play_from(&stream_id, false, Some(req.position_ms)).await?;
        self.emit(AppEvent::PlaybackResumed);

        // Best-effort track & subtitle delay application.
        if let Some(delay) = req.sub_delay_ms {
            let _ = self.set_subtitle_delay_async(delay).await;
        }
        let tracks = self.player_view().snapshot.tracks;
        if let Some(audio_lang) = req.audio_lang.as_deref()
            && let Some(t) = tracks.iter().find(|t| t.kind == TrackKind::Audio && lang_matches(t.lang.as_deref(), audio_lang))
        {
            let _ = self.select_audio_track(t.id);
        }
        if let Some(sub_lang) = req.subtitle_lang.as_deref()
            && let Some(t) = tracks.iter().find(|t| t.kind == TrackKind::Subtitle && lang_matches(t.lang.as_deref(), sub_lang))
        {
            let _ = self.select_subtitle_track(Some(t.id));
        }

        self.local_playback_status().await
    }

    // ──────────────────── Transports (LAN TLS + mDNS + Sync SSE) ────────────────────

    async fn start_connect_transports(self: &Arc<Self>) -> AppResult<()> {
        self.connect.lock().stop_transports();

        let identity = self.ensure_connect_identity()?;
        let device_id = self.connect_device_uuid().await?;
        let (device_name, platform) = self.connect_platform_info();

        // 1. Bind mutual-TLS LAN TCP listener.
        let server_cfg = build_server_config(&identity)
            .map_err(|e| AppError::new(ErrorCode::Network, format!("couldn't build Connect TLS config: {e}")))?;
        let listener = TcpListener::bind("0.0.0.0:0")
            .await
            .map_err(|e| AppError::new(ErrorCode::Network, format!("couldn't start Connect listener: {e}")))?;
        let port = listener.local_addr().map_err(|e| AppError::new(ErrorCode::Network, e.to_string()))?.port();
        self.connect.lock().lan_port = Some(port);

        let accept_core = self.clone();
        let acceptor = TlsAcceptor::from(server_cfg);
        let accept_handle = tokio::spawn(async move {
            loop {
                let Ok((sock, peer_addr)) = listener.accept().await else { break };
                let core = accept_core.clone();
                let acceptor = acceptor.clone();
                tokio::spawn(async move {
                    if let Err(e) = handle_lan_connection(core, acceptor, sock, peer_addr).await {
                        tracing::debug!(%peer_addr, error = %e, "Connect LAN connection closed");
                    }
                });
            }
        })
        .abort_handle();
        self.connect.lock().tasks.push(accept_handle);

        // 2. Start mDNS advertiser & browser for `_nimbus-remote._tcp.local.`.
        if let Ok(daemon) = ServiceDaemon::new() {
            let instance_name = format!("nimbus-{}", &device_id.simple().to_string()[..12]);
            let mut props = HashMap::new();
            props.insert("id".to_owned(), device_id.to_string());
            props.insert("name".to_owned(), device_name.clone());
            props.insert("plat".to_owned(), platform.clone());
            props.insert("fp".to_owned(), identity.fingerprint.clone());
            props.insert("proto".to_owned(), CONNECT_PROTOCOL.to_owned());

            let fullname = if let Ok(info) = advertisement(&instance_name, port, props) {
                let f = info.get_fullname().to_owned();
                if let Err(e) = daemon.register(info) {
                    tracing::warn!("mDNS register failed: {e}");
                }
                Some(f)
            } else {
                None
            };

            if let Ok(receiver) = daemon.browse(CONNECT_MDNS_SERVICE_TYPE) {
                let mdns_core = self.clone();
                let mdns_handle = tokio::spawn(async move {
                    let mut fullname_to_id: HashMap<String, Uuid> = HashMap::new();
                    loop {
                        let Ok(ev) = receiver.recv_async().await else { break };
                        match ev {
                            ServiceEvent::ServiceResolved(info) => {
                                let Some(id_str) = info.txt_properties.get_property_val_str("id") else { continue };
                                let Ok(peer_id) = Uuid::parse_str(id_str) else { continue };
                                if peer_id == device_id {
                                    continue;
                                }
                                let Some(addr_ip) = info.get_addresses_v4().into_iter().find(|a| !a.is_loopback()) else { continue };
                                let Some(fp) = info.txt_properties.get_property_val_str("fp") else { continue };
                                if fp.len() != 64 {
                                    continue;
                                }
                                let name = info.txt_properties.get_property_val_str("name").unwrap_or("Nimbus Device").to_owned();
                                let plat = info.txt_properties.get_property_val_str("plat").unwrap_or("unknown").to_owned();
                                let peer = LanPeer {
                                    device_id: peer_id,
                                    device_name: name,
                                    platform: plat,
                                    fingerprint: fp.to_ascii_lowercase(),
                                    addr: SocketAddr::new(IpAddr::V4(addr_ip), info.port),
                                };
                                fullname_to_id.insert(info.fullname.clone(), peer_id);
                                mdns_core.connect.lock().lan_peers.insert(peer_id, peer);
                                mdns_core.emit(AppEvent::ConnectChanged);
                            }
                            ServiceEvent::ServiceRemoved(_, fullname) => {
                                if let Some(id) = fullname_to_id.remove(&fullname) {
                                    mdns_core.connect.lock().lan_peers.remove(&id);
                                    mdns_core.emit(AppEvent::ConnectChanged);
                                }
                            }
                            _ => {}
                        }
                    }
                })
                .abort_handle();
                let mut rt = self.connect.lock();
                rt.mdns = Some(daemon);
                rt.mdns_fullname = fullname;
                rt.tasks.push(mdns_handle);
            } else {
                let _ = daemon.shutdown();
            }
        } else {
            tracing::warn!("mDNS unavailable; Nimbus Connect remote sync presence will still work if signed in");
        }

        // 3. Start Sync presence SSE loop (connects only when signed in to a sync server).
        let sse_core = self.clone();
        let sse_handle = tokio::spawn(async move {
            run_presence_loop(sse_core).await;
        })
        .abort_handle();
        self.connect.lock().tasks.push(sse_handle);

        Ok(())
    }
}

async fn handle_lan_connection(core: Arc<AppCore>, acceptor: TlsAcceptor, sock: TcpStream, _peer_addr: SocketAddr) -> Result<(), String> {
    let mut tls = tokio::time::timeout(LAN_TIMEOUT, acceptor.accept(sock))
        .await
        .map_err(|_| "handshake timeout".to_owned())?
        .map_err(|e| format!("TLS accept failed: {e}"))?;
    let peer_fp = peer_cert_fingerprint_from_conn(tls.get_ref().1).ok_or_else(|| "missing client certificate".to_owned())?;
    let envelope: LanEnvelope = tokio::time::timeout(LAN_TIMEOUT, read_frame(&mut tls)).await.map_err(|_| "read timeout".to_owned())??;

    let reply = match envelope {
        LanEnvelope::Pair {} => {
            // An older version has just sent the code itself, to whoever it was talking to: that code is spent.
            core.connect.lock().pairing = None;
            core.emit(AppEvent::ConnectChanged);
            pair_refused(&core, UPDATE_OTHER_DEVICE).await
        }
        LanEnvelope::PairStart { hello } => handle_lan_pair(&core, &mut tls, hello, &peer_fp).await,
        LanEnvelope::PairFinish { .. } => LanReply::Error { message: "Pairing wasn't started".into() },
        LanEnvelope::Command { command } => {
            // Strict pinned-certificate authentication: unpinned clients are ALWAYS rejected.
            let fp_lookup = peer_fp.clone();
            let paired = core.db(move |s| s.paired_device_by_fingerprint(&fp_lookup)).await.ok().flatten();
            let Some(pin) = paired else {
                let _ = write_frame(&mut tls, &LanReply::Error { message: NOT_PAIRED.into() }).await;
                let _ = tls.shutdown().await;
                return Err("unpaired client rejected".into());
            };
            let from_id = Uuid::parse_str(&pin.device_id).unwrap_or_else(|_| Uuid::nil());
            let from_name = pin.device_name.clone();
            match core.handle_incoming_connect_command(from_id, &from_name, command).await {
                Ok(status) => LanReply::Status { status },
                Err(e) => LanReply::Error { message: e.message },
            }
        }
    };
    let _ = tokio::time::timeout(LAN_TIMEOUT, write_frame(&mut tls, &reply)).await;
    let _ = tls.shutdown().await;
    Ok(())
}

async fn pair_refused(core: &Arc<AppCore>, why: &str) -> LanReply {
    let (device_name, platform) = core.connect_platform_info();
    let device_id = core.connect_device_uuid().await.unwrap_or_else(|_| Uuid::nil());
    LanReply::PairResult { result: PairResult { accepted: false, device_id, device_name, platform, error: Some(why.to_owned()) } }
}

/// Take one of the code's attempts. Counted before anything is answered, so hung-up and parallel tries count too.
fn take_pair_attempt(core: &AppCore) -> Result<String, &'static str> {
    let mut rt = core.connect.lock();
    let Some(active) = rt.pairing.as_mut() else { return Err("Pairing isn't active on this device") };
    if Utc::now() >= active.expires_at {
        rt.pairing = None;
        return Err("Pairing code expired");
    }
    if active.attempts >= MAX_PAIR_ATTEMPTS {
        rt.pairing = None;
        return Err("Too many wrong pairing codes; generate a new code");
    }
    active.attempts += 1;
    Ok(active.code.clone())
}

/// After a try that failed: drop the code if that was its last attempt.
fn drop_spent_code(core: &AppCore, code: &str) {
    let spent = {
        let mut rt = core.connect.lock();
        let spent = rt.pairing.as_ref().is_some_and(|p| p.code == code && p.attempts >= MAX_PAIR_ATTEMPTS);
        if spent {
            rt.pairing = None;
        }
        spent
    };
    if spent {
        core.emit(AppEvent::ConnectChanged);
    }
}

async fn handle_lan_pair(
    core: &Arc<AppCore>,
    tls: &mut tokio_rustls::server::TlsStream<TcpStream>,
    hello: PairHello,
    peer_fp: &str,
) -> LanReply {
    let Ok(identity) = core.ensure_connect_identity() else { return pair_refused(core, "Pairing isn't available").await };
    let code = match take_pair_attempt(core) {
        Ok(code) => code,
        Err(why) => return pair_refused(core, why).await,
    };
    let bound = pairing::Bound { client: peer_fp, server: &identity.fingerprint };
    let proved = match pairing::respond(&code, bound, &hello.request) {
        Some((showing, reply)) => {
            let sent = write_frame(tls, &LanReply::PairChallenge { reply }).await.is_ok();
            let answer = tokio::time::timeout(LAN_TIMEOUT, read_frame::<_, LanEnvelope>(tls)).await;
            sent && matches!(answer, Ok(Ok(LanEnvelope::PairFinish { proof })) if showing.verify(bound, &proof))
        }
        None => false,
    };
    if !proved {
        drop_spent_code(core, &code);
        return pair_refused(core, WRONG_CODE).await;
    }
    // One device per code: it may have been used or replaced while this exchange was under way.
    let unused = {
        let mut rt = core.connect.lock();
        let unused = rt.pairing.as_ref().is_some_and(|p| p.code == code);
        if unused {
            rt.pairing = None;
        }
        unused
    };
    if !unused {
        return pair_refused(core, "That code has already been used").await;
    }
    let (self_name, self_platform) = core.connect_platform_info();
    let self_id = core.connect_device_uuid().await.unwrap_or_else(|_| Uuid::nil());

    let safe_name: String = hello.device_name.chars().filter(|c| !c.is_control()).take(100).collect();
    let safe_platform: String = hello.platform.chars().filter(|c| !c.is_control()).take(40).collect();
    let row = PairedDeviceRow {
        device_id: hello.device_id.to_string(),
        device_name: if safe_name.trim().is_empty() { "Nimbus Device".into() } else { safe_name },
        platform: if safe_platform.trim().is_empty() { "unknown".into() } else { safe_platform },
        cert_fingerprint: peer_fp.to_ascii_lowercase(),
        paired_at: String::new(),
        last_seen_at: String::new(),
    };
    if let Err(e) = core.db(move |s| s.upsert_paired_device(&row)).await {
        return LanReply::PairResult {
            result: PairResult {
                accepted: false,
                device_id: self_id,
                device_name: self_name,
                platform: self_platform,
                error: Some(e.message),
            },
        };
    }
    core.emit(AppEvent::ConnectChanged);
    LanReply::PairResult {
        result: PairResult { accepted: true, device_id: self_id, device_name: self_name, platform: self_platform, error: None },
    }
}

/// Whether there is any point in a presence stream: only signed in, and with a network, is there a server to talk to.
struct PresenceWanted {
    signed_in: watch::Receiver<bool>,
    online: watch::Receiver<bool>,
}

impl PresenceWanted {
    fn new(core: &AppCore) -> Self {
        Self { signed_in: core.sync_signed_in.subscribe(), online: core.online.subscribe() }
    }

    fn now(&self) -> bool {
        *self.signed_in.borrow() && *self.online.borrow()
    }

    /// Wait until [`Self::now`] is `wanted`.
    async fn becomes(&mut self, wanted: bool) {
        while self.now() != wanted {
            let told = tokio::select! {
                told = self.signed_in.changed() => told,
                told = self.online.changed() => told,
            };
            if told.is_err() {
                std::future::pending::<()>().await; // the app is closing: nothing will change any more
            }
        }
    }

    /// `work`, given up as soon as the stream isn't wanted any more (`None`).
    async fn while_wanted<T>(&mut self, work: impl Future<Output = T>) -> Option<T> {
        tokio::select! {
            done = work => Some(done),
            () = self.becomes(false) => None,
        }
    }
}

/// How long to wait before the next try, longer after each failed one.
fn presence_retry(attempt: u32) -> Duration {
    (PRESENCE_RETRY_BASE * 2u32.saturating_pow(attempt.min(4))).min(PRESENCE_RETRY_MAX)
}

/// Keeps the presence stream open while signed in and online, and sleeps until told otherwise when not.
pub(crate) async fn run_presence_loop(core: Arc<AppCore>) {
    let mut wanted = PresenceWanted::new(&core);
    let mut attempt = 0u32;
    loop {
        if !wanted.now() {
            wanted.becomes(true).await;
            attempt = 0;
        }
        let auth = core.connect_sync_auth().await;
        let Ok((info, token, dev_id)) = auth else {
            wanted.while_wanted(tokio::time::sleep(Duration::from_secs(15))).await;
            continue;
        };
        let client = core.connect_sync_client();
        let Some(opened) = wanted.while_wanted(client.open_presence_stream(&info, &token, dev_id)).await else { continue };
        let opened = match opened {
            Err(nimbus_sync_client::SyncError::Unauthorized) => match core.connect_sync_auth_refresh().await {
                Ok((info, token, dev_id)) => {
                    let Some(opened) = wanted.while_wanted(client.open_presence_stream(&info, &token, dev_id)).await else { continue };
                    opened
                }
                Err(_) => {
                    wanted.while_wanted(tokio::time::sleep(Duration::from_secs(30))).await;
                    continue;
                }
            },
            other => other,
        };
        let Ok(res) = opened else {
            wanted.while_wanted(tokio::time::sleep(presence_retry(attempt))).await;
            attempt += 1;
            continue;
        };

        attempt = 0;
        let started = Instant::now();
        let byte_stream = futures::TryStreamExt::map_err(res.bytes_stream(), std::io::Error::other);
        let mut lines = BufReader::new(tokio_util_reader(byte_stream)).lines();
        // Only the wait for the next line is given up, never a command being carried out.
        while let Some(Ok(Some(line))) = wanted.while_wanted(lines.next_line()).await {
            let Some(data) = parse_sse_data(&line) else { continue };
            let Ok(event) = serde_json::from_str::<PresenceEvent>(data) else { continue };
            match event {
                PresenceEvent::Devices { devices } => {
                    let mut rt = core.connect.lock();
                    rt.sync_peers = devices.into_iter().filter(|d| d.device_id != dev_id).map(|d| (d.device_id, d)).collect();
                    drop(rt);
                    core.emit(AppEvent::ConnectChanged);
                }
                PresenceEvent::Command { from_device_id, from_device_name, command } => {
                    let command = *command;
                    if let ConnectCommand::Handoff { request } = command {
                        // Finding sources takes a while; remote control and the device list go on meanwhile.
                        let core = core.clone();
                        tokio::spawn(async move { core.answer_relayed_handoff(from_device_id, &from_device_name, request).await });
                        continue;
                    }
                    let reply_status = core.handle_incoming_connect_command(from_device_id, &from_device_name, command.clone()).await;
                    if let Ok(status) = reply_status
                        && !matches!(command, ConnectCommand::Status { .. } | ConnectCommand::Ping | ConnectCommand::Pong)
                        && let Ok((i, t, d)) = core.connect_sync_auth().await
                    {
                        let _ = client
                            .send_presence_command(
                                &i,
                                &t,
                                d,
                                &PresenceCommandRequest { target_device_id: from_device_id, command: ConnectCommand::Status { status } },
                            )
                            .await;
                    }
                }
                PresenceEvent::Ping => {}
            }
        }
        core.connect.lock().sync_peers.clear();
        core.emit(AppEvent::ConnectChanged);
        if started.elapsed() < Duration::from_secs(10) {
            attempt = attempt.saturating_add(1);
        }
        wanted.while_wanted(tokio::time::sleep(presence_retry(attempt))).await;
    }
}

/// Minimal AsyncRead adapter over a reqwest `bytes_stream` (avoids adding `tokio-util`).
struct ByteStreamReader<S> {
    stream: S,
    buf: bytes::Bytes,
}

fn tokio_util_reader<S>(stream: S) -> ByteStreamReader<S> {
    ByteStreamReader { stream, buf: bytes::Bytes::new() }
}

impl<S> tokio::io::AsyncRead for ByteStreamReader<S>
where
    S: futures::Stream<Item = Result<bytes::Bytes, std::io::Error>> + Unpin,
{
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        out: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        use std::task::Poll;
        loop {
            if !self.buf.is_empty() {
                let n = self.buf.len().min(out.remaining());
                out.put_slice(&self.buf.split_to(n));
                return Poll::Ready(Ok(()));
            }
            match std::pin::Pin::new(&mut self.stream).poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) => {
                    if chunk.is_empty() {
                        continue;
                    }
                    self.buf = chunk;
                }
                Poll::Ready(Some(Err(e))) => return Poll::Ready(Err(e)),
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Pending => return Poll::Pending,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::{MediaId, MediaType, PlayableRef};

    fn iface(name: &str, ip: [u8; 4], prefixlen: u8, is_p2p: bool) -> if_addrs::Interface {
        let netmask = Ipv4Addr::from(u32::MAX.checked_shl(32 - u32::from(prefixlen)).unwrap_or(0));
        if_addrs::Interface {
            name: name.into(),
            addr: if_addrs::IfAddr::V4(if_addrs::Ifv4Addr { ip: ip.into(), netmask, prefixlen, broadcast: None }),
            index: None,
            oper_status: if_addrs::IfOperStatus::Up,
            is_p2p,
            #[cfg(windows)]
            adapter_name: String::new(),
        }
    }

    #[test]
    fn the_pairing_address_is_the_home_network_not_the_vpn() {
        let vpn = iface("wgpia0", [10, 130, 19, 166], 32, false);
        let tunnel = iface("tun0", [10, 8, 0, 2], 24, true);
        let hyper_v = iface("vEthernet (Default Switch)", [172, 17, 160, 1], 20, false);
        let unplugged = iface("Wi-Fi", [169, 254, 194, 191], 16, false);
        let loopback = iface("lo", [127, 0, 0, 1], 8, false);
        let lan = iface("Ethernet", [192, 168, 68, 53], 22, false);
        let all = [vpn.clone(), tunnel, hyper_v, unplugged.clone(), loopback.clone(), lan];
        assert_eq!(lan_ipv4_of(&all), Some([192, 168, 68, 53].into()));
        assert_eq!(lan_ipv4_of(&[loopback.clone(), vpn]), Some([10, 130, 19, 166].into()), "better than nothing");
        assert_eq!(lan_ipv4_of(&[unplugged, loopback]), None);
    }

    #[test]
    fn the_announcement_follows_the_networks_instead_of_fixing_one_address() {
        let info = advertisement("nimbus-abc", 4242, HashMap::from([("id".to_owned(), "x".to_owned())])).unwrap();
        assert!(info.is_addr_auto() && info.get_addresses().is_empty());
        assert_eq!((info.get_port(), info.get_hostname()), (4242, "nimbus-abc.local."));
    }

    #[tokio::test]
    async fn offline_lan_pairing_pins_certs_and_rejects_unpaired_or_wrong_code() {
        let tv = crate::profiles::tests::core().await;
        let phone = crate::profiles::tests::core().await;

        let tv_status = tv.connect_set_enabled(true).await.unwrap();
        let tv_port = tv_status.lan_port.expect("LAN listener port");
        let tv_addr = SocketAddr::from(([127, 0, 0, 1], tv_port));

        let session = tv.connect_pair_start().await.unwrap();
        assert_eq!(session.code.len(), 6);
        assert!(!session.qr.is_empty());

        // Wrong code is rejected.
        let bad_code = if session.code == "000000" { "111111".to_owned() } else { "000000".to_owned() };
        assert!(phone.pair_with_addr(tv_addr, Some(tv_status.cert_fingerprint.clone()), bad_code).await.is_err());

        // Unpaired command is rejected even with valid server cert pin.
        let unpaired_cmd = phone.send_lan_command(tv_addr, &tv_status.cert_fingerprint, ConnectCommand::RequestStatus).await;
        assert!(unpaired_cmd.is_err(), "unpaired peer must be rejected");

        // Correct 6-digit code pairs & pins BOTH sides.
        let paired = phone.pair_with_addr(tv_addr, Some(tv_status.cert_fingerprint.clone()), session.code).await.unwrap();
        assert_eq!(paired.device_id, tv_status.device_id);
        assert_eq!(paired.cert_fingerprint, tv_status.cert_fingerprint);
        assert_eq!(tv.db(|s| s.list_paired_devices()).await.unwrap().len(), 1);

        // Now pinned mTLS command succeeds!
        let status = phone.send_lan_command(tv_addr, &tv_status.cert_fingerprint, ConnectCommand::RequestStatus).await.unwrap();
        assert_eq!(status.device_id, tv_status.device_id);
        assert_eq!(status.state, "idle");

        // Unpairing revokes access immediately.
        tv.connect_unpair(phone.connect_device_uuid().await.unwrap()).await.unwrap();
        assert!(
            phone.send_lan_command(tv_addr, &tv_status.cert_fingerprint, ConnectCommand::RequestStatus).await.is_err(),
            "unpaired peer must lose access immediately"
        );

        tv.connect_shutdown();
        phone.connect_shutdown();
    }

    /// Someone on the LAN advertises the TV's device id with their own certificate, so the phone connects to them.
    #[tokio::test]
    async fn an_impostor_cannot_use_what_the_phone_sends_to_pair_with_the_tv() {
        let tv = crate::profiles::tests::core().await;
        let phone = crate::profiles::tests::core().await;
        let attacker = crate::profiles::tests::core().await;

        let tv_status = tv.connect_set_enabled(true).await.unwrap();
        let tv_addr = SocketAddr::from(([127, 0, 0, 1], tv_status.lan_port.expect("LAN listener port")));
        let code = tv.connect_pair_start().await.unwrap().code;

        let fake = DeviceIdentity::generate("Living room TV").unwrap();
        let acceptor = TlsAcceptor::from(build_server_config(&fake).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fake_addr = listener.local_addr().unwrap();
        let heard = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let mut tls = acceptor.accept(sock).await.unwrap();
            read_frame::<_, serde_json::Value>(&mut tls).await.unwrap()
        });

        // The attacker hangs up after listening, so this fails either way.
        let _ = phone.pair_with_addr(fake_addr, Some(fake.fingerprint.clone()), code.clone()).await;
        let heard = heard.await.unwrap().to_string();
        if heard.contains(&code) {
            let _ = attacker.pair_with_addr(tv_addr, Some(tv_status.cert_fingerprint.clone()), code).await;
        }

        let paired = tv.db(|s| s.list_paired_devices()).await.unwrap();
        tv.connect_shutdown();
        assert!(paired.is_empty(), "the attacker paired with the TV using the code the phone sent: {heard}");
    }

    pub(super) async fn showing_tv() -> (Arc<AppCore>, SocketAddr, String) {
        let tv = crate::profiles::tests::core().await;
        let status = tv.connect_set_enabled(true).await.unwrap();
        (tv, SocketAddr::from(([127, 0, 0, 1], status.lan_port.unwrap())), status.cert_fingerprint)
    }

    fn wrong(code: &str) -> String {
        if code == "000000" { "111111".into() } else { "000000".into() }
    }

    #[tokio::test]
    async fn a_code_is_good_for_five_tries() {
        let (tv, addr, fp) = showing_tv().await;
        let phone = crate::profiles::tests::core().await;
        let code = tv.connect_pair_start().await.unwrap().code;
        for _ in 0..MAX_PAIR_ATTEMPTS {
            assert!(phone.pair_with_addr(addr, Some(fp.clone()), wrong(&code)).await.is_err());
        }
        assert!(phone.pair_with_addr(addr, Some(fp), code).await.is_err(), "the right code is too late");
        assert!(tv.db(|s| s.list_paired_devices()).await.unwrap().is_empty());
        tv.connect_shutdown();
    }

    #[tokio::test]
    async fn the_fifth_try_can_still_succeed() {
        let (tv, addr, fp) = showing_tv().await;
        let phone = crate::profiles::tests::core().await;
        let code = tv.connect_pair_start().await.unwrap().code;
        for _ in 1..MAX_PAIR_ATTEMPTS {
            assert!(phone.pair_with_addr(addr, Some(fp.clone()), wrong(&code)).await.is_err());
        }
        phone.pair_with_addr(addr, Some(fp), code).await.unwrap();
        tv.connect_shutdown();
    }

    #[tokio::test]
    async fn an_older_device_entering_the_code_is_refused_and_the_code_dropped() {
        let (tv, addr, fp) = showing_tv().await;
        let code = tv.connect_pair_start().await.unwrap().code;
        let old = DeviceIdentity::generate("Old phone").unwrap();
        let (cfg, _) = build_client_config(&old, Some(fp)).unwrap();
        let sock = TcpStream::connect(addr).await.unwrap();
        let mut tls = TlsConnector::from(cfg).connect(ServerName::IpAddress(PkiIpAddr::from(addr.ip())), sock).await.unwrap();
        let hello = serde_json::json!({"deviceId": Uuid::new_v4(), "deviceName": "Old", "platform": "android", "code": code});
        write_frame(&mut tls, &serde_json::json!({"type": "pair", "hello": hello})).await.unwrap();
        let LanReply::PairResult { result } = read_frame(&mut tls).await.unwrap() else { panic!("expected a refusal") };
        assert!(!result.accepted && result.error.as_deref() == Some(UPDATE_OTHER_DEVICE));
        assert!(tv.connect_status().await.unwrap().pairing.is_none());
        assert!(tv.db(|s| s.list_paired_devices()).await.unwrap().is_empty());
        tv.connect_shutdown();
    }

    #[tokio::test]
    async fn an_older_device_showing_the_code_is_never_sent_it() {
        let phone = crate::profiles::tests::core().await;
        let old = DeviceIdentity::generate("Old TV").unwrap();
        let acceptor = TlsAcceptor::from(build_server_config(&old).unwrap());
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        // It can't decode the new message, so it hangs up.
        let heard = tokio::spawn(async move {
            let (sock, _) = listener.accept().await.unwrap();
            let mut tls = acceptor.accept(sock).await.unwrap();
            read_frame::<_, serde_json::Value>(&mut tls).await.unwrap()
        });
        let err = phone.pair_with_addr(addr, Some(old.fingerprint.clone()), "482913".into()).await.unwrap_err();
        assert_eq!(err.message, UPDATE_OTHER_DEVICE);
        assert!(!heard.await.unwrap().to_string().contains("482913"));
    }

    #[tokio::test]
    async fn handoff_enforces_profile_pin_and_resolves_locally() {
        let mock_addr =
            nimbus_test_fixtures::spawn("127.0.0.1:0".parse().unwrap(), nimbus_test_fixtures::default_media_path()).await.unwrap();
        let tv = crate::profiles::tests::core().await;
        tv.approve_host(&mock_addr.to_string()).await.unwrap();
        tv.install_provider(&format!("http://{mock_addr}/stremio/manifest.json")).await.unwrap();

        // Create a PIN-locked adult profile while default profile is active.
        let locked = tv.create_profile("Adults", None, Some("4321".into())).await.unwrap();
        let mut rx = tv.subscribe();

        let handoff = HandoffRequest {
            profile_id: locked.id.clone(),
            target: PlayableRef { media_type: MediaType::Movie, id: MediaId::from_stremio("nmock:1").unwrap(), video_id: None },
            provider_hint: None,
            binge_group: None,
            position_ms: 15_000,
            audio_lang: None,
            subtitle_lang: None,
            sub_delay_ms: None,
            handoff_id: None,
        };

        // Incoming handoff to PIN-locked profile MUST be blocked and emit ProfileUnlockRequired!
        let err = tv
            .handle_incoming_connect_command(Uuid::new_v4(), "Phone", ConnectCommand::Handoff { request: handoff.clone() })
            .await
            .unwrap_err();
        assert_eq!(err.code, ErrorCode::Blocked);

        let mut saw_prompt = false;
        while let Ok(ev) = rx.try_recv() {
            if matches!(ev, AppEvent::ProfileUnlockRequired { ref profile_id, .. } if profile_id == &locked.id) {
                saw_prompt = true;
            }
        }
        assert!(saw_prompt, "receiver must emit ProfileUnlockRequired instead of bypassing PIN");

        // Wrong PIN fails.
        assert!(tv.connect_accept_pending_handoff("0000".into()).await.is_err());

        // Correct PIN unlocks profile, resolves streams locally via SafeHttpClient, and starts playback!
        let status = tv.connect_accept_pending_handoff("4321".into()).await.unwrap();
        assert_eq!(tv.profiles_view().active_id, locked.id);
        assert_eq!(status.position_ms, 15_000);

        tv.stop().await.unwrap();
    }

    #[tokio::test]
    async fn connect_devices_deduplicates_lan_and_sync_presence() {
        let core = crate::profiles::tests::core().await;
        let peer_id = Uuid::new_v4();
        {
            let mut rt = core.connect.lock();
            rt.lan_peers.insert(
                peer_id,
                LanPeer {
                    device_id: peer_id,
                    device_name: "Living TV".into(),
                    platform: "android-tv".into(),
                    fingerprint: "aa".repeat(32),
                    addr: SocketAddr::from(([192, 168, 1, 50], 9999)),
                },
            );
            rt.sync_peers.insert(peer_id, PresenceDevice { device_id: peer_id, name: "Living TV".into(), platform: "android-tv".into() });
        }
        let list = core.connect_devices().await.unwrap();
        assert_eq!(list.len(), 1, "LAN and Sync entries for the same device_id must merge");
        assert!(list[0].lan_reachable && list[0].sync_online);
    }
}
