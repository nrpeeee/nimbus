//! Torrent streaming for the desktop and Android TV apps.
//!
//! [`TorrentEngine`] (feature `engine`) runs a BitTorrent session and serves one
//! file of one torrent over HTTP on `127.0.0.1`, with range requests, so mpv can
//! play and seek it like any other URL. Only the pieces being watched (and read
//! ahead) are fetched first. Data lives in a cache folder that is emptied at
//! start-up and whenever playback stops.

pub mod http;

#[cfg(feature = "engine")]
mod disk;
#[cfg(feature = "engine")]
mod engine;
#[cfg(feature = "engine")]
pub mod ring_storage;
#[cfg(feature = "engine")]
pub use engine::{TorrentConfig, TorrentEngine};
#[cfg(feature = "engine")]
pub use ring_storage::{BoundedRingStorage, EvictedPieceError, RingCore, is_evicted_piece_error};
