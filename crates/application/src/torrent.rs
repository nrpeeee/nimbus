//! The seam between playback and a torrent engine. The engine lives in its own
//! crate (`nimbus-torrent`, behind a build feature) and registers itself with
//! [`AppCore::set_torrent_backend`](crate::AppCore::set_torrent_backend);
//! without one, torrent sources are listed but marked unplayable.

use crate::TorrentProfile;
use futures::future::BoxFuture;
use std::net::IpAddr;
use std::time::Duration;

/// Lightweight identity snapshot of a bound network adapter at engine startup.
///
/// On Windows, WireGuard and other VPN tunnels recreate the interface with a new
/// `if_index` and/or IP address on disconnect/reconnect. Comparing the startup
/// fingerprint against live OS state lets `AppCore` detect stale sessions and
/// automatically restart the torrent engine on the fresh adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdapterFingerprint {
    /// Sorted, deduplicated OS interface indices for the bound adapter.
    pub if_indices: Vec<u32>,
    /// Sorted, deduplicated active unicast IPv4/IPv6 addresses for the bound adapter.
    pub ips: Vec<IpAddr>,
}

/// Live health of a [`TorrentBackend`]'s bound network adapter compared against its startup fingerprint.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdapterHealth {
    /// Not bound to a specific adapter, or the bound adapter's identity matches startup.
    Healthy,
    /// The bound adapter is currently missing or has no active IP addresses.
    Disconnected { adapter: String },
    /// The bound adapter is up, but its OS interface index and/or IP addresses changed since startup.
    Changed { adapter: String },
    /// The system couldn't list its adapters, so nothing is known.
    Unknown,
}

/// Compare a bound adapter's startup fingerprint against its current live fingerprint.
pub fn compare_adapter_fingerprint(
    adapter: &str,
    recorded: Option<&AdapterFingerprint>,
    current: Option<&AdapterFingerprint>,
) -> AdapterHealth {
    match (recorded, current) {
        (_, None) => AdapterHealth::Disconnected { adapter: adapter.to_owned() },
        // Only what the engine started with going away matters; added addresses (rotating IPv6) don't.
        (Some(old), Some(new))
            if old.if_indices.iter().all(|i| new.if_indices.contains(i)) && old.ips.iter().all(|ip| new.ips.contains(ip)) =>
        {
            AdapterHealth::Healthy
        }
        (Some(_), Some(_)) | (None, Some(_)) => AdapterHealth::Changed { adapter: adapter.to_owned() },
    }
}

