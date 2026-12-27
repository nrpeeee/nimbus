//! Bounded sliding-window ring-buffer storage for `librqbit`.
//!
//! Large streams (for example 4K remuxes on 4–8 GB Android TV flash) are stored
//! inside a single pre-allocated ring file whose size never exceeds the
//! configured cache budget (capped to the torrent's own total size for smaller
//! torrents). The first 16 MiB and last 16 MiB of the selected video file are
//! permanently pinned so container metadata (MKV Cues, MP4 `moov` atom) stays
//! readable across seeks. Remaining slots hold a sliding window around the
//! playhead (`[playhead - 16 MiB .. playhead + 60% budget]`), reporting evicted
//! pieces as absent so `librqbit` can re-fetch them on seek.

use crate::disk::{self, StoragePlan};
use crate::http;
use librqbit::storage::filesystem::FilesystemStorageFactory;
use librqbit::storage::{BoxStorageFactory, StorageFactory, StorageFactoryExt, TorrentStorage};
use librqbit::{ManagedTorrentShared, TorrentMetadata};
use librqbit_core::lengths::ValidPieceIndex;
use parking_lot::{Condvar, Mutex, RwLock, RwLockWriteGuard};
use std::collections::{HashMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

/// Permanently pinned container header/index region at the start of the video file.
pub const PIN_HEAD_BYTES: u64 = 16 * 1024 * 1024;
/// Permanently pinned container index/moov region at the end of the video file.
pub const PIN_TAIL_BYTES: u64 = 16 * 1024 * 1024;
/// Backward read window kept hot behind the playhead before pieces become eviction candidates.
pub const BACK_WINDOW_BYTES: u64 = 16 * 1024 * 1024;
/// Protected forward read-ahead window fraction of the ring budget (60%).
const AHEAD_WINDOW_NUM: u64 = 3;
const AHEAD_WINDOW_DEN: u64 = 5;

/// Error returned when a read hits a piece that is not currently resident in the ring buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("ring piece evicted: {piece_index}")]
pub struct EvictedPieceError {
    pub piece_index: u32,
}

/// Returns `true` if `err` (directly or via an inner `io::Error`) reports an evicted/absent ring piece.
pub fn is_evicted_piece_error(err: &io::Error) -> bool {
    if err.get_ref().is_some_and(|e| e.is::<EvictedPieceError>()) {
        return true;
    }
    err.to_string().contains("ring piece evicted:")
}

#[derive(Debug, Clone)]
struct FileLayout {
    offset_in_torrent: u64,
    len: u64,
}

#[derive(Debug, Clone, Copy)]
struct SlotEntry {
    slot: usize,
    last_used: u64,
    /// True once `librqbit` validated this piece (or a direct full write occurred in tests).
    validated: bool,
    /// Active concurrent reads/writes holding this slot; non-zero blocks eviction.
    in_flight: u32,
}

/// RAII pin that keeps a resident piece's slot from being evicted while disk I/O is in flight.
struct SlotPin<'a> {
    core: &'a RingCore,
    piece_index: u32,
    slot: usize,
}

impl Drop for SlotPin<'_> {
    fn drop(&mut self) {
        let mut st = self.core.state.lock();
        if let Some(entry) = st.piece_to_slot.get_mut(&self.piece_index) {
            entry.in_flight = entry.in_flight.saturating_sub(1);
            if entry.in_flight == 0 {
                self.core.slot_released.notify_all();
            }
        }
    }
}

struct RingState {
    piece_to_slot: HashMap<u32, SlotEntry>,
    free_slots: Vec<usize>,
    evicted_pieces: HashSet<u32>,
    clock: u64,
    playhead_abs_offset: u64,
}

impl RingState {
    fn next_tick(&mut self) -> u64 {
        self.clock = self.clock.saturating_add(1);
        self.clock
    }
}

/// Shared backing state for a bounded ring buffer file.
///
/// Shared across `take()` clones and torrent re-opens so pinned metadata pieces
/// and in-window pieces survive an evicted-piece re-fetch without re-allocating.
pub struct RingCore {
    ring_path: PathBuf,
    file: File,
    piece_length: u64,
    total_length: u64,
    budget_bytes: u64,
    slot_count: usize,
    files: Vec<FileLayout>,
    pinned_pieces: HashSet<u32>,
    state: Mutex<RingState>,
    slot_locks: Vec<RwLock<()>>,
    slot_released: Condvar,
    evicted_count: AtomicU64,
    removed: AtomicBool,
}

