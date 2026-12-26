//! The seam between playback and a torrent engine. The engine lives in its own
//! crate (`nimbus-torrent`, behind a build feature) and registers itself with
//! [`AppCore::set_torrent_backend`](crate::AppCore::set_torrent_backend);
//! without one, torrent sources are listed but marked unplayable.

use crate::TorrentProfile;
use futures::future::BoxFuture;
use std::time::Duration;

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
