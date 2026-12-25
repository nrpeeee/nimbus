//! Whether there is room on the disk for a torrent, and whether to use bounded ring storage.

use std::path::Path;

/// Kept free for the rest of the device: a full disk breaks far more than playback.
pub(crate) const RESERVE: u64 = 1 << 30;
/// Minimum allowed ring-buffer cache budget (512 MiB).
pub(crate) const MIN_RING_BUDGET: u64 = 512 * 1024 * 1024;
/// Default ring-buffer budget when Auto activates on tight storage (1536 MiB / 1.5 GiB).
pub(crate) const DEFAULT_AUTO_RING_BUDGET: u64 = 1536 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StoragePlan {
    /// Store the file normally using sparse filesystem files.
    FullFile,
    /// Store pieces inside a bounded pre-allocated sliding-window ring file.
    Ring { budget_bytes: u64 },
}

/// Bytes this user can still write where `dir` is. `None` when the system won't say.
#[cfg(windows)]
pub(crate) fn free_space(dir: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    let path: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0u64;
    // SAFETY: a NUL-terminated path and a valid place for the result, both alive for the call; the rest may be null.
    let ok = unsafe {
        windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW(path.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut())
    };
    (ok != 0).then_some(free)
}

#[cfg(unix)]
pub(crate) fn free_space(dir: &Path) -> Option<u64> {
    let s = rustix::fs::statvfs(dir).ok()?;
    s.f_bavail.checked_mul(s.f_frsize)
}

/// Choose between full-file storage and bounded ring storage given `file_len`, optional `free`
/// bytes on disk, and `configured_budget`:
/// - `Some(0)` explicitly requests full-file storage.
/// - `Some(b)` (`b > 0`) explicitly requests bounded ring storage (floored at 512 MiB).
/// - `None` (Auto) uses full-file storage when `file_len + 1 GiB <= free`, or automatically switches
///   to bounded ring storage (up to 1536 MiB) when `free >= 512 MiB + 1 GiB`.
pub(crate) fn plan_storage(file_len: u64, free: Option<u64>, configured_budget: Option<u64>) -> Result<StoragePlan, String> {
    match configured_budget {
        Some(0) => {
            if let Some(f) = free
                && file_len.saturating_add(RESERVE) > f
            {
                return Err(not_enough_space(file_len, f));
            }
            Ok(StoragePlan::FullFile)
        }
        Some(b) => {
            let budget = b.max(MIN_RING_BUDGET);
            let effective = file_len.min(budget);
            if let Some(f) = free
                && effective.saturating_add(RESERVE) > f
            {
                return Err(not_enough_space(effective, f));
            }
            Ok(StoragePlan::Ring { budget_bytes: budget })
        }
        None => {
            let Some(f) = free else {
                // Unknown disk space gets the benefit of the doubt.
                return Ok(StoragePlan::FullFile);
            };
            if file_len.saturating_add(RESERVE) <= f {
                return Ok(StoragePlan::FullFile);
            }
            if f >= MIN_RING_BUDGET.saturating_add(RESERVE) {
                let budget = DEFAULT_AUTO_RING_BUDGET.min(f - RESERVE);
                return Ok(StoragePlan::Ring { budget_bytes: budget });
            }
            Err(not_enough_space(MIN_RING_BUDGET, f))
        }
    }
}

/// `Err` with what to tell the user when a file of `len` bytes doesn't fit where `dir` is under `configured_budget`.
pub(crate) fn check_room(dir: &Path, len: u64, configured_budget: Option<u64>) -> Result<StoragePlan, String> {
    plan_storage(len, free_space(dir), configured_budget)
}

fn not_enough_space(needed: u64, free: u64) -> String {
    format!(
        "There isn't enough free space for this torrent: it needs {}, and {} is free (Nimbus leaves 1 GB unused). Free up some space or pick a smaller source.",
        gigabytes(needed),
        gigabytes(free)
    )
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / RESERVE as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_file_mode_requires_full_size_plus_one_gib() {
        assert_eq!(plan_storage(4 * RESERVE, Some(5 * RESERVE), Some(0)), Ok(StoragePlan::FullFile));
        let refused = plan_storage(4 * RESERVE, Some(5 * RESERVE - 1), Some(0)).unwrap_err();
        assert!(refused.contains("needs 4.0 GB, and 5.0 GB is free"), "{refused}");
        assert!(plan_storage(u64::MAX, Some(u64::MAX - 1), Some(0)).is_err(), "a made-up size doesn't wrap around");
    }

    #[test]
    fn auto_activates_bounded_ring_storage_when_file_exceeds_free_space() {
        // Fits as full file -> FullFile.
        assert_eq!(plan_storage(4 * RESERVE, Some(6 * RESERVE), None), Ok(StoragePlan::FullFile));
        // 40 GB remux on 4 GB free -> Auto ring buffer capped at 1536 MiB.
        assert_eq!(
            plan_storage(40 * RESERVE, Some(4 * RESERVE), None),
            Ok(StoragePlan::Ring { budget_bytes: DEFAULT_AUTO_RING_BUDGET })
        );
        // 40 GB remux on 2 GB free -> Auto ring buffer shrinks to free - 1 GiB (1 GiB).
        assert_eq!(plan_storage(40 * RESERVE, Some(2 * RESERVE), None), Ok(StoragePlan::Ring { budget_bytes: RESERVE }));
        // Less than 512 MiB + 1 GiB free -> rejected.
        assert!(plan_storage(40 * RESERVE, Some(MIN_RING_BUDGET + RESERVE - 1), None).is_err());
        // Unknown disk space -> FullFile (benefit of the doubt).
        assert_eq!(plan_storage(40 * RESERVE, None, None), Ok(StoragePlan::FullFile));
    }

    #[test]
    fn explicit_budget_enables_ring_and_validates_budget_room() {
        let two_gb = 2 * RESERVE;
        assert_eq!(plan_storage(50 * RESERVE, Some(3 * RESERVE), Some(two_gb)), Ok(StoragePlan::Ring { budget_bytes: two_gb }));
        assert!(plan_storage(50 * RESERVE, Some(3 * RESERVE - 1), Some(two_gb)).is_err());
        // Explicit budget below floor clamps to 512 MiB.
        assert_eq!(
            plan_storage(50 * RESERVE, Some(2 * RESERVE), Some(100 * 1024 * 1024)),
            Ok(StoragePlan::Ring { budget_bytes: MIN_RING_BUDGET })
        );
    }

    #[test]
    fn the_disk_says_how_much_is_free() {
        let dir = std::env::temp_dir();
        assert!(free_space(&dir).is_some_and(|b| b > 0));
        assert!(check_room(&dir, u64::MAX / 2, Some(0)).is_err());
        assert!(check_room(&dir.join("no/such/folder"), u64::MAX / 2, Some(0)).is_ok(), "unknown isn't full");
    }
}
