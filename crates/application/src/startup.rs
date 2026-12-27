//! When the database can't be opened there is no [`AppCore`](crate::AppCore), and nothing to run the app with. This says
//! what is wrong, and can move the database out of the way so that the next start makes a new one. Nothing here happens
//! on its own.

use crate::{AppError, AppResult, ErrorCode, Settings, settings};
use nimbus_local_store::{Store, StoreError};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// The main database, in the data folder.
pub(crate) const DATABASE_FILE: &str = "nimbus.db";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StartupProblem {
    /// Written by a newer Nimbus.
    NewerDatabase,
    /// It can't be used as it is, and trying again won't help.
    DamagedDatabase,
    /// Anything else: in use, no permission, a full disk. The database itself may be fine.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartupFailure {
    pub problem: StartupProblem,
    pub message: String,
    pub data_dir: String,
}

/// What every start reads from the main database before anything else.
pub(crate) fn read_start_settings(
    store: &Store,
) -> nimbus_local_store::Result<(settings::NetworkSettings, settings::TorrentBindConfig, bool)> {
    let network = store.get_pref(settings::NETWORK_KEY)?.unwrap_or_default();
    let torrent_bind = store.get_pref(settings::TORRENT_BIND_KEY)?.unwrap_or_default();
    let remember_delay = Settings::load(store)?.is_some_and(|s| s.remember_subtitle_delay);
    Ok((network, torrent_bind, remember_delay))
}

/// Why [`AppCore::start`](crate::AppCore::start) failed with `error`.
pub fn explain_failed_start(data_dir: &Path, error: &AppError) -> StartupFailure {
    let path = data_dir.join(DATABASE_FILE);
    // Looked at again, because by now the error is only text. One that is gone the second time wasn't lasting.
    let opened = path.is_file().then(|| Store::open(&path).and_then(|s| read_start_settings(&s).and(s.providers()).map(|_| ())));
    let problem = match opened {
        Some(Err(StoreError::TooNew { .. })) => StartupProblem::NewerDatabase,
        Some(Err(e)) if e.is_damage() => StartupProblem::DamagedDatabase,
        _ => StartupProblem::Other,
    };
    StartupFailure { problem, message: error.message.clone(), data_dir: data_dir.display().to_string() }
}

/// Rename the main database (and the files SQLite keeps beside it), so that the next start makes a new one. Nothing is
/// deleted. Returns where it is now.
pub fn set_database_aside(data_dir: &Path) -> AppResult<PathBuf> {
    let failed = |e: std::io::Error| AppError::new(ErrorCode::Storage, format!("Couldn't set the database aside: {e}"));
    let from = data_dir.join(DATABASE_FILE);
    let to = data_dir.join(format!("nimbus-set-aside-{}.db", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    let beside = |path: &Path, suffix: &str| PathBuf::from(format!("{}{suffix}", path.display()));
    if to.exists() {
        return Err(failed(std::io::ErrorKind::AlreadyExists.into()));
    }
    std::fs::rename(&from, &to).map_err(failed)?;
    // The write-ahead log can hold the newest changes, so it has to stay with its database.
    let wal = beside(&from, "-wal");
    if wal.exists()
        && let Err(e) = std::fs::rename(&wal, beside(&to, "-wal"))
    {
        std::fs::rename(&to, &from).map_err(failed)?;
        return Err(failed(e));
    }
    // Only an index of the log, which SQLite rebuilds; but an old one mustn't be left for the new database.
    let shm = beside(&from, "-shm");
    if shm.exists()
        && let Err(e) = std::fs::rename(&shm, beside(&to, "-shm"))
    {
        tracing::warn!("couldn't move {}: {e}", shm.display());
    }
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{AppCore, profiles::tests::silent};

    fn folder() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nimbus-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    async fn failure(dir: &Path) -> StartupFailure {
        let error = AppCore::start(dir, |_| silent()).await.err().expect("it can't start");
        explain_failed_start(dir, &error)
    }

    #[tokio::test]
    async fn a_damaged_database_is_set_aside_whole_and_a_new_one_works() {
        let dir = folder();
        std::fs::write(dir.join("nimbus.db"), "this is not a database, just some text that is long enough").unwrap();
        std::fs::write(dir.join("nimbus.db-wal"), "newest changes").unwrap();
        let f = failure(&dir).await;
        assert_eq!(f.problem, StartupProblem::DamagedDatabase);
        assert!(!f.message.is_empty() && f.data_dir == dir.display().to_string());
        assert!(dir.join("nimbus.db").exists(), "nothing is moved until asked");

        std::fs::write(dir.join("nimbus.db-wal"), "newest changes").unwrap();
        let aside = set_database_aside(&dir).unwrap();
        assert!(std::fs::read_to_string(&aside).unwrap().starts_with("this is not a database"));
        assert_eq!(std::fs::read_to_string(format!("{}-wal", aside.display())).unwrap(), "newest changes");
        AppCore::start(&dir, |_| silent()).await.unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_database_from_a_newer_version_is_told_apart_from_a_damaged_one() {
        let dir = folder();
        drop(Store::open(&dir.join("nimbus.db")).unwrap());
        rusqlite::Connection::open(dir.join("nimbus.db")).unwrap().pragma_update(None, "user_version", 9999).unwrap();
        assert_eq!(failure(&dir).await.problem, StartupProblem::NewerDatabase);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn a_database_that_can_not_be_reached_is_not_called_damaged() {
        let dir = folder();
        std::fs::create_dir(dir.join("nimbus.db")).unwrap(); // can't be opened as a file
        assert_eq!(failure(&dir).await.problem, StartupProblem::Other);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
