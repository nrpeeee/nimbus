//! Local SQLite persistence.
//!
//! Every user-visible change and its sync-outbox entry are written in one
//! transaction, so a crash can never leave saved progress without a pending
//! sync operation (or the reverse).

use chrono::{DateTime, Duration, SubsecRound, Utc};
use nimbus_domain::{MediaId, MediaSummary, PlaybackProgress, ProgressKey};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::Path;
use std::sync::atomic::{AtomicI64, Ordering};

const MIGRATIONS: &[&str] = &[
    include_str!("../../../migrations/local/0001_init.sql"),
    include_str!("../../../migrations/local/0002_sync.sql"),
    include_str!("../../../migrations/local/0003_indexes.sql"),
    include_str!("../../../migrations/local/0004_constraints_and_indexes.sql"),
    include_str!("../../../migrations/local/0005_vault_and_collections.sql"),
    include_str!("../../../migrations/local/0006_nimbus_connect.sql"),
    include_str!("../../../migrations/local/0007_repair_connect_pairings.sql"),
];

mod collections;
mod connect;
mod sync;
pub use collections::{CollectionRow, RatingRow, SKIPPED_FEATURED_KEY, VaultRow};
pub use connect::PairedDeviceRow;
pub use sync::{ApplyOutcome, SyncSnapshot};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("stored data is corrupt: {0}")]
    Corrupt(String),
    #[error("database schema version {found} is newer than this app supports ({supported})")]
    TooNew { found: i64, supported: i64 },
}

impl StoreError {
    /// The database itself can't be used, rather than something around it (another program has it open, the disk is
    /// full, there is no permission) that may pass.
    pub fn is_damage(&self) -> bool {
        use rusqlite::ErrorCode::*;
        match self {
            Self::Corrupt(_) => true,
            Self::TooNew { .. } => false,
            Self::Sqlite(e) => !matches!(
                e.sqlite_error_code(),
                Some(
                    DatabaseBusy
                        | DatabaseLocked
                        | CannotOpen
                        | SystemIoFailure
                        | DiskFull
                        | PermissionDenied
                        | ReadOnly
                        | OutOfMemory
                        | OperationInterrupted
                        | OperationAborted
                        | FileLockingProtocolFailed
                )
            ),
        }
    }
}

pub type Result<T> = std::result::Result<T, StoreError>;

fn now() -> String {
    Utc::now().to_rfc3339()
}

/// How far this device's clock is behind (or, if negative, ahead of) the sync server's, in milliseconds.
static CLOCK_OFFSET_MS: AtomicI64 = AtomicI64::new(0);

/// Date changes by the sync server's clock from now on. Between devices the newest change wins, so a device whose clock
/// is wrong would otherwise lose every conflict, or win every one. It is the device's clock, so this is for all stores.
pub fn set_clock_offset(offset: Duration) {
    CLOCK_OFFSET_MS.store(offset.num_milliseconds(), Ordering::Relaxed);
}

/// The time to record for a change to something last changed at `previous`: always later than that, or the change would
/// look older than what it replaced. In whole microseconds, which is what the sync server keeps.
pub fn change_time(previous: Option<DateTime<Utc>>) -> DateTime<Utc> {
    let now = Utc::now().checked_add_signed(Duration::milliseconds(CLOCK_OFFSET_MS.load(Ordering::Relaxed))).unwrap_or_else(Utc::now);
    let after = previous.and_then(|p| p.checked_add_signed(Duration::microseconds(1)));
    after.map_or(now, |a| a.max(now)).trunc_subsecs(6)
}

/// [`change_time`] as stored. `previous` are the times to come after; one that can't be read doesn't count.
fn stamp_after<'a>(previous: impl IntoIterator<Item = &'a Option<String>>) -> String {
    change_time(previous.into_iter().flatten().filter_map(|p| parse_time(p).ok()).max()).to_rfc3339()
}

fn parse_time(s: &str) -> Result<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(s).map(|d| d.with_timezone(&Utc)).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn from_json<T: DeserializeOwned>(s: &str) -> Result<T> {
    serde_json::from_str(s).map_err(|e| StoreError::Corrupt(e.to_string()))
}

