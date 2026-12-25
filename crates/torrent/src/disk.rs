//! Whether there is room on the disk for a torrent.

use std::path::Path;

/// Kept free for the rest of the device: a full disk breaks far more than playback.
const RESERVE: u64 = 1 << 30;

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

/// `Err` with what to tell the user when a file of `len` bytes doesn't fit where `dir` is. Asks the disk, so not for an
/// async worker. A disk that won't say how full it is gets the benefit of the doubt.
pub(crate) fn check_room(dir: &Path, len: u64) -> Result<(), String> {
    free_space(dir).map_or(Ok(()), |free| fits(len, free))
}

fn fits(len: u64, free: u64) -> Result<(), String> {
    if len.saturating_add(RESERVE) <= free {
        return Ok(());
    }
    Err(format!(
        "There isn't enough free space for this torrent: it needs {}, and {} is free (Nimbus leaves 1 GB unused). Free up some space or pick a smaller source.",
        gigabytes(len),
        gigabytes(free)
    ))
}

fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / RESERVE as f64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_torrent_must_fit_with_a_gigabyte_to_spare() {
        assert!(fits(4 * RESERVE, 5 * RESERVE).is_ok());
        let refused = fits(4 * RESERVE, 5 * RESERVE - 1).unwrap_err();
        assert!(refused.contains("needs 4.0 GB, and 5.0 GB is free"), "{refused}");
        assert!(fits(u64::MAX, u64::MAX - 1).is_err(), "a made-up size doesn't wrap around");
    }

    #[test]
    fn the_disk_says_how_much_is_free() {
        let dir = std::env::temp_dir();
        assert!(free_space(&dir).is_some_and(|b| b > 0));
        assert!(check_room(&dir, u64::MAX / 2).is_err());
        assert!(check_room(&dir.join("no/such/folder"), u64::MAX / 2).is_ok(), "unknown isn't full");
    }
}