impl RingCore {
    pub fn new(
        ring_path: PathBuf,
        piece_length: u64,
        total_length: u64,
        budget_bytes: u64,
        files: Vec<(u64, u64)>, // (offset_in_torrent, len)
        target_file_idx: Option<usize>,
    ) -> anyhow::Result<Arc<Self>> {
        if piece_length == 0 {
            anyhow::bail!("ring storage requires a non-zero piece length");
        }
        if let Some(parent) = ring_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let total_pieces = if total_length == 0 { 0 } else { total_length.div_ceil(piece_length) };
        // Keep the ring file strictly bounded by `budget_bytes` (at least 1 slot so any piece fits).
        let max_by_budget = (budget_bytes / piece_length).max(1);
        let slot_count_u64 = if total_pieces == 0 { 1 } else { max_by_budget.min(total_pieces) };
        let slot_count = usize::try_from(slot_count_u64).unwrap_or(usize::MAX / 2);
        let ring_file_len = slot_count_u64.saturating_mul(piece_length);

        let file = OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&ring_path)?;
        file.set_len(ring_file_len)?;

        let layouts: Vec<FileLayout> = files.into_iter().map(|(offset_in_torrent, len)| FileLayout { offset_in_torrent, len }).collect();

        // Compute permanently pinned pieces (first 16 MiB + last 16 MiB of the selected video file).
        let mut pinned_pieces = HashSet::new();
        if let Some(layout) = target_file_idx.and_then(|i| layouts.get(i))
            && layout.len > 0
        {
            let head_end = layout.offset_in_torrent.saturating_add(layout.len.min(PIN_HEAD_BYTES));
            add_piece_range(&mut pinned_pieces, layout.offset_in_torrent, head_end, piece_length, slot_count);

            let tail_start = layout.offset_in_torrent.saturating_add(layout.len.saturating_sub(PIN_TAIL_BYTES));
            let file_end = layout.offset_in_torrent.saturating_add(layout.len);
            add_piece_range(&mut pinned_pieces, tail_start, file_end, piece_length, slot_count);
        }

        let initial_playhead = target_file_idx.and_then(|i| layouts.get(i)).map_or(0, |f| f.offset_in_torrent);
        let free_slots = (0..slot_count).rev().collect();
        let slot_locks = (0..slot_count).map(|_| RwLock::new(())).collect();

