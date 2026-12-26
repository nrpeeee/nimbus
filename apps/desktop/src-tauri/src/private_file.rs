//! Writing a small file that holds a secret (the sync sign-in, when there's no OS credential store).
//!
//! Two things a plain `fs::write` gets wrong:
//! * **A crash or power cut mid-write** leaves a half-written file, which then doesn't parse, and the sign-in is lost.
//!   Here the new content goes to a temporary file that replaces the old one in a single rename, so the file on disk is
//!   always either the old version or the new one.
//! * **Permissions.** Opening an existing file with a mode keeps that file's old permissions. Here every write creates
//!   a new file readable only by this user (Unix), and a copy left readable by others by an older version is tightened
//!   when the app starts. On Windows the file inherits the app data folder's permissions, which only the user (and
//!   administrators) can read.

use std::io::Write;
use std::path::{Path, PathBuf};

fn temp_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".tmp");
    path.with_file_name(name)
}

/// `rename`, trying a few times on Windows: a virus scanner can hold the target open for a moment, and the rename then
/// fails with "access denied" although nothing is wrong.
fn rename_replacing(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        let mut attempt = 0;
        loop {
            match std::fs::rename(from, to) {
                Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && attempt < 2 => {
                    attempt += 1;
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                other => return other,
            }
        }
    }
    #[cfg(not(windows))]
    std::fs::rename(from, to)
}

/// Replace `path` with `bytes` in one step, readable only by this user.
pub fn write(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
        tighten_dir(dir);
    }
    let tmp = temp_path(path);
    // Left over from a crash between creating it and the rename.
    let _ = std::fs::remove_file(&tmp);
    let written = (|| {
        let mut opts = std::fs::OpenOptions::new();
        // `create_new` refuses anything already there, a planted link included.
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&tmp)?;
        f.write_all(bytes)?;
        // On disk before the rename makes it the real file.
        f.sync_all()?;
        drop(f);
        // Replaces the old file in one step (on Windows too: Rust's rename replaces an existing file).
        rename_replacing(&tmp, path)
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&tmp);
        return written;
    }
    // Make the rename itself survive a power cut.
    #[cfg(unix)]
    if let Some(dir) = path.parent() {
        let _ = std::fs::File::open(dir).and_then(|d| d.sync_all());
    }
    Ok(())
}

/// Restrict a directory to owner-only (`0700`) on Unix. Does nothing on Windows or when missing.
pub fn tighten_dir(dir: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(dir)
            && meta.is_dir()
            && meta.permissions().mode() & 0o077 != 0
        {
            match std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700)) {
                Ok(()) => tracing::info!("restricted {} to owner-only (0700)", dir.display()),
                Err(e) => tracing::warn!("couldn't restrict {}: {e}", dir.display()),
            }
        }
    }
    #[cfg(not(unix))]
    let _ = dir;
}

/// A copy written by an older version may be readable by other users: make it this user's only. Does nothing on
/// Windows (see the module notes) or when there's no file.
pub fn tighten(path: &Path) {
    if let Some(dir) = path.parent() {
        tighten_dir(dir);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(path)
            && meta.permissions().mode() & 0o077 != 0
        {
            match std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)) {
                Ok(()) => tracing::info!("made {} readable only by you", path.display()),
                Err(e) => tracing::warn!("couldn't restrict {}: {e}", path.display()),
            }
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh empty folder for one test.
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nimbus-private-file-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn writes_and_replaces() {
        let dir = folder("replace");
        let p = dir.join("sync-secrets.json");
        write(&p, b"first").unwrap();
        write(&p, b"second").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"second");
        assert!(!temp_path(&p).exists(), "no temporary file left behind");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_leftover_temporary_file_does_not_block_the_next_write() {
        let dir = folder("leftover");
        let p = dir.join("sync-secrets.json");
        write(&p, b"old").unwrap();
        std::fs::write(temp_path(&p), b"half-written by a crash").unwrap();
        write(&p, b"new").unwrap();
        assert_eq!(std::fs::read(&p).unwrap(), b"new");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_write_keeps_the_old_file() {
        let dir = folder("failed");
        let p = dir.join("sync-secrets.json");
        write(&p, b"old").unwrap();
        // A folder where the temporary file goes makes the write fail.
        let tmp = temp_path(&p);
        std::fs::create_dir(&tmp).unwrap();
        std::fs::write(tmp.join("x"), b"").unwrap();
        assert!(write(&p, b"new").is_err());
        assert_eq!(std::fs::read(&p).unwrap(), b"old");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn only_this_user_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let dir = folder("mode");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let p = dir.join("sync-secrets.json");
        // An older version left it readable by everyone.
        std::fs::write(&p, b"old").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        write(&p, b"new").unwrap();
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700, "parent dir tightened to 0700");
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600, "rewriting tightens it");

        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        tighten(&p);
        assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700, "tighten secures parent dir");
        assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600, "so does starting the app");
        tighten(&dir.join("missing.json")); // no file: nothing to do, no panic
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_planted_link_is_not_followed() {
        let dir = folder("link");
        let p = dir.join("sync-secrets.json");
        let elsewhere = dir.join("elsewhere");
        std::fs::write(&elsewhere, b"untouched").unwrap();
        std::os::unix::fs::symlink(&elsewhere, temp_path(&p)).unwrap();
        write(&p, b"secret").unwrap();
        assert_eq!(std::fs::read(&elsewhere).unwrap(), b"untouched", "the secret didn't go through the link");
        assert_eq!(std::fs::read(&p).unwrap(), b"secret");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