#[derive(Debug, Clone)]
pub struct TorrentRequest {
    /// 40 hex characters.
    pub info_hash: String,
    /// Which file of the torrent to play, when the add-on says; otherwise the engine picks the main video.
    pub file_idx: Option<u32>,
    pub trackers: Vec<String>,
    pub profile: TorrentProfile,
    /// Optional peer-discovery/initialization deadline override (used for faster failover when alternatives exist).
    pub open_timeout: Option<Duration>,
    /// Optional torrent cache budget in bytes. `None` = Auto (bounded ring buffer when disk space is tight),
    /// `Some(0)` = Full file required, `Some(b)` = bounded ring buffer capped at `b` bytes.
    pub cache_budget_bytes: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct TorrentStream {
    /// A loopback HTTP address the player can open and seek in.
    pub url: String,
    pub title: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SwarmStats {
    /// Connected live peers in the active swarm.
    pub connected_peers: u32,
    /// Total peers discovered for the active torrent.
    pub seen_peers: u32,
    /// Live BitTorrent swarm download rate in bytes per second.
    pub download_bytes_per_sec: u64,
}

/// Starts the engine when it is first needed. The shell supplies one instead of starting an engine at launch,
/// because the engine costs threads and memory even when nobody is using torrents.
pub type TorrentFactory = std::sync::Arc<dyn Fn() -> BoxFuture<'static, Result<std::sync::Arc<dyn TorrentBackend>, String>> + Send + Sync>;

pub trait TorrentBackend: Send + Sync {
    /// Start streaming one file. What was open before keeps serving, so the player can carry on with it while this
    /// one looks for peers (and if this fails, nothing is lost); [`finish_switch`](Self::finish_switch) removes it.
    fn open<'a>(&'a self, request: TorrentRequest) -> BoxFuture<'a, Result<TorrentStream, String>>;
    /// Give up on an `open` still under way (its future then returns an error soon after, having cleaned up its own
    /// torrent). What is playing is left alone. Cancel this way rather than by dropping the future.
    fn cancel_open(&self) {}
    /// Free bytes in the torrent cache directory, if known. Queries the filesystem; call via `spawn_blocking`.
    fn free_disk_bytes(&self) -> Option<u64> {
        None
    }
    /// Live swarm statistics for the currently playing torrent, if any. Non-blocking.
    fn swarm_stats(&self) -> Option<SwarmStats> {
        None
    }
    /// Re-check the bound network adapter (if any) against the identity recorded when the engine started.
    /// Queries OS network interfaces; callers should run this via `spawn_blocking`.
    fn check_bound_adapter(&self) -> AdapterHealth {
        AdapterHealth::Healthy
    }
    /// Cut all network traffic right away, ahead of [`shutdown`](Self::shutdown)'s cleanup.
    fn halt<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    /// The player has switched to the stream the last `open` returned: clean up the one it replaced.
    fn finish_switch<'a>(&'a self) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
    /// Stop everything (the playing torrent and any not yet cleaned up) and delete the data.
    fn close<'a>(&'a self) -> BoxFuture<'a, ()>;
    /// Stop all torrents and completely shut down the underlying engine/session so a fresh
    /// engine can be lazily re-initialized with new network settings without restarting Nimbus.
    fn shutdown<'a>(&'a self) -> BoxFuture<'a, ()> {
        self.close()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn fp(if_indices: &[u32], ips: &[IpAddr]) -> AdapterFingerprint {
        AdapterFingerprint { if_indices: if_indices.to_vec(), ips: ips.to_vec() }
    }

    #[test]
    fn compare_adapter_fingerprint_detects_healthy_changed_and_disconnected() {
        let ip_a = IpAddr::V4(Ipv4Addr::new(10, 126, 4, 145));
        let ip_b = IpAddr::V4(Ipv4Addr::new(10, 126, 9, 201));
        let ip_v6 = IpAddr::V6("fd00::10".parse::<Ipv6Addr>().unwrap());

        let initial = fp(&[42], &[ip_a]);

        // Unchanged index and IP -> Healthy.
        assert_eq!(compare_adapter_fingerprint("wgpia0", Some(&initial), Some(&fp(&[42], &[ip_a]))), AdapterHealth::Healthy);

        // Windows WireGuard reconnect with new if_index (same IP) -> Changed.
        assert_eq!(
            compare_adapter_fingerprint("wgpia0", Some(&initial), Some(&fp(&[47], &[ip_a]))),
            AdapterHealth::Changed { adapter: "wgpia0".into() }
        );

        // Reconnect with new IP (same if_index) -> Changed.
        assert_eq!(
            compare_adapter_fingerprint("wgpia0", Some(&initial), Some(&fp(&[42], &[ip_b]))),
            AdapterHealth::Changed { adapter: "wgpia0".into() }
        );

        // Reconnect with added IPv6 address -> Changed.
        assert_eq!(compare_adapter_fingerprint("wgpia0", Some(&initial), Some(&fp(&[42], &[ip_a, ip_v6]))), AdapterHealth::Healthy);
        // ...but one the engine started with going away is a change.
        let both = fp(&[42], &[ip_a, ip_v6]);
        assert_eq!(
            compare_adapter_fingerprint("wgpia0", Some(&both), Some(&fp(&[42], &[ip_a, ip_b]))),
            AdapterHealth::Changed { adapter: "wgpia0".into() }
        );

        // Adapter missing / down -> Disconnected.
        assert_eq!(compare_adapter_fingerprint("wgpia0", Some(&initial), None), AdapterHealth::Disconnected { adapter: "wgpia0".into() });

        // No recorded startup fingerprint, adapter now active -> Changed (forces fresh bind).
        assert_eq!(compare_adapter_fingerprint("wgpia0", None, Some(&initial)), AdapterHealth::Changed { adapter: "wgpia0".into() });

        // Neither recorded nor live -> Disconnected.
        assert_eq!(compare_adapter_fingerprint("wgpia0", None, None), AdapterHealth::Disconnected { adapter: "wgpia0".into() });
    }
}