        Ok(Arc::new(Self {
            ring_path,
            file,
            piece_length,
            total_length,
            budget_bytes: ring_file_len,
            slot_count,
            files: layouts,
            pinned_pieces,
            state: Mutex::new(RingState {
                piece_to_slot: HashMap::new(),
                free_slots,
                evicted_pieces: HashSet::new(),
                clock: 0,
                playhead_abs_offset: initial_playhead,
            }),
            slot_locks,
            slot_released: Condvar::new(),
            evicted_count: AtomicU64::new(0),
            removed: AtomicBool::new(false),
        }))
    }

    /// Physical byte capacity of the ring file on disk.
    pub fn ring_file_bytes(&self) -> u64 {
        self.budget_bytes
    }

    pub fn slot_count(&self) -> usize {
        self.slot_count
    }

    pub fn piece_length(&self) -> u64 {
        self.piece_length
    }

    pub fn evicted_count(&self) -> u64 {
        self.evicted_count.load(Ordering::Relaxed)
    }

    pub fn is_pinned(&self, piece_index: u32) -> bool {
        self.pinned_pieces.contains(&piece_index)
    }

    pub fn has_piece(&self, piece_index: u32) -> bool {
        self.state.lock().piece_to_slot.contains_key(&piece_index)
    }

    pub fn was_evicted(&self, piece_index: u32) -> bool {
        self.state.lock().evicted_pieces.contains(&piece_index)
    }

    /// Update the active playback head for sliding-window eviction decisions.
    pub fn set_playhead(&self, file_id: usize, file_offset: u64) {
        let base = self.files.get(file_id).map_or(0, |f| f.offset_in_torrent);
        let mut st = self.state.lock();
        st.playhead_abs_offset = base.saturating_add(file_offset).min(self.total_length);
    }

    /// Mark a piece as validated (after `librqbit` verifies its SHA-1 hash).
    pub fn mark_validated(&self, piece_index: u32) {
        let mut st = self.state.lock();
        let tick = st.next_tick();
        if let Some(entry) = st.piece_to_slot.get_mut(&piece_index) {
            entry.validated = true;
            entry.last_used = tick;
        }
        st.evicted_pieces.remove(&piece_index);
    }

    /// Pin an existing resident piece's slot so it cannot be evicted while a concurrent read runs.
    fn pin_for_read(&self, piece_index: u32) -> io::Result<SlotPin<'_>> {
        let mut st = self.state.lock();
        let tick = st.next_tick();
        let Some(entry) = st.piece_to_slot.get_mut(&piece_index) else {
            return Err(io::Error::new(io::ErrorKind::NotFound, EvictedPieceError { piece_index }));
        };
        entry.last_used = tick;
        entry.in_flight = entry.in_flight.saturating_add(1);
        Ok(SlotPin { core: self, piece_index, slot: entry.slot })
    }

    /// Allocate (or refresh) and pin a slot for `piece_index`, evicting validated unpinned pieces
    /// outside `[playhead - min(16 MiB, 25% budget), playhead + 60% budget]` first (behind lookback
    /// by LRU, then far-ahead furthest first), before falling back to in-window pieces furthest from
    /// the playhead. Never evicts permanently pinned or active `in_flight > 0` slots.
    ///
    /// A newly assigned slot still holds the previous piece's bytes, so it is returned already write-locked:
    /// readers that find the new piece wait for its first write. Drop the guard before the pin.
    fn acquire_slot_pinned(&self, piece_index: u32) -> anyhow::Result<(SlotPin<'_>, Option<RwLockWriteGuard<'_, ()>>)> {
        let mut st = self.state.lock();
        loop {
            let tick = st.next_tick();
            if let Some(entry) = st.piece_to_slot.get_mut(&piece_index) {
                entry.last_used = tick;
                entry.in_flight = entry.in_flight.saturating_add(1);
                let slot = entry.slot;
                st.evicted_pieces.remove(&piece_index);
                return Ok((SlotPin { core: self, piece_index, slot }, None));
            }

            let slot = if let Some(s) = st.free_slots.pop() {
                s
            } else {
                let ph = st.playhead_abs_offset;
                let back_window = BACK_WINDOW_BYTES.min(self.budget_bytes / 4);
                let ahead_window = ((u128::from(self.budget_bytes) * u128::from(AHEAD_WINDOW_NUM)) / u128::from(AHEAD_WINDOW_DEN)) as u64;
                let win_start = ph.saturating_sub(back_window);
                let win_end = ph.saturating_add(ahead_window);

                let pick_victim = |outside_only: bool, validated_only: bool| -> Option<(u32, usize)> {
                    let mut best: Option<(u32, usize, (u8, u64, u64))> = None;
                    for (&pid, &entry) in &st.piece_to_slot {
                        if self.pinned_pieces.contains(&pid) || entry.in_flight > 0 {
                            continue;
                        }
                        if validated_only && !entry.validated {
                            continue;
                        }
                        let p_start = u64::from(pid).saturating_mul(self.piece_length);
                        let p_end = p_start.saturating_add(self.piece_length);
                        let in_window = p_end > win_start && p_start < win_end;
                        if outside_only && in_window {
                            continue;
                        }
                        // Lower key = preferred eviction victim:
                        // - Tier 0: behind protected lookback (`p_end <= win_start`): LRU, then furthest behind.
                        // - Tier 1 (outside_only): beyond read-ahead (`p_start >= win_end`): furthest ahead first, then LRU.
                        // - Tier 1 (fallback): behind playhead inside lookback (`p_end <= ph`): furthest behind first, then LRU.
                        // - Tier 2 (fallback): strictly ahead of playhead inside window (`p_start > ph`): furthest ahead first, then LRU.
                        // - Tier 3 (fallback): piece containing the playhead itself (evict dead last).
                        let key = if p_end <= win_start {
                            (0u8, entry.last_used, u64::MAX - ph.saturating_sub(p_end))
                        } else if outside_only {
                            (1u8, u64::MAX - p_start, entry.last_used)
                        } else if p_end <= ph {
                            (1u8, u64::MAX - ph.saturating_sub(p_end), entry.last_used)
                        } else if p_start > ph {
                            (2u8, u64::MAX - p_start, entry.last_used)
                        } else {
                            (3u8, entry.last_used, 0)
                        };
                        let replace = match best {
                            None => true,
                            Some((_, _, best_key)) => key < best_key,
                        };
                        if replace {
                            best = Some((pid, entry.slot, key));
                        }
                    }
                    best.map(|(pid, slot, _)| (pid, slot))
                };

                let victim = pick_victim(true, true)
                    .or_else(|| pick_victim(false, true))
                    .or_else(|| pick_victim(true, false))
                    .or_else(|| pick_victim(false, false));

                if let Some((victim_pid, victim_slot)) = victim {
                    st.piece_to_slot.remove(&victim_pid);
                    st.evicted_pieces.insert(victim_pid);
                    self.evicted_count.fetch_add(1, Ordering::Relaxed);
                    victim_slot
                } else if st.piece_to_slot.iter().any(|(&pid, entry)| !self.pinned_pieces.contains(&pid) && entry.in_flight > 0) {
                    // All unpinned slots have active I/O in flight; wait for one to release its pin.
                    self.slot_released.wait(&mut st);
                    continue;
                } else {
                    anyhow::bail!("ring storage has no evictable slots (all {} slots are pinned)", self.slot_count);
                }
            };

            // Slot locks are only held under a pin, so an unpinned slot is always unlocked. Never block here:
            // the lock's holder would need `state` to release its pin.
            let Some(io_guard) = self.slot_locks[slot].try_write() else {
                st.free_slots.push(slot);
                anyhow::bail!("ring slot {slot} is still locked after its last pin was released");
            };
            st.evicted_pieces.remove(&piece_index);
            st.piece_to_slot.insert(piece_index, SlotEntry { slot, last_used: tick, validated: false, in_flight: 1 });
            return Ok((SlotPin { core: self, piece_index, slot }, Some(io_guard)));
        }
    }

    fn slot_offset(&self, slot: usize, in_piece_offset: u64) -> u64 {
        (slot as u64).saturating_mul(self.piece_length).saturating_add(in_piece_offset)
    }

    fn read_at(&self, file_offset: u64, buf: &mut [u8]) -> io::Result<()> {
        read_exact_at(&self.file, file_offset, buf)
    }

    fn write_at(&self, file_offset: u64, buf: &[u8]) -> io::Result<()> {
        write_all_at(&self.file, file_offset, buf)
    }

    pub fn remove_backing_file(&self) {
        if !self.removed.swap(true, Ordering::AcqRel) {
            let _ = std::fs::remove_file(&self.ring_path);
        }
    }
}