fn to_json<T: Serialize>(v: &T) -> String {
    serde_json::to_string(v).expect("domain types serialize")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderRow {
    pub provider_id: String,
    pub protocol: String,
    pub manifest_url: String,
    pub manifest_json: String,
    pub enabled: bool,
    pub position: i64,
}

/// A Continue Watching / history entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchEntry {
    pub summary: MediaSummary,
    pub progress: PlaybackProgress,
    pub video_title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxEntry {
    pub operation_id: String,
    pub entity_type: String,
    pub entity_id: String,
    pub payload: serde_json::Value,
    pub status: String,
    pub attempts: i64,
    pub created_at: String,
}

/// Prepared statements kept for reuse, per database. More than the kinds of statement one page of synced changes can
/// need: a smaller cache (rusqlite's default is 16) would drop statements the next record is about to ask for.
const STATEMENTS_KEPT: usize = 32;

pub struct Store {
    conn: Connection,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    /// A database for one extra profile: the same schema and the same sync outbox as the main database. The sync
    /// engine sends its changes tagged with the profile's id (servers that keep profiles apart), and leaves them
    /// queued for a server that doesn't.
    pub fn open_profile(path: &Path) -> Result<Self> {
        Self::open(path)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.set_prepared_statement_cache_capacity(STATEMENTS_KEPT);
        let mut s = Self { conn };
        s.migrate()?;
        s.ensure_device()?;
        s.migrate_legacy_user_lists()?;
        Ok(s)
    }

    pub fn schema_version(&self) -> Result<i64> {
        Ok(self.conn.query_row("PRAGMA user_version", [], |r| r.get(0))?)
    }

    fn migrate(&mut self) -> Result<()> {
        let current = self.schema_version()?;
        let supported = MIGRATIONS.len() as i64;
        if current < 0 {
            return Err(StoreError::Corrupt(format!("negative schema version {current}")));
        }
        if current > supported {
            return Err(StoreError::TooNew { found: current, supported });
        }
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(current as usize) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
        }
        Ok(())
    }

    fn ensure_device(&self) -> Result<()> {
        self.conn.execute("INSERT OR IGNORE INTO sync_state (id, device_id) VALUES (1, ?1)", params![uuid::Uuid::new_v4().to_string()])?;
        Ok(())
    }

    pub fn device_id(&self) -> Result<String> {
        Ok(self.conn.query_row("SELECT device_id FROM sync_state WHERE id = 1", [], |r| r.get(0))?)
    }

    // ───────────────────────────── outbox ─────────────────────────────

    /// Queue a change. It replaces one to the same record that hasn't been sent, so that the queue can't outgrow the
    /// library. If that one is being sent right now, no harm: this one has an id of its own and stays queued.
    fn enqueue(tx: &Transaction<'_>, entity_type: &str, entity_id: &str, payload: serde_json::Value) -> Result<()> {
        tx.prepare_cached("DELETE FROM sync_outbox WHERE entity_type = ?1 AND entity_id = ?2 AND status = 'pending'")?
            .execute(params![entity_type, entity_id])?;
        tx.prepare_cached(
            "INSERT INTO sync_outbox (operation_id, entity_type, entity_id, payload, created_at) VALUES (?1, ?2, ?3, ?4, ?5)",
        )?
        .execute(params![uuid::Uuid::new_v4().to_string(), entity_type, entity_id, payload.to_string(), now()])?;
        Ok(())
    }

    /// Queue a change to the profile list (kept in the main database): a profile's name and color, or its removal.
    /// `at` is when it happened, so the newest change wins on every device.
    pub fn queue_profile_change(&mut self, id: &str, name: &str, color: &str, deleted: bool, at: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        Self::enqueue(
            &tx,
            "profile",
            id,
            serde_json::json!({"profileId": id, "name": name, "color": color, "deleted": deleted, "at": at}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn pending_outbox(&self, limit: usize) -> Result<Vec<OutboxEntry>> {
        let mut st = self.conn.prepare_cached(
            "SELECT operation_id, entity_type, entity_id, payload, status, attempts, created_at FROM sync_outbox WHERE status = 'pending' ORDER BY rowid LIMIT ?1",
        )?;
        let rows = st.query_map(params![limit as i64], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, String>(6)?,
            ))
        })?;
        rows.map(|r| {
            let (operation_id, entity_type, entity_id, payload, status, attempts, created_at) = r?;
            Ok(OutboxEntry { operation_id, entity_type, entity_id, payload: from_json(&payload)?, status, attempts, created_at })
        })
        .collect()
    }

    pub fn outbox_len(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT COUNT(*) FROM sync_outbox WHERE status = 'pending'", [], |r| r.get(0))?)
    }

    // ───────────────────────────── media cache ─────────────────────────────

    fn upsert_media_tx(tx: &Transaction<'_>, s: &MediaSummary) -> Result<()> {
        tx.execute(
            "INSERT INTO media_items (id, media_type, title, summary_json, cached_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET media_type = excluded.media_type, title = excluded.title,
               summary_json = excluded.summary_json, cached_at = excluded.cached_at",
            params![s.id.to_string(), s.media_type.as_str(), s.name, to_json(s), now()],
        )?;
        Ok(())
    }

    pub fn get_media(&self, id: &MediaId) -> Result<Option<MediaSummary>> {
        let json: Option<String> = self
            .conn
            .prepare_cached("SELECT summary_json FROM media_items WHERE id = ?1")?
            .query_row(params![id.to_string()], |r| r.get(0))
            .optional()?;
        json.map(|j| from_json(&j)).transpose()
    }

    // ───────────────────────────── favorites ─────────────────────────────

    pub fn set_favorite(&mut self, summary: &MediaSummary, favorite: bool) -> Result<()> {
        let tx = self.conn.transaction()?;
        Self::upsert_media_tx(&tx, summary)?;
        let id = summary.id.to_string();
        // Nothing to record when the state is already what was asked for (no tombstone for something never a favorite).
        let row: Option<(bool, Option<String>)> = tx
            .query_row("SELECT deleted_at IS NULL, COALESCE(updated_at, created_at) FROM favorites WHERE media_id = ?1", params![id], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        let (existing, changed_at) = row.map_or((None, None), |(f, at)| (Some(f), at));
        if existing == Some(favorite) || (existing.is_none() && !favorite) {
            tx.commit()?;
            return Ok(());
        }
        let ts = stamp_after([&changed_at]);
        let rev: i64 =
            tx.query_row("SELECT COALESCE(MAX(revision), 0) + 1 FROM favorites WHERE media_id = ?1", params![id], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO favorites (media_id, created_at, revision, deleted_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?2)
             ON CONFLICT(media_id) DO UPDATE SET revision = excluded.revision, deleted_at = excluded.deleted_at, updated_at = excluded.updated_at,
               created_at = CASE WHEN favorites.deleted_at IS NOT NULL THEN excluded.created_at ELSE favorites.created_at END",
            params![id, ts, rev, (!favorite).then(|| ts.clone())],
        )?;
        Self::enqueue(&tx, "favorite", &id, serde_json::json!({"mediaId": id, "favorite": favorite, "revision": rev, "at": ts}))?;
        tx.commit()?;
        Ok(())
    }

    pub fn is_favorite(&self, id: &MediaId) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT deleted_at IS NULL FROM favorites WHERE media_id = ?1", params![id.to_string()], |r| r.get::<_, bool>(0))
            .optional()?
            .unwrap_or(false))
    }

    pub fn favorites(&self) -> Result<Vec<MediaSummary>> {
        let mut st = self.conn.prepare(
            "SELECT m.summary_json FROM favorites f JOIN media_items m ON m.id = f.media_id WHERE f.deleted_at IS NULL ORDER BY f.created_at DESC",
        )?;
        let rows = st.query_map([], |r| r.get::<_, String>(0))?;
        rows.map(|r| from_json(&r?)).collect()
    }

    // ───────────────────────────── progress ─────────────────────────────

    /// Save progress and enqueue it for sync, atomically. Counts as watched by the default rule.
    pub fn save_progress(
        &mut self,
        summary: &MediaSummary,
        video_id: &str,
        video_title: Option<&str>,
        position_ms: i64,
        duration_ms: i64,
    ) -> Result<PlaybackProgress> {
        self.save_progress_at(summary, video_id, video_title, position_ms, duration_ms, nimbus_domain::DEFAULT_WATCHED_PERCENT)
    }

    /// [`Self::save_progress`] with the share of a title that has to play before it counts as watched.
    pub fn save_progress_at(
        &mut self,
        summary: &MediaSummary,
        video_id: &str,
        video_title: Option<&str>,
        position_ms: i64,
        duration_ms: i64,
        watched_percent: u32,
    ) -> Result<PlaybackProgress> {
        let tx = self.conn.transaction()?;
        let progress = Self::save_progress_tx(&tx, summary, video_id, video_title, position_ms, duration_ms, watched_percent)?;
        tx.commit()?;
        Ok(progress)
    }

    /// One progress write inside a transaction the caller commits. A duration of 0 means "not known yet" and keeps
    /// the length already stored for the episode.
    fn save_progress_tx(
        tx: &Transaction<'_>,
        summary: &MediaSummary,
        video_id: &str,
        video_title: Option<&str>,
        position_ms: i64,
        duration_ms: i64,
        watched_percent: u32,
    ) -> Result<PlaybackProgress> {
        Self::upsert_media_tx(tx, summary)?;
        let id = summary.id.to_string();
        let (known_duration, changed_at): (i64, Option<String>) = tx
            .query_row(
                "SELECT duration_ms, updated_at FROM playback_progress WHERE media_id = ?1 AND video_id = ?2",
                params![id, video_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .unwrap_or_default();
        let position_ms = position_ms.max(0);
        let duration_ms = if duration_ms > 0 { duration_ms } else { known_duration.max(0) };
        let completed = nimbus_domain::is_completed_at(position_ms, duration_ms, watched_percent);
        // After any hide of the title as well: watching more of it brings it back to Continue Watching, on every device.
        let mut times: Vec<Option<String>> = tx
            .prepare_cached("SELECT hidden_at FROM playback_progress WHERE media_id = ?1 AND hidden_at IS NOT NULL")?
            .query_map(params![id], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        times.push(changed_at);
        let ts = stamp_after(&times);
        let rev: i64 = tx.query_row(
            "SELECT COALESCE(MAX(revision), 0) + 1 FROM playback_progress WHERE media_id = ?1 AND video_id = ?2",
            params![id, video_id],
            |r| r.get(0),
        )?;
        tx.execute(
            "INSERT INTO playback_progress (media_id, video_id, video_title, position_ms, duration_ms, completed, updated_at, revision, hidden)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, 0)
             ON CONFLICT(media_id, video_id) DO UPDATE SET video_title = COALESCE(excluded.video_title, playback_progress.video_title),
               position_ms = excluded.position_ms, duration_ms = excluded.duration_ms, completed = excluded.completed,
               updated_at = excluded.updated_at, revision = excluded.revision, hidden = 0",
            params![id, video_id, video_title, position_ms, duration_ms, completed, ts, rev],
        )?;
        Self::enqueue(
            tx,
            "progress",
            &format!("{id}|{video_id}"),
            serde_json::json!({"mediaId": id, "videoId": video_id, "videoTitle": video_title, "positionMs": position_ms, "durationMs": duration_ms, "completed": completed, "revision": rev, "at": ts}),
        )?;
        Ok(PlaybackProgress {
            key: ProgressKey { media_id: summary.id.clone(), video_id: video_id.to_owned() },
            position_ms,
            duration_ms,
            completed,
            updated_at: parse_time(&ts)?,
            revision: rev,
        })
    }

    fn progress_from_row(r: &rusqlite::Row<'_>, base: usize) -> rusqlite::Result<(String, String, i64, i64, bool, String, i64)> {
        Ok((r.get(base)?, r.get(base + 1)?, r.get(base + 2)?, r.get(base + 3)?, r.get(base + 4)?, r.get(base + 5)?, r.get(base + 6)?))
    }

    fn build_progress(t: (String, String, i64, i64, bool, String, i64)) -> Result<PlaybackProgress> {
        let (media_id, video_id, position_ms, duration_ms, completed, updated_at, revision) = t;
        Ok(PlaybackProgress {
            key: ProgressKey {
                media_id: media_id.parse().map_err(|e: nimbus_domain::DomainError| StoreError::Corrupt(e.to_string()))?,
                video_id,
            },
            position_ms,
            duration_ms,
            completed,
            updated_at: parse_time(&updated_at)?,
            revision,
        })
    }

    const PROGRESS_COLS: &'static str = "p.media_id, p.video_id, p.position_ms, p.duration_ms, p.completed, p.updated_at, p.revision";

    pub fn get_progress(&self, key: &ProgressKey) -> Result<Option<PlaybackProgress>> {
        let sql = format!("SELECT {} FROM playback_progress p WHERE p.media_id = ?1 AND p.video_id = ?2", Self::PROGRESS_COLS);
        self.conn
            .query_row(&sql, params![key.media_id.to_string(), key.video_id], |r| Self::progress_from_row(r, 0))
            .optional()?
            .map(Self::build_progress)
            .transpose()
    }

    /// All progress rows for a title (one per episode for series).
    pub fn progress_for_media(&self, id: &MediaId) -> Result<Vec<PlaybackProgress>> {
        let sql = format!("SELECT {} FROM playback_progress p WHERE p.media_id = ?1 ORDER BY p.updated_at DESC", Self::PROGRESS_COLS);
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params![id.to_string()], |r| Self::progress_from_row(r, 0))?;
        rows.map(|r| Self::build_progress(r?)).collect()
    }

    /// `filter` applies to the row chosen for each title; `candidates` says which of a title's rows may be chosen
    /// (the latest one that qualifies).
    fn watch_entries(&self, filter: &str, candidates: &str, limit: usize) -> Result<Vec<WatchEntry>> {
        let sql = format!(
            "SELECT m.summary_json, p.video_title, {cols} FROM playback_progress p JOIN media_items m ON m.id = p.media_id
             WHERE p.rowid = (SELECT p2.rowid FROM playback_progress p2 WHERE p2.media_id = p.media_id AND {candidates} ORDER BY p2.updated_at DESC, p2.rowid DESC LIMIT 1)
             AND {filter} ORDER BY p.updated_at DESC, p.rowid DESC LIMIT ?1",
            cols = Self::PROGRESS_COLS
        );
        let mut st = self.conn.prepare(&sql)?;
        let rows = st.query_map(params![limit as i64], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, Self::progress_from_row(r, 2)?))
        })?;
        rows.map(|r| {
            let (summary, video_title, p) = r?;
            Ok(WatchEntry { summary: from_json(&summary)?, progress: Self::build_progress(p)?, video_title })
        })
        .collect()
    }

    /// Titles in progress, most recent first.
    pub fn continue_watching(&self, limit: usize) -> Result<Vec<WatchEntry>> {
        // The latest row that means something: an episode reset to zero doesn't hide another one still in progress.
        self.watch_entries("p.hidden = 0 AND p.completed = 0 AND p.position_ms > 0", "(p2.completed = 1 OR p2.position_ms > 0)", limit)
    }

    /// Everything watched, most recent first. A row reset to zero by hand ("remove from history") doesn't count.
    pub fn history(&self, limit: usize) -> Result<Vec<WatchEntry>> {
        self.watch_entries("1 = 1", "(p2.completed = 1 OR p2.position_ms > 0)", limit)
    }

    /// Mark one movie or episode watched or unwatched by hand. This is an ordinary progress write, so it
    /// reaches the other devices through sync like playing it would.
    pub fn set_watched(&mut self, summary: &MediaSummary, video_id: &str, watched: bool) -> Result<PlaybackProgress> {
        let known = self.get_progress(&ProgressKey { media_id: summary.id.clone(), video_id: video_id.to_owned() })?;
        // Never played: there is no length to be "all of", so any positive length stands in for it.
        let duration = known.as_ref().map(|p| p.duration_ms).filter(|d| *d > 0).unwrap_or(1);
        self.save_progress(summary, video_id, None, if watched { duration } else { 0 }, duration)
    }

    /// Take a title out of the history: every episode (or just `video_id`) goes back to unwatched.
    /// Returns how many entries changed.
    pub fn clear_history(&mut self, summary: &MediaSummary, video_id: Option<&str>) -> Result<usize> {
        let rows = self.progress_for_media(&summary.id)?;
        // One transaction: a title is cleared whole or not at all.
        let tx = self.conn.transaction()?;
        let mut changed = 0;
        for p in rows.into_iter().filter(|p| video_id.is_none_or(|v| p.key.video_id == v)) {
            if p.position_ms > 0 || p.completed {
                Self::save_progress_tx(&tx, summary, &p.key.video_id, None, 0, p.duration_ms, nimbus_domain::DEFAULT_WATCHED_PERCENT)?;
                changed += 1;
            }
        }
        tx.commit()?;
        Ok(changed)
    }

    /// Hide a title from Continue Watching without losing its history.
    pub fn hide_from_continue_watching(&mut self, id: &MediaId) -> Result<()> {
        let tx = self.conn.transaction()?;
        let times: Vec<Option<String>> = tx
            .prepare("SELECT updated_at FROM playback_progress WHERE media_id = ?1 UNION ALL SELECT hidden_at FROM playback_progress WHERE media_id = ?1")?
            .query_map(params![id.to_string()], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let ts = stamp_after(&times);
        let n = tx.execute(
            "UPDATE playback_progress SET hidden = 1, hidden_at = ?2 WHERE media_id = ?1 AND hidden = 0",
            params![id.to_string(), ts],
        )?;
        if n > 0 {
            Self::enqueue(&tx, "progress", &id.to_string(), serde_json::json!({"mediaId": id.to_string(), "hidden": true, "at": ts}))?;
        }
        tx.commit()?;
        Ok(())
    }

    // ───────────────────────────── preferences ─────────────────────────────

    pub fn get_pref<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let v: Option<String> =
            self.conn.query_row("SELECT value_json FROM user_preferences WHERE key = ?1", params![key], |r| r.get(0)).optional()?;
        v.map(|s| from_json(&s)).transpose()
    }

    pub fn set_pref<T: Serialize>(&mut self, key: &str, value: &T, sync: bool) -> Result<()> {
        let json = to_json(value);
        let tx = self.conn.transaction()?;
        let unchanged: bool = tx
            .query_row("SELECT value_json = ?2 FROM user_preferences WHERE key = ?1", params![key, json], |r| r.get(0))
            .optional()?
            .unwrap_or(false);
        if unchanged {
            return Ok(());
        }
        let rev: i64 =
            tx.query_row("SELECT COALESCE(MAX(revision), 0) + 1 FROM user_preferences WHERE key = ?1", params![key], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO user_preferences (key, value_json, revision, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, revision = excluded.revision, updated_at = excluded.updated_at",
            params![key, json, rev, now()],
        )?;
        if sync {
            Self::enqueue(
                &tx,
                "preference",
                key,
                serde_json::json!({"key": key, "value": serde_json::from_str::<serde_json::Value>(&json).unwrap_or_default(), "revision": rev}),
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn delete_pref(&mut self, key: &str) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM user_preferences WHERE key = ?1", params![key])? > 0)
    }

    // ───────────────────────────── providers ─────────────────────────────

    pub fn providers(&self) -> Result<Vec<ProviderRow>> {
        let mut st = self.conn.prepare("SELECT provider_id, protocol, manifest_url, manifest_json, enabled, position FROM provider_installs ORDER BY position, installed_at")?;
        let rows = st.query_map([], |r| {
            Ok(ProviderRow {
                provider_id: r.get(0)?,
                protocol: r.get(1)?,
                manifest_url: r.get(2)?,
                manifest_json: r.get(3)?,
                enabled: r.get(4)?,
                position: r.get(5)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
    }

    /// Insert or refresh a provider, keeping its position and enabled flag if it exists.
    pub fn upsert_provider(&mut self, provider_id: &str, protocol: &str, manifest_url: &str, manifest_json: &str) -> Result<()> {
        let tx = self.conn.transaction()?;
        let pos: i64 = tx.query_row("SELECT COALESCE(MAX(position), -1) + 1 FROM provider_installs", [], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO provider_installs (provider_id, protocol, manifest_url, manifest_json, enabled, position, installed_at)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)
             ON CONFLICT(provider_id) DO UPDATE SET protocol = excluded.protocol, manifest_url = excluded.manifest_url, manifest_json = excluded.manifest_json",
            params![provider_id, protocol, manifest_url, manifest_json, pos, now()],
        )?;
        Self::enqueue(
            &tx,
            "provider",
            provider_id,
            serde_json::json!({"providerId": provider_id, "manifestUrl": manifest_url, "installed": true}),
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_provider_enabled(&mut self, provider_id: &str, enabled: bool) -> Result<bool> {
        Ok(self.conn.execute("UPDATE provider_installs SET enabled = ?2 WHERE provider_id = ?1", params![provider_id, enabled])? > 0)
    }

    pub fn move_provider(&mut self, provider_id: &str, up: bool) -> Result<()> {
        let rows = self.providers()?;
        let Some(i) = rows.iter().position(|r| r.provider_id == provider_id) else { return Ok(()) };
        let j = if up { i.checked_sub(1) } else { (i + 1 < rows.len()).then_some(i + 1) };
        let Some(j) = j else { return Ok(()) };
        let tx = self.conn.transaction()?;
        let mut order: Vec<&str> = rows.iter().map(|r| r.provider_id.as_str()).collect();
        order.swap(i, j);
        for (pos, id) in order.iter().enumerate() {
            tx.execute("UPDATE provider_installs SET position = ?2 WHERE provider_id = ?1", params![id, pos as i64])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn remove_provider(&mut self, provider_id: &str) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let n = tx.execute("DELETE FROM provider_installs WHERE provider_id = ?1", params![provider_id])?;
        if n > 0 {
            Self::enqueue(&tx, "provider", provider_id, serde_json::json!({"providerId": provider_id, "installed": false}))?;
        }
        tx.commit()?;
        Ok(n > 0)
    }

    // ───────────────────────────── metadata cache ─────────────────────────────

    pub fn cache_get(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT payload FROM metadata_cache WHERE cache_key = ?1 AND expires_at > ?2", params![key, now()], |r| r.get(0))
            .optional()?)
    }

    /// Like `cache_get` but ignores expiry; used when the provider is unreachable.
    pub fn cache_get_stale(&self, key: &str) -> Result<Option<String>> {
        Ok(self.conn.query_row("SELECT payload FROM metadata_cache WHERE cache_key = ?1", params![key], |r| r.get(0)).optional()?)
    }

    pub fn cache_put(&mut self, key: &str, payload: &str, ttl: Duration) -> Result<()> {
        self.conn.execute(
            "INSERT INTO metadata_cache (cache_key, payload, expires_at) VALUES (?1, ?2, ?3)
             ON CONFLICT(cache_key) DO UPDATE SET payload = excluded.payload, expires_at = excluded.expires_at",
            params![key, payload, (Utc::now() + ttl).to_rfc3339()],
        )?;
        Ok(())
    }

    pub fn cache_prune(&mut self, older_than: Duration) -> Result<usize> {
        Ok(self.conn.execute("DELETE FROM metadata_cache WHERE expires_at < ?1", params![(Utc::now() - older_than).to_rfc3339()])?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::MediaType;

    fn summary(id: &str) -> MediaSummary {
        MediaSummary {
            id: MediaId::from_stremio(id).unwrap(),
            media_type: MediaType::Movie,
            name: format!("Title {id}"),
            poster: None,
            poster_shape: Default::default(),
            release_info: None,
            rating: None,
            genres: vec![],
            description: None,
            provider_id: "p".into(),
            alternate_ids: vec![],
            epg_now: None,
            epg_next: None,
        }
    }

    #[test]
    fn migrates_and_reopens() {
        let dir = std::env::temp_dir().join(format!("nimbus-store-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("t.db");
        let dev = {
            let s = Store::open(&path).unwrap();
            assert_eq!(s.schema_version().unwrap(), 7);
            s.device_id().unwrap()
        };
        let index: i64 = Connection::open(&path)
            .unwrap()
            .query_row("SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = 'playback_progress_media_updated'", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(index, 1, "the Continue Watching index is created");
        let s = Store::open(&path).unwrap();
        assert_eq!(s.device_id().unwrap(), dev, "device id is stable");
        drop(s);
        // Simulate a database from a newer app version.
        let c = Connection::open(&path).unwrap();
        c.pragma_update(None, "user_version", 99).unwrap();
        drop(c);
        assert!(matches!(Store::open(&path), Err(StoreError::TooNew { found: 99, .. })));
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn progress_and_outbox_are_atomic() {
        let mut s = Store::open_in_memory().unwrap();
        let m = summary("tt1");
        let p = s.save_progress(&m, "", None, 60_000, 100_000).unwrap();
        assert_eq!(p.revision, 1);
        assert!(!p.completed);
        let p2 = s.save_progress(&m, "", None, 95_000, 100_000).unwrap();
        assert_eq!(p2.revision, 2);
        assert!(p2.completed);
        let first = s.pending_outbox(10).unwrap();
        assert_eq!(first.len(), 1, "only the latest is worth sending");
        assert_eq!(first[0].payload["revision"], 2);
        assert_eq!(first[0].entity_type, "progress");
        // Ids are unique idempotency keys: when the server answers the one it was sent, a newer one stays queued.
        s.save_progress(&m, "", None, 96_000, 100_000).unwrap();
        s.delete_outbox(&[first[0].operation_id.clone()]).unwrap();
        assert_eq!(s.pending_outbox(10).unwrap()[0].payload["revision"], 3);
    }

    #[test]
    fn failed_transaction_leaves_nothing_behind() {
        let mut s = Store::open_in_memory().unwrap();
        let m = summary("tt1");
        // Negative inputs are clamped, but a CHECK violation inside the same
        // transaction must roll back the outbox insert too.
        s.conn.execute_batch("CREATE TRIGGER boom BEFORE INSERT ON sync_outbox BEGIN SELECT RAISE(ABORT, 'boom'); END;").unwrap();
        assert!(s.save_progress(&m, "", None, 10, 100).is_err());
        assert!(s.get_progress(&ProgressKey { media_id: m.id.clone(), video_id: String::new() }).unwrap().is_none());
        assert_eq!(s.outbox_len().unwrap(), 0);
    }

    #[test]
    fn continue_watching_shows_latest_episode_per_title() {
        let mut s = Store::open_in_memory().unwrap();
        let mut show = summary("tt9");
        show.media_type = MediaType::Series;
        s.save_progress(&show, "tt9:1:1", Some("Pilot"), 2_000_000, 2_400_000).unwrap(); // completed (< 2 min left)
        std::thread::sleep(std::time::Duration::from_millis(5));
        s.save_progress(&show, "tt9:1:2", Some("Second"), 600_000, 2_400_000).unwrap();
        s.save_progress(&summary("tt2"), "", None, 0, 100_000).unwrap(); // never really started
        let cw = s.continue_watching(10).unwrap();
        assert_eq!(cw.len(), 1);
        assert_eq!(cw[0].progress.key.video_id, "tt9:1:2");
        assert_eq!(cw[0].video_title.as_deref(), Some("Second"));
        assert_eq!(s.progress_for_media(&show.id).unwrap().len(), 2);
        s.hide_from_continue_watching(&show.id).unwrap();
        assert!(s.continue_watching(10).unwrap().is_empty());
        // Hiding keeps the show in the history. tt2 never got anywhere, so it isn't history: a row at
        // zero is how "remove from history" is recorded (and synced), so it can't be told apart from one.
        assert_eq!(s.history(10).unwrap().len(), 1);
    }

    #[test]
    fn watched_can_be_set_by_hand_and_history_can_be_cleared() {
        let mut s = Store::open_in_memory().unwrap();
        let show = summary("tt9");
        s.save_progress(&show, "tt9:1:1", Some("First"), 600_000, 600_000).unwrap();
        s.save_progress(&show, "tt9:1:2", Some("Second"), 100_000, 600_000).unwrap();
        // Marking the in-progress episode watched finishes it; it leaves Continue Watching.
        let p = s.set_watched(&show, "tt9:1:2", true).unwrap();
        assert!(p.completed && p.position_ms == 600_000);
        assert!(s.continue_watching(10).unwrap().is_empty());
        // Unwatching the latest episode falls back to the earlier one in the history, not to nothing.
        let p = s.set_watched(&show, "tt9:1:2", false).unwrap();
        assert!(!p.completed && p.position_ms == 0 && p.duration_ms == 600_000);
        let h = s.history(10).unwrap();
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].progress.key.video_id, "tt9:1:1");
        // Something never played can be marked watched too.
        let movie = summary("tt5");
        assert!(s.set_watched(&movie, "", true).unwrap().completed);
        assert_eq!(s.history(10).unwrap().len(), 2);
        // Clearing a title resets all of its episodes, and the changes are queued for sync.
        assert_eq!(s.clear_history(&show, None).unwrap(), 1);
        assert_eq!(s.history(10).unwrap().len(), 1);
        let queued = s.pending_outbox(10).unwrap().pop().unwrap();
        assert_eq!((queued.entity_id.as_str(), &queued.payload["positionMs"]), ("imdb:tt9|tt9:1:1", &serde_json::json!(0)));
        assert_eq!(s.clear_history(&show, None).unwrap(), 0, "nothing left to clear");
        assert_eq!(s.clear_history(&movie, Some("other")).unwrap(), 0);
        assert_eq!(s.clear_history(&movie, Some("")).unwrap(), 1);
        assert!(s.history(10).unwrap().is_empty());
    }

    #[test]
    fn a_profile_database_keeps_its_own_library_and_its_own_sync_queue() {
        let dir = std::env::temp_dir().join(format!("nimbus-profile-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut main = Store::open(&dir.join("main.db")).unwrap();
        let mut kid = Store::open_profile(&dir.join("kid.db")).unwrap();
        let m = summary("tt1");
        main.set_favorite(&m, true).unwrap();
        main.save_progress(&m, "", None, 50_000, 100_000).unwrap();
        kid.set_favorite(&summary("tt2"), true).unwrap();
        kid.save_progress(&summary("tt2"), "", None, 10_000, 100_000).unwrap();
        kid.hide_from_continue_watching(&summary("tt2").id).unwrap();
        kid.set_pref("settings", &"kid", true).unwrap();
        // Each library holds only its own titles.
        assert_eq!(main.favorites().unwrap()[0].name, "Title tt1");
        assert_eq!(kid.favorites().unwrap().len(), 1);
        assert_eq!(kid.favorites().unwrap()[0].name, "Title tt2");
        assert!(main.get_progress(&ProgressKey { media_id: summary("tt2").id, video_id: String::new() }).unwrap().is_none());
        // Each database queues its own changes; the sync engine tags the profile database's with the profile id.
        let kid_queue = kid.pending_outbox(10).unwrap();
        assert!(
            kid_queue.iter().all(|e| e.payload["mediaId"] == "imdb:tt2" || e.entity_type == "preference"),
            "nothing of the main library leaks in"
        );
        assert!(kid_queue.len() >= 3);
        assert!(main.pending_outbox(10).unwrap().iter().all(|e| e.payload["mediaId"] != "imdb:tt2"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn favorites_use_tombstones() {
        let mut s = Store::open_in_memory().unwrap();
        let m = summary("tt1");
        s.set_favorite(&m, true).unwrap();
        assert!(s.is_favorite(&m.id).unwrap());
        s.set_favorite(&m, false).unwrap();
        assert!(!s.is_favorite(&m.id).unwrap());
        assert!(s.favorites().unwrap().is_empty());
        let tomb: Option<String> = s.conn.query_row("SELECT deleted_at FROM favorites", [], |r| r.get(0)).unwrap();
        assert!(tomb.is_some(), "row kept as a tombstone");
        let out = s.pending_outbox(10).unwrap();
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].payload["favorite"], false);
        assert_eq!(out[0].payload["revision"], 2);
    }

    #[test]
    fn repeating_a_favorite_state_records_nothing() {
        let mut s = Store::open_in_memory().unwrap();
        let m = summary("tt1");
        s.set_favorite(&m, false).unwrap(); // never a favorite: no tombstone
        assert_eq!(s.outbox_len().unwrap(), 0);
        s.set_favorite(&m, true).unwrap();
        s.set_favorite(&m, true).unwrap(); // already one: nothing new
        assert_eq!(s.outbox_len().unwrap(), 1);
        let rows: i64 = s.conn.query_row("SELECT COUNT(*) FROM favorites", [], |r| r.get(0)).unwrap();
        assert_eq!(rows, 1);
    }

    #[test]
    fn an_unknown_length_keeps_the_known_one_and_a_reset_episode_does_not_hide_another() {
        let mut s = Store::open_in_memory().unwrap();
        let m = summary("tt1");
        s.save_progress(&m, "", None, 10_000, 100_000).unwrap();
        let p = s.save_progress(&m, "", None, 20_000, 0).unwrap(); // the player doesn't know the length yet
        assert_eq!(p.duration_ms, 100_000);

        let mut show = summary("tt9");
        show.media_type = MediaType::Series;
        s.save_progress(&show, "tt9:1:1", Some("One"), 600_000, 2_400_000).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        s.save_progress(&show, "tt9:1:2", Some("Two"), 900_000, 2_400_000).unwrap();
        s.clear_history(&show, Some("tt9:1:2")).unwrap(); // episode two goes back to zero
        let cw = s.continue_watching(10).unwrap();
        assert!(cw.iter().any(|e| e.progress.key.video_id == "tt9:1:1"), "episode one is still in progress");
    }

    #[test]
    fn prefs_and_providers_and_cache() {
        let mut s = Store::open_in_memory().unwrap();
        s.set_pref("theme", &"dark", true).unwrap();
        s.set_pref("theme", &"dark", true).unwrap(); // unchanged: no new outbox entry
        assert_eq!(s.get_pref::<String>("theme").unwrap().as_deref(), Some("dark"));
        assert_eq!(s.outbox_len().unwrap(), 1);

        s.upsert_provider("a", "stremio", "https://a/manifest.json", "{}").unwrap();
        s.upsert_provider("b", "stremio", "https://b/manifest.json", "{}").unwrap();
        s.set_provider_enabled("a", false).unwrap();
        s.upsert_provider("a", "stremio", "https://a2/manifest.json", "{}").unwrap();
        let p = s.providers().unwrap();
        assert_eq!(p[0].provider_id, "a");
        assert!(!p[0].enabled, "refresh keeps the enabled flag");
        assert_eq!(p[0].manifest_url, "https://a2/manifest.json");
        s.move_provider("b", true).unwrap();
        assert_eq!(s.providers().unwrap()[0].provider_id, "b");
        assert!(s.remove_provider("a").unwrap());
        assert_eq!(s.providers().unwrap().len(), 1);

        s.cache_put("k", "v", Duration::seconds(60)).unwrap();
        assert_eq!(s.cache_get("k").unwrap().as_deref(), Some("v"));
        s.cache_put("old", "v", Duration::seconds(-10)).unwrap();
        assert_eq!(s.cache_get("old").unwrap(), None);
        assert_eq!(s.cache_get_stale("old").unwrap().as_deref(), Some("v"));
    }
}