impl Drop for RingCore {
    fn drop(&mut self) {
        // Best-effort cleanup when the last handle to the ring buffer goes away.
        if !self.removed.load(Ordering::Acquire) {
            let _ = std::fs::remove_file(&self.ring_path);
        }
    }
}

fn add_piece_range(out: &mut HashSet<u32>, start: u64, end: u64, piece_length: u64, max_slots: usize) {
    if end <= start || piece_length == 0 {
        return;
    }
    let first = start / piece_length;
    let last_inclusive = (end - 1) / piece_length;
    for p in first..=last_inclusive {
        if out.len() >= max_slots {
            break;
        }
        if let Ok(idx) = u32::try_from(p) {
            out.insert(idx);
        }
    }
}

#[cfg(unix)]
fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        match file.read_at(buf, offset) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "unexpected EOF in ring file")),
            Ok(n) => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(unix)]
fn write_all_at(file: &File, mut offset: u64, mut buf: &[u8]) -> io::Result<()> {
    use std::os::unix::fs::FileExt;
    while !buf.is_empty() {
        match file.write_at(buf, offset) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "failed to write ring file")),
            Ok(n) => {
                buf = &buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn read_exact_at(file: &File, mut offset: u64, mut buf: &mut [u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_read(buf, offset) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "unexpected EOF in ring file")),
            Ok(n) => {
                buf = &mut buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

#[cfg(windows)]
fn write_all_at(file: &File, mut offset: u64, mut buf: &[u8]) -> io::Result<()> {
    use std::os::windows::fs::FileExt;
    while !buf.is_empty() {
        match file.seek_write(buf, offset) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::WriteZero, "failed to write ring file")),
            Ok(n) => {
                buf = &buf[n..];
                offset += n as u64;
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

/// `librqbit` storage backend backed by a bounded sliding-window ring file.
pub struct BoundedRingStorage {
    core: Arc<RingCore>,
}

impl BoundedRingStorage {
    pub fn new(core: Arc<RingCore>) -> Self {
        Self { core }
    }

    pub fn core(&self) -> &Arc<RingCore> {
        &self.core
    }

    fn abs_offset(&self, file_id: usize, offset: u64) -> anyhow::Result<u64> {
        let fi = self.core.files.get(file_id).ok_or_else(|| anyhow::anyhow!("invalid file_id {file_id}"))?;
        Ok(fi.offset_in_torrent.saturating_add(offset))
    }
}

impl TorrentStorage for BoundedRingStorage {
    fn init(&mut self, _shared: &ManagedTorrentShared, _metadata: &TorrentMetadata) -> anyhow::Result<()> {
        Ok(())
    }

    fn pread_exact(&self, file_id: usize, offset: u64, mut buf: &mut [u8]) -> anyhow::Result<()> {
        let mut abs = self.abs_offset(file_id, offset)?;
        while !buf.is_empty() {
            let piece_idx = u32::try_from(abs / self.core.piece_length)?;
            let in_piece = abs % self.core.piece_length;
            let chunk = ((self.core.piece_length - in_piece).min(buf.len() as u64)) as usize;

            let pin = self.core.pin_for_read(piece_idx)?;
            let file_off = self.core.slot_offset(pin.slot, in_piece);
            let res = {
                let _io = self.core.slot_locks[pin.slot].read();
                self.core.read_at(file_off, &mut buf[..chunk])
            };
            drop(pin);
            res?;
            buf = &mut buf[chunk..];
            abs = abs.saturating_add(chunk as u64);
        }
        Ok(())
    }

    fn pwrite_all(&self, file_id: usize, offset: u64, mut buf: &[u8]) -> anyhow::Result<()> {
        let mut abs = self.abs_offset(file_id, offset)?;
        while !buf.is_empty() {
            let piece_idx = u32::try_from(abs / self.core.piece_length)?;
            let in_piece = abs % self.core.piece_length;
            let chunk = ((self.core.piece_length - in_piece).min(buf.len() as u64)) as usize;

            let (pin, io_guard) = self.core.acquire_slot_pinned(piece_idx)?;
            let file_off = self.core.slot_offset(pin.slot, in_piece);
            let res = {
                let _io = io_guard.unwrap_or_else(|| self.core.slot_locks[pin.slot].write());
                self.core.write_at(file_off, &buf[..chunk])
            };
            drop(pin);
            res?;
            buf = &buf[chunk..];
            abs = abs.saturating_add(chunk as u64);
        }
        Ok(())
    }

    fn remove_file(&self, _file_id: usize, _filename: &Path) -> anyhow::Result<()> {
        self.core.remove_backing_file();
        Ok(())
    }

    fn remove_directory_if_empty(&self, _path: &Path) -> anyhow::Result<()> {
        Ok(())
    }

    fn ensure_file_length(&self, _file_id: usize, _length: u64) -> anyhow::Result<()> {
        // Never pre-allocate the full multi-gigabyte torrent file on disk.
        Ok(())
    }

    fn take(&self) -> anyhow::Result<Box<dyn TorrentStorage>> {
        Ok(Box::new(Self { core: self.core.clone() }))
    }

    fn on_piece_completed(&self, piece_index: ValidPieceIndex) -> anyhow::Result<()> {
        self.core.mark_validated(piece_index.get());
        Ok(())
    }
}

/// Adaptive storage factory passed to `librqbit` per torrent.
///
/// Chooses [`BoundedRingStorage`] when `configured_budget_bytes` is set (> 0) or
/// when the torrent file exceeds available free disk space with the 1 GiB
/// reserve; otherwise delegates to `librqbit`'s default sparse filesystem storage.
#[derive(Clone)]
pub struct AdaptiveStorageFactory {
    cache_dir: PathBuf,
    info_hash: String,
    requested_file_idx: Option<usize>,
    configured_budget_bytes: Option<u64>,
    ring_slot: Arc<Mutex<Option<Arc<RingCore>>>>,
}

impl AdaptiveStorageFactory {
    pub fn new(cache_dir: PathBuf, info_hash: String, requested_file_idx: Option<usize>, configured_budget_bytes: Option<u64>) -> Self {
        Self { cache_dir, info_hash, requested_file_idx, configured_budget_bytes, ring_slot: Arc::new(Mutex::new(None)) }
    }

    /// Returns the active [`RingCore`] if this torrent is using bounded ring storage.
    pub fn ring_core(&self) -> Option<Arc<RingCore>> {
        self.ring_slot.lock().clone()
    }
}

impl StorageFactory for AdaptiveStorageFactory {
    type Storage = Box<dyn TorrentStorage>;

    fn create(&self, shared: &ManagedTorrentShared, metadata: &TorrentMetadata) -> anyhow::Result<Self::Storage> {
        // Re-opening after an evicted-piece seek reuses the existing ring file and pinned metadata.
        if let Some(existing) = self.ring_slot.lock().clone() {
            return Ok(Box::new(BoundedRingStorage::new(existing)));
        }

        let files_meta: Vec<(u64, String)> =
            metadata.file_infos.iter().map(|f| (f.len, f.relative_filename.to_string_lossy().into_owned())).collect();
        let target_idx = match self.requested_file_idx {
            Some(i) if i < files_meta.len() => Some(i),
            _ => http::pick_main_file(&files_meta),
        };
        let target_len = target_idx.and_then(|i| files_meta.get(i)).map_or(metadata.lengths().total_length(), |(len, _)| *len);
        let free = disk::free_space(&self.cache_dir);

        match disk::plan_storage(target_len, free, self.configured_budget_bytes) {
            Ok(StoragePlan::Ring { budget_bytes }) => {
                let effective_budget = budget_bytes.min(metadata.lengths().total_length().max(1));
                let ring_path = self.cache_dir.join(format!("ring-{}.bin", self.info_hash));
                let layout: Vec<(u64, u64)> = metadata.file_infos.iter().map(|f| (f.offset_in_torrent, f.len)).collect();
                let core = RingCore::new(
                    ring_path,
                    u64::from(metadata.lengths().default_piece_length()),
                    metadata.lengths().total_length(),
                    effective_budget,
                    layout,
                    target_idx,
                )?;
                tracing::info!(
                    info_hash = %self.info_hash,
                    file_bytes = target_len,
                    ring_bytes = core.ring_file_bytes(),
                    slots = core.slot_count(),
                    pinned = core.pinned_pieces.len(),
                    "using bounded sliding-window ring storage"
                );
                *self.ring_slot.lock() = Some(core.clone());
                Ok(Box::new(BoundedRingStorage::new(core)))
            }
            Ok(StoragePlan::FullFile) | Err(_) => {
                // `start_stream` runs `disk::plan_storage` and surfaces any insufficient-space error cleanly.
                let fs = FilesystemStorageFactory::default().create(shared, metadata)?;
                Ok(Box::new(fs))
            }
        }
    }

    fn clone_box(&self) -> BoxStorageFactory {
        self.clone().boxed()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_ring_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("nimbus-ring-test-{name}-{}.bin", uuid::Uuid::new_v4().simple()))
    }

    #[test]
    fn pins_first_and_last_16_mib_metadata_regions_permanently() {
        let piece_len = 4 * 1024 * 1024; // 4 MiB pieces
        let total_len = 200 * 1024 * 1024; // 200 MiB (50 pieces)
        // 10 slots = 40 MiB budget (4 head + 4 tail = 8 pinned, 2 rolling slots)
        let budget = 10 * piece_len;
        let path = temp_ring_path("pin");
        let core = RingCore::new(path.clone(), piece_len, total_len, budget, vec![(0, total_len)], Some(0)).unwrap();
        let storage = BoundedRingStorage::new(core.clone());

        assert_eq!(core.ring_file_bytes(), budget);
        assert_eq!(core.slot_count(), 10);
        // Pieces 0..4 (first 16 MiB) and 46..50 (last 16 MiB) must be pinned.
        for p in [0, 1, 2, 3, 46, 47, 48, 49] {
            assert!(core.is_pinned(p), "piece {p} should be pinned");
        }
        assert!(!core.is_pinned(4));
        assert!(!core.is_pinned(45));

        let fill = |pid: u32, byte: u8| {
            let data = vec![byte; piece_len as usize];
            storage.pwrite_all(0, u64::from(pid) * piece_len, &data).unwrap();
        };

        // Write all pinned pieces first.
        for p in [0u32, 1, 2, 3, 46, 47, 48, 49] {
            fill(p, p as u8);
        }
        // Now write 10 rolling middle pieces into the remaining 2 slots.
        for p in 10u32..20 {
            core.set_playhead(0, u64::from(p) * piece_len);
            fill(p, p as u8);
        }

        // Every pinned metadata piece MUST still be readable and intact.
        let mut buf = vec![0u8; piece_len as usize];
        for p in [0u32, 1, 2, 3, 46, 47, 48, 49] {
            storage.pread_exact(0, u64::from(p) * piece_len, &mut buf).unwrap();
            assert!(buf.iter().all(|&b| b == p as u8), "pinned piece {p} corrupted or evicted");
        }

        // Earlier rolling pieces were evicted and report absent cleanly.
        assert!(core.evicted_count() >= 8);
        assert!(core.was_evicted(10));
        let err = storage.pread_exact(0, 10 * piece_len, &mut buf).unwrap_err();
        let io_err = err.downcast::<io::Error>().expect("io::Error");
        assert!(is_evicted_piece_error(&io_err), "expected EvictedPieceError, got {io_err}");

        // Ring file on disk never grew beyond budget.
        assert_eq!(std::fs::metadata(&path).unwrap().len(), budget);
        drop(storage);
        drop(core);
        assert!(!path.exists(), "ring file cleaned up on drop");
    }

    #[test]
    fn sliding_window_evicts_outside_pieces_before_in_window_pieces() {
        let piece_len = 1024 * 1024; // 1 MiB
        let total_len = 200 * piece_len;
        // No pins (target_file_idx = None) so all 4 slots are rolling.
        let budget = 4 * piece_len;
        let path = temp_ring_path("window");
        let core = RingCore::new(path, piece_len, total_len, budget, vec![(0, total_len)], None).unwrap();
        let storage = BoundedRingStorage::new(core.clone());

        let write_piece = |pid: u32| {
            storage.pwrite_all(0, u64::from(pid) * piece_len, &vec![pid as u8; piece_len as usize]).unwrap();
        };

        // Piece 0 is way behind the playhead (outside playhead - 64 MiB).
        write_piece(0);
        // Playhead moves to 100 MiB; pieces 100, 101, 102 are inside the window.
        core.set_playhead(0, 100 * piece_len);
        write_piece(100);
        write_piece(101);
        write_piece(102);

        // Touch piece 0 so it would be MRU under pure LRU — sliding window must STILL evict it first!
        let mut tmp = vec![0u8; 16];
        storage.pread_exact(0, 0, &mut tmp).unwrap();

        // Writing piece 103 must evict piece 0 (outside window), not 100/101/102.
        write_piece(103);
        assert!(!core.has_piece(0), "outside-window piece 0 must be evicted before in-window pieces");
        assert!(core.has_piece(100) && core.has_piece(101) && core.has_piece(102) && core.has_piece(103));
    }

    #[test]
    fn re_writing_an_evicted_piece_after_seek_makes_it_readable_again() {
        let piece_len = 64 * 1024;
        let total_len = 16 * piece_len;
        let budget = 2 * piece_len;
        let path = temp_ring_path("refetch");
        let core = RingCore::new(path, piece_len, total_len, budget, vec![(0, total_len)], None).unwrap();
        let storage = BoundedRingStorage::new(core.clone());

        storage.pwrite_all(0, 0, &vec![0xAA; piece_len as usize]).unwrap();
        storage.pwrite_all(0, piece_len, &vec![0xBB; piece_len as usize]).unwrap();
        // Playback advances past piece 0 before piece 2 evicts it.
        core.set_playhead(0, 2 * piece_len);
        storage.pwrite_all(0, 2 * piece_len, &vec![0xCC; piece_len as usize]).unwrap();
        assert!(core.was_evicted(0));

        // Simulate librqbit re-fetching piece 0 after a seek back.
        core.set_playhead(0, 0);
        storage.pwrite_all(0, 0, &vec![0xAA; piece_len as usize]).unwrap();
        assert!(!core.was_evicted(0));
        let mut buf = vec![0u8; piece_len as usize];
        storage.pread_exact(0, 0, &mut buf).unwrap();
        assert!(buf.iter().all(|&b| b == 0xAA));
    }

    #[test]
    fn sequential_fill_beyond_budget_preserves_immediate_lookahead() {
        let piece_len = 64 * 1024;
        let total_len = 40 * piece_len;
        let budget = 10 * piece_len; // 10 rolling slots; protected forward window = 60% = 6 pieces (0..6)
        let path = temp_ring_path("seq-fill");
        let core = RingCore::new(path, piece_len, total_len, budget, vec![(0, total_len)], None).unwrap();
        let storage = BoundedRingStorage::new(core.clone());

        // Playhead stays at piece 0 while download races sequentially far beyond ring budget.
        core.set_playhead(0, 0);
        for p in 0u32..30 {
            let data = vec![(p as u8).wrapping_add(1); piece_len as usize];
            storage.pwrite_all(0, u64::from(p) * piece_len, &data).unwrap();
            core.mark_validated(p);
        }

        // Immediate lookahead pieces [0..6) must never be evicted during sequential fill.
        let mut buf = vec![0u8; piece_len as usize];
        for p in 0u32..6 {
            assert!(core.has_piece(p), "immediate lookahead piece {p} was evicted");
            storage.pread_exact(0, u64::from(p) * piece_len, &mut buf).unwrap();
            let expected = (p as u8).wrapping_add(1);
            assert!(buf.iter().all(|&b| b == expected), "lookahead piece {p} corrupted");
        }
        assert!(core.evicted_count() >= 20);
    }

    #[test]
    fn fallback_eviction_skips_unvalidated_and_picks_furthest_ahead() {
        let piece_len = 64 * 1024;
        let total_len = 16 * piece_len;
        // 4 slots; protected window ahead of playhead 0 is 60% = 2.4 pieces -> pieces 0, 1, 2 are inside window.
        // Force fallback by placing all 4 pieces inside the window (piece 0..=2 + piece 3 with playhead at 1).
        let budget = 4 * piece_len;
        let path = temp_ring_path("fallback");
        let core = RingCore::new(path, piece_len, total_len, budget, vec![(0, total_len)], None).unwrap();
        let storage = BoundedRingStorage::new(core.clone());

        core.set_playhead(0, piece_len); // window = [0.0, 3.4 * piece_len) -> pieces 0, 1, 2, 3 all inside!
        for p in 0u32..4 {
            storage.pwrite_all(0, u64::from(p) * piece_len, &vec![p as u8; piece_len as usize]).unwrap();
        }
        // Mark 1 (playhead) and 2 (ahead) validated, leave 0 (behind) and 3 (furthest ahead) UNVALIDATED.
        core.mark_validated(1);
        core.mark_validated(2);
        // Writing piece 4 must skip unvalidated 0 and 3, and between validated 1 (playhead) and 2 (ahead), evict 2.
        storage.pwrite_all(0, 4 * piece_len, &vec![4; piece_len as usize]).unwrap();
        assert!(core.has_piece(0), "unvalidated piece 0 must be skipped when validated victim exists");
        assert!(core.has_piece(3), "unvalidated piece 3 must be skipped when validated victim exists");
        assert!(core.has_piece(1), "playhead piece 1 must be preserved over ahead piece 2");
        assert!(!core.has_piece(2), "validated ahead piece 2 should be evicted before playhead piece 1");

        // Now mark everything validated and place playhead at 0; verify furthest ahead (4) is evicted over playhead 0.
        for p in [0u32, 1, 3, 4] {
            core.mark_validated(p);
        }
        core.set_playhead(0, 0);
        storage.pwrite_all(0, 5 * piece_len, &vec![5; piece_len as usize]).unwrap();
        assert!(core.has_piece(0) && core.has_piece(1), "playhead and immediate lookahead must survive");
        assert!(!core.has_piece(4), "furthest ahead piece 4 must be evicted");
    }

    #[test]
    fn reused_slot_stays_locked_until_its_first_write() {
        let piece_len = 16 * 1024;
        let path = temp_ring_path("reused-slot");
        // One slot, so piece 1 must take over the slot holding piece 0's bytes.
        let core = RingCore::new(path, piece_len, 2 * piece_len, piece_len, vec![(0, 2 * piece_len)], None).unwrap();
        let storage = BoundedRingStorage::new(core.clone());
        storage.pwrite_all(0, 0, &vec![0xAA; piece_len as usize]).unwrap();

        let (pin, io_guard) = core.acquire_slot_pinned(1).unwrap();
        assert!(core.has_piece(1), "piece 1 is visible to readers");
        assert!(core.slot_locks[pin.slot].try_read().is_none(), "a reader could get piece 0's bytes as piece 1");
        drop(io_guard);
        drop(pin);

        storage.pwrite_all(0, piece_len, &vec![0xBB; piece_len as usize]).unwrap();
        let mut buf = vec![0u8; piece_len as usize];
        storage.pread_exact(0, piece_len, &mut buf).unwrap();
        assert!(buf.iter().all(|&b| b == 0xBB));
    }

    #[test]
    fn concurrent_read_write_evict_stress_without_corruption() {
        let piece_len = 16 * 1024;
        let total_pieces: u32 = 32;
        let total_len = u64::from(total_pieces) * piece_len;
        let budget = 6 * piece_len; // Small ring so evictions happen constantly under contention
        let path = temp_ring_path("stress");
        let core = RingCore::new(path, piece_len, total_len, budget, vec![(0, total_len)], None).unwrap();

        let signature = move |pid: u32| -> Vec<u8> {
            let mut v = vec![0u8; piece_len as usize];
            for (i, b) in v.iter_mut().enumerate() {
                *b = ((pid as usize * 31 + i * 7) & 0xff) as u8;
            }
            v
        };

        let stop = Arc::new(AtomicBool::new(false));
        let mut handles = Vec::new();

        // 4 concurrent writers pounding overlapping pieces and triggering continuous evictions.
        for tid in 0u32..4 {
            let core = core.clone();
            handles.push(std::thread::spawn(move || {
                let storage = BoundedRingStorage::new(core.clone());
                for iter in 0u32..250 {
                    let pid = (iter.wrapping_mul(5).wrapping_add(tid * 3)) % total_pieces;
                    if iter % 10 == 0 {
                        core.set_playhead(0, u64::from(pid) * piece_len);
                    }
                    let data = signature(pid);
                    storage.pwrite_all(0, u64::from(pid) * piece_len, &data).unwrap();
                    core.mark_validated(pid);
                }
            }));
        }

        // 4 concurrent readers verifying every successful read matches its piece signature byte-for-byte.
        let successful_reads = Arc::new(AtomicU64::new(0));
        for tid in 0u32..4 {
            let core = core.clone();
            let stop = stop.clone();
            let ok_reads = successful_reads.clone();
            handles.push(std::thread::spawn(move || {
                let storage = BoundedRingStorage::new(core);
                let mut buf = vec![0u8; piece_len as usize];
                let mut iter = 0u32;
                while !stop.load(Ordering::Acquire) {
                    let pid = (iter.wrapping_mul(3).wrapping_add(tid)) % total_pieces;
                    iter = iter.wrapping_add(1);
                    match storage.pread_exact(0, u64::from(pid) * piece_len, &mut buf) {
                        Ok(()) => {
                            let expected = signature(pid);
                            assert_eq!(buf, expected, "TOCTOU data corruption detected while reading piece {pid}");
                            ok_reads.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(e) => {
                            let io_err = e.downcast::<io::Error>().expect("expected io::Error on missing piece");
                            assert!(is_evicted_piece_error(&io_err), "unexpected read error: {io_err}");
                        }
                    }
                }
            }));
        }

        for h in handles.drain(..4) {
            h.join().unwrap();
        }
        stop.store(true, Ordering::Release);
        for h in handles {
            h.join().unwrap();
        }
        assert!(core.evicted_count() > 0, "stress test should exercise evictions");
        assert!(successful_reads.load(Ordering::Relaxed) > 0, "stress test should complete reads");
    }

    #[test]
    fn ensures_file_length_is_noop_and_take_shares_backing_ring() {
        let piece_len = 64 * 1024;
        let total_len = 100 * 1024 * 1024; // 100 MiB logical file
        let budget = 2 * piece_len; // 128 KiB ring
        let path = temp_ring_path("take");
        let core = RingCore::new(path.clone(), piece_len, total_len, budget, vec![(0, total_len)], None).unwrap();
        let storage = BoundedRingStorage::new(core);

        storage.ensure_file_length(0, total_len).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len(), budget);

        storage.pwrite_all(0, 0, &vec![0x42; piece_len as usize]).unwrap();
        let cloned = storage.take().unwrap();
        let mut buf = vec![0u8; piece_len as usize];
        cloned.pread_exact(0, 0, &mut buf).unwrap();
        assert!(buf.iter().all(|&b| b == 0x42));
    }
}
