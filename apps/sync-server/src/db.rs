//! PostgreSQL access. Every statement is parameterized and scoped to one
//! user id that came from a verified token, never from the request body.

use chrono::{DateTime, Utc};
use nimbus_sync_protocol::{
    AccountInfo, ChangesPage, DEFAULT_PROFILE, DeviceInfo, MAX_ACCOUNT_PROFILES, OpResult, OpStatus, Operation, PushOp, PushResponse,
    Record, Stamp, SyncMedia, clamp_at, encode_cursor, valid_profile_id,
};
use sqlx::{Acquire, PgPool, Postgres, Transaction};
use uuid::Uuid;

pub type Tx<'a> = Transaction<'a, Postgres>;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error(transparent)]
    Sql(#[from] sqlx::Error),
    #[error("stored data is corrupt: {0}")]
    Corrupt(String),
}

pub type Result<T> = std::result::Result<T, DbError>;

fn media_json(m: &SyncMedia) -> serde_json::Value {
    serde_json::to_value(m).expect("SyncMedia serializes")
}

fn media_from(v: serde_json::Value) -> Result<SyncMedia> {
    serde_json::from_value(v).map_err(|e| DbError::Corrupt(e.to_string()))
}

// ───────────────────────────── users & devices ─────────────────────────────

/// Find or create the user for a verified (issuer, subject).
pub async fn user_for(pool: &PgPool, issuer: &str, subject: &str, display_name: Option<&str>) -> Result<Uuid> {
    let row: Option<(Uuid, Option<String>)> = sqlx::query_as("SELECT id, display_name FROM users WHERE issuer = $1 AND subject = $2")
        .bind(issuer)
        .bind(subject)
        .fetch_optional(pool)
        .await?;
    if let Some((id, name)) = row {
        if display_name.is_some() && name.as_deref() != display_name {
            sqlx::query("UPDATE users SET display_name = $2 WHERE id = $1").bind(id).bind(display_name).execute(pool).await?;
        }
        return Ok(id);
    }
    let id: Uuid = sqlx::query_scalar(
        "INSERT INTO users (id, issuer, subject, display_name) VALUES ($1, $2, $3, $4)
         ON CONFLICT (issuer, subject) DO UPDATE SET display_name = COALESCE(EXCLUDED.display_name, users.display_name)
         RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(issuer)
    .bind(subject)
    .bind(display_name)
    .fetch_one(pool)
    .await?;
    Ok(id)
}

pub enum DeviceState {
    Active,
    Revoked,
    Unknown,
}

/// Check a device and record that it was seen.
/// Fetch a device's registered display name and platform (single primary-key read on SSE connect).
pub async fn device_identity(pool: &PgPool, user: Uuid, device: Uuid) -> Result<Option<(String, String)>> {
    sqlx::query_as("SELECT name, platform FROM devices WHERE user_id = $1 AND id = $2 AND revoked_at IS NULL")
        .bind(user)
        .bind(device)
        .fetch_optional(pool)
        .await
        .map_err(Into::into)
}

/// How often a device's "last seen" time is written. A device polls every minute; writing a row per request would mean
/// a database write for every read the server answers.
const LAST_SEEN_EVERY_SECS: i64 = 300;

/// `revoked_at`, `last_seen_at`, `session_id` of a device.
type DeviceSeen = (Option<DateTime<Utc>>, DateTime<Utc>, Option<String>);

/// Check that a device is registered and not revoked. Its "last seen" time is brought up to date at most every few
/// minutes, and the identity-provider session it uses is remembered when it changes (a device that signs in again
/// gets a new one). Usually this is one read and no write.
pub async fn touch_device(pool: &PgPool, user: Uuid, device: Uuid, session: Option<SessionOf<'_>>) -> Result<DeviceState> {
    let sid = session.map(|s| s.id);
    let row: Option<DeviceSeen> = sqlx::query_as("SELECT revoked_at, last_seen_at, session_id FROM devices WHERE user_id = $1 AND id = $2")
        .bind(user)
        .bind(device)
        .fetch_optional(pool)
        .await?;
    let Some((revoked_at, last_seen, known_session)) = row else { return Ok(DeviceState::Unknown) };
    if revoked_at.is_some() {
        return Ok(DeviceState::Revoked);
    }
    let stale = Utc::now() - last_seen >= chrono::Duration::seconds(LAST_SEEN_EVERY_SECS);
    let new_session = sid.is_some_and(|s| known_session.as_deref() != Some(s));
    // A device must not adopt a session that was already signed out from another device.
    if new_session
        && let Some(session) = session
        && session_revoked_at(pool, session).await?.is_some()
    {
        sqlx::query("UPDATE devices SET revoked_at = COALESCE(revoked_at, now()) WHERE user_id = $1 AND id = $2")
            .bind(user)
            .bind(device)
            .execute(pool)
            .await?;
        return Ok(DeviceState::Revoked);
    }
    if stale || new_session {
        // Still conditional on not being revoked: a revoke between the read and here wins.
        let still_active: Option<Option<DateTime<Utc>>> = sqlx::query_scalar(
            "UPDATE devices SET last_seen_at = now(), session_id = COALESCE($3, session_id)
             WHERE user_id = $1 AND id = $2 AND revoked_at IS NULL RETURNING revoked_at",
        )
        .bind(user)
        .bind(device)
        .bind(sid)
        .fetch_optional(pool)
        .await?;
        if still_active.is_none() {
            return Ok(DeviceState::Revoked);
        }
    }
    Ok(DeviceState::Active)
}

type DeviceRow = (Uuid, String, String, DateTime<Utc>, DateTime<Utc>, Option<DateTime<Utc>>);

fn device_info(r: DeviceRow, current: Uuid) -> DeviceInfo {
    DeviceInfo { id: r.0, name: r.1, platform: r.2, created_at: r.3, last_seen_at: r.4, revoked_at: r.5, current: r.0 == current }
}

/// Register (or rename) a device. Returns `None` if the id was revoked.
pub async fn register_device(
    pool: &PgPool,
    user: Uuid,
    device: Uuid,
    name: &str,
    platform: &str,
    session: Option<&str>,
) -> Result<Option<DeviceInfo>> {
    let row: Option<DeviceRow> = sqlx::query_as(
        "INSERT INTO devices (user_id, id, name, platform, session_id) VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (user_id, id) DO UPDATE SET name = EXCLUDED.name, platform = EXCLUDED.platform, last_seen_at = now(),
           session_id = COALESCE(EXCLUDED.session_id, devices.session_id)
           WHERE devices.revoked_at IS NULL
         RETURNING id, name, platform, created_at, last_seen_at, revoked_at",
    )
    .bind(user)
    .bind(device)
    .bind(name)
    .bind(platform)
    .bind(session)
    .fetch_optional(pool)
    .await?;
    Ok(row.map(|r| device_info(r, device)))
}

pub async fn devices(pool: &PgPool, user: Uuid, current: Uuid) -> Result<Vec<DeviceInfo>> {
    let rows: Vec<DeviceRow> = sqlx::query_as(
        "SELECT id, name, platform, created_at, last_seen_at, revoked_at FROM devices WHERE user_id = $1
         ORDER BY revoked_at IS NOT NULL, last_seen_at DESC",
    )
    .bind(user)
    .fetch_all(pool)
    .await?;
    Ok(rows.into_iter().map(|r| device_info(r, current)).collect())
}

/// Revoke a device. Returns false if the user has no such device.
///
/// The identity-provider session it signed in with is revoked too: no new device can be registered with that
/// session's tokens without a fresh sign-in (see [`session_revoked_at`]), and other devices of this account that
/// signed in through the same session (e.g. two apps in one browser) are signed out with it.
///
/// Unless the device does it to itself (`by`): that is an ordinary sign-out. Nobody lost a device, and ending the
/// browser's session would have the next sign-in there refused.
pub async fn revoke_device(pool: &PgPool, user: Uuid, device: Uuid, by: Uuid) -> Result<bool> {
    let mut tx = pool.begin().await?;
    // `was_active` makes a retried revoke of an already revoked device a no-op, so it can't move the session's
    // cut-off past a sign-in that happened in between.
    let row: Option<(Option<String>, bool)> = sqlx::query_as(
        "WITH prev AS (
             SELECT session_id, revoked_at IS NULL AS was_active FROM devices WHERE user_id = $1 AND id = $2 FOR UPDATE
         )
         UPDATE devices SET revoked_at = COALESCE(revoked_at, now())
         FROM prev WHERE devices.user_id = $1 AND devices.id = $2
         RETURNING devices.session_id, prev.was_active",
    )
    .bind(user)
    .bind(device)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((session, was_active)) = row else { return Ok(false) };
    if was_active
        && device != by
        && let Some(sid) = session
    {
        // Revoking a device that is still active after a fresh sign-in moves the cut-off forward.
        sqlx::query(
            "INSERT INTO ended_sessions (session_key) SELECT session_key(issuer, subject, $2) FROM users WHERE id = $1
             ON CONFLICT (session_key) DO UPDATE SET revoked_at = now(), expires_at = DEFAULT",
        )
        .bind(user)
        .bind(&sid)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE devices SET revoked_at = COALESCE(revoked_at, now()) WHERE user_id = $1 AND session_id = $2")
            .bind(user)
            .bind(&sid)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(true)
}

/// An identity-provider session, and whose it is as the provider names them: that outlives the account row.
#[derive(Debug, Clone, Copy)]
pub struct SessionOf<'a> {
    pub issuer: &'a str,
    pub subject: &'a str,
    pub id: &'a str,
}

/// When this identity-provider session was signed out from another device, if it was. Asking about it keeps the answer
/// around for another year, so a copy of the sign-in that is still being used never outlasts it.
pub async fn session_revoked_at(pool: &PgPool, session: SessionOf<'_>) -> Result<Option<DateTime<Utc>>> {
    Ok(sqlx::query_scalar(
        "UPDATE ended_sessions SET expires_at = now() + interval '1 year'
         WHERE session_key = session_key($1, $2, $3) AND expires_at > now() RETURNING revoked_at",
    )
    .bind(session.issuer)
    .bind(session.subject)
    .bind(session.id)
    .fetch_optional(pool)
    .await?)
}

/// Forget ended sessions nobody has tried for a year.
pub async fn prune_ended_sessions(pool: &PgPool) -> Result<u64> {
    Ok(sqlx::query("DELETE FROM ended_sessions WHERE expires_at <= now()").execute(pool).await?.rows_affected())
}

// ───────────────────────────── push ─────────────────────────────

struct Seq(i64);
impl Seq {
    fn next(&mut self) -> i64 {
        self.0 += 1;
        self.0
    }
    /// Give back the number just taken, when the change it was for wasn't applied: sequence numbers stay gap-free.
    fn back(&mut self) {
        self.0 -= 1;
    }
}

fn status_str(s: OpStatus) -> &'static str {
    match s {
        OpStatus::Applied => "applied",
        OpStatus::Superseded => "superseded",
        OpStatus::Duplicate => "duplicate",
        OpStatus::Rejected => "rejected",
    }
}

/// Apply a batch of operations in one transaction, in order. The user row is
/// locked for the duration, so this user's changes get gap-free, commit-ordered
/// sequence numbers and two devices pushing at once are serialized.
pub async fn push(pool: &PgPool, user: Uuid, device: Uuid, ops: Vec<PushOp>, poster_ok: impl Fn(&str) -> bool) -> Result<PushResponse> {
    if ops.is_empty() {
        // Nothing to apply: report the committed position without taking the row lock that serializes pushes.
        let seq: i64 = sqlx::query_scalar("SELECT change_seq FROM users WHERE id = $1").bind(user).fetch_one(pool).await?;
        return Ok(PushResponse { results: Vec::new(), cursor: encode_cursor(seq) });
    }
    let now = Utc::now();
    let mut tx = pool.begin().await?;
    let start: i64 = sqlx::query_scalar("SELECT change_seq FROM users WHERE id = $1 FOR UPDATE").bind(user).fetch_one(&mut *tx).await?;
    let mut seq = Seq(start);
    let mut results = Vec::with_capacity(ops.len());
    // Which of these operation ids were seen before, in one query rather than one per operation. Ids repeated within
    // this batch are tracked here too, so the second copy is a duplicate of the first, as when they came separately.
    let ids: Vec<Uuid> = ops.iter().map(|o| o.operation_id).collect();
    let mut seen: std::collections::HashMap<Uuid, Option<i64>> = sqlx::query_as::<_, (Uuid, Option<i64>)>(
        "SELECT operation_id, revision FROM sync_operations WHERE user_id = $1 AND operation_id = ANY($2)",
    )
    .bind(user)
    .bind(&ids)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .collect();
    let (mut new_ids, mut new_statuses, mut new_revisions) = (Vec::new(), Vec::new(), Vec::new());
    // Profiles removed from the account: changes for them are refused (a device that hasn't heard yet keeps
    // sending), so a removed profile can't fill up again.
    let mut removed: std::collections::HashSet<String> =
        sqlx::query_scalar("SELECT profile_id FROM profiles WHERE user_id = $1 AND deleted")
            .bind(user)
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
    for PushOp { operation_id, mut op, profile } in ops {
        let profile = profile.unwrap_or_else(|| DEFAULT_PROFILE.to_owned());
        if let Some(revision) = seen.get(&operation_id) {
            results.push(OpResult { operation_id, status: OpStatus::Duplicate, revision: *revision, error: None });
            continue;
        }
        op.clean();
        let checked = if valid_profile_id(&profile) {
            op.validate().map_err(|e| e.to_string())
        } else {
            Err(format!("profile id {profile:?} is not valid"))
        };
        let (status, revision, error) = match checked {
            Err(e) => (OpStatus::Rejected, None, Some(e)),
            Ok(()) if !matches!(op, Operation::Profile { .. }) && removed.contains(&profile) => (OpStatus::Superseded, None, None),
            Ok(()) => {
                *op.at_mut() = clamp_at(op.at(), now);
                strip_poster(&mut op, &poster_ok);
                // In a savepoint, so that a value the database won't take costs this operation and not the whole batch,
                // which the device would then send again forever.
                let before = seq.0;
                let mut one = tx.begin().await?;
                match apply(&mut one, user, device, &profile, &op, &mut seq).await {
                    Ok((s, r)) => {
                        one.commit().await?;
                        if let Operation::Profile { profile_id, deleted: true, .. } = &op
                            && s == OpStatus::Applied
                        {
                            removed.insert(profile_id.clone());
                        }
                        (s, r, None)
                    }
                    Err(e) if is_data_error(&e) => {
                        one.rollback().await?;
                        seq = Seq(before);
                        tracing::warn!("refused a change the database can't hold: {e}");
                        (OpStatus::Rejected, None, Some("the change holds a value that can't be stored".to_owned()))
                    }
                    Err(e) => return Err(e),
                }
            }
        };
        seen.insert(operation_id, revision);
        new_ids.push(operation_id);
        new_statuses.push(status_str(status));
        new_revisions.push(revision);
        results.push(OpResult { operation_id, status, revision, error });
    }
    // The idempotency records for the whole batch in one insert.
    if !new_ids.is_empty() {
        sqlx::query(
            "INSERT INTO sync_operations (user_id, operation_id, device_id, status, revision)
             SELECT $1, o.id, $2, o.status, o.revision FROM UNNEST($3::uuid[], $4::text[], $5::int8[]) AS o(id, status, revision)",
        )
        .bind(user)
        .bind(device)
        .bind(&new_ids)
        .bind(&new_statuses)
        .bind(&new_revisions)
        .execute(&mut *tx)
        .await?;
    }
    if seq.0 != start {
        sqlx::query("UPDATE users SET change_seq = $2 WHERE id = $1").bind(user).bind(seq.0).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(PushResponse { results, cursor: encode_cursor(seq.0) })
}

/// Whether the database refused the values themselves (SQLSTATE classes 22, data exception, and 23, constraint
/// violation), as opposed to being unreachable or busy: trying again would change nothing.
fn is_data_error(e: &DbError) -> bool {
    let DbError::Sql(sqlx::Error::Database(e)) = e else { return false };
    e.code().is_some_and(|c| c.starts_with("22") || c.starts_with("23"))
}

/// A poster URL that might carry a secret is dropped rather than stored.
fn strip_poster(op: &mut Operation, ok: &impl Fn(&str) -> bool) {
    if let Operation::Favorite { media, .. }
    | Operation::Progress { media, .. }
    | Operation::CollectionItem { media, .. }
    | Operation::Rating { media, .. } = op
        && media.poster.as_deref().is_some_and(|p| !ok(p))
    {
        media.poster = None;
    }
}

async fn apply(tx: &mut Tx<'_>, user: Uuid, device: Uuid, profile: &str, op: &Operation, seq: &mut Seq) -> Result<(OpStatus, Option<i64>)> {
    let incoming = Stamp::new(op.at(), device);
    match op {
        Operation::Favorite { media, favorite, at } => {
            let id = media.id.to_string();
            // One statement: the row is only replaced when this change is newer than the stored one.
            let rev: Option<i64> = sqlx::query_scalar(
                "INSERT INTO favorites (user_id, media_id, media, favorite, at, device_id, revision, seq, profile_id)
                 VALUES ($1, $2, $3, $4, $5, $6, 1, $7, $8)
                 ON CONFLICT (user_id, profile_id, media_id) DO UPDATE SET media = EXCLUDED.media, favorite = EXCLUDED.favorite, at = EXCLUDED.at,
                   device_id = EXCLUDED.device_id, revision = favorites.revision + 1, seq = EXCLUDED.seq, updated_at = now()
                 WHERE (favorites.at, favorites.device_id) < (EXCLUDED.at, EXCLUDED.device_id)
                 RETURNING revision",
            )
            .bind(user)
            .bind(&id)
            .bind(media_json(media))
            .bind(favorite)
            .bind(at)
            .bind(device)
            .bind(seq.next())
            .bind(profile)
            .fetch_optional(&mut **tx)
            .await?;
            let Some(rev) = rev else {
                seq.back();
                let rev: i64 =
                    sqlx::query_scalar("SELECT revision FROM favorites WHERE user_id = $1 AND profile_id = $3 AND media_id = $2")
                        .bind(user)
                        .bind(&id)
                        .bind(profile)
                        .fetch_one(&mut **tx)
                        .await?;
                return Ok((OpStatus::Superseded, Some(rev)));
            };
            Ok((OpStatus::Applied, Some(rev)))
        }
        Operation::Progress { media, video_id, video_title, position_ms, duration_ms, completed, at } => {
            let id = media.id.to_string();
            // One statement: whether the title was hidden at or after this change comes from a subquery, and the row is
            // only replaced when this change is newer than the stored one.
            let rev: Option<i64> = sqlx::query_scalar(
                "INSERT INTO playback_progress (user_id, media_id, video_id, media, video_title, position_ms, duration_ms, completed, at, device_id, hidden_at, revision, seq, profile_id)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10,
                   (SELECT h.at FROM progress_hides h WHERE h.user_id = $1 AND h.profile_id = $13 AND h.media_id = $2 AND h.at >= $9),
                   1, $11, $12)
                 ON CONFLICT (user_id, profile_id, media_id, video_id) DO UPDATE SET media = EXCLUDED.media,
                   video_title = COALESCE(EXCLUDED.video_title, playback_progress.video_title),
                   position_ms = EXCLUDED.position_ms, duration_ms = EXCLUDED.duration_ms, completed = EXCLUDED.completed,
                   at = EXCLUDED.at, device_id = EXCLUDED.device_id, hidden_at = EXCLUDED.hidden_at,
                   revision = playback_progress.revision + 1, seq = EXCLUDED.seq, updated_at = now()
                 WHERE (playback_progress.at, playback_progress.device_id) < (EXCLUDED.at, EXCLUDED.device_id)
                 RETURNING revision",
            )
            .bind(user)
            .bind(&id)
            .bind(video_id)
            .bind(media_json(media))
            .bind(video_title)
            .bind(position_ms)
            .bind(duration_ms)
            .bind(completed)
            .bind(at)
            .bind(device)
            .bind(seq.next())
            .bind(profile)
            .bind(profile)
            .fetch_optional(&mut **tx)
            .await?;
            let Some(rev) = rev else {
                seq.back();
                let rev: i64 = sqlx::query_scalar(
                    "SELECT revision FROM playback_progress WHERE user_id = $1 AND profile_id = $4 AND media_id = $2 AND video_id = $3",
                )
                .bind(user)
                .bind(&id)
                .bind(video_id)
                .bind(profile)
                .fetch_one(&mut **tx)
                .await?;
                return Ok((OpStatus::Superseded, Some(rev)));
            };
            Ok((OpStatus::Applied, Some(rev)))
        }
        Operation::HideProgress { media_id, at } => {
            let id = media_id.to_string();
            let stored: Option<(DateTime<Utc>, Uuid)> =
                sqlx::query_as("SELECT at, device_id FROM progress_hides WHERE user_id = $1 AND profile_id = $3 AND media_id = $2")
                    .bind(user)
                    .bind(&id)
                    .bind(profile)
                    .fetch_optional(&mut **tx)
                    .await?;
            if let Some((sat, sdev)) = stored
                && !incoming.beats(&Stamp::new(sat, sdev))
            {
                return Ok((OpStatus::Superseded, None));
            }
            sqlx::query(
                "INSERT INTO progress_hides (user_id, media_id, at, device_id, profile_id) VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (user_id, profile_id, media_id) DO UPDATE SET at = EXCLUDED.at, device_id = EXCLUDED.device_id",
            )
            .bind(user)
            .bind(&id)
            .bind(at)
            .bind(device)
            .bind(profile)
            .execute(&mut **tx)
            .await?;
            // Hide every episode watched up to then; each row gets its own sequence number.
            let rows: Vec<String> = sqlx::query_scalar(
                "SELECT video_id FROM playback_progress WHERE user_id = $1 AND profile_id = $4 AND media_id = $2 AND at <= $3
                   AND (hidden_at IS NULL OR hidden_at < $3) ORDER BY video_id",
            )
            .bind(user)
            .bind(&id)
            .bind(at)
            .bind(profile)
            .fetch_all(&mut **tx)
            .await?;
            for video_id in rows {
                sqlx::query(
                    "UPDATE playback_progress SET hidden_at = $4, revision = revision + 1, seq = $5, updated_at = now()
                     WHERE user_id = $1 AND profile_id = $6 AND media_id = $2 AND video_id = $3",
                )
                .bind(user)
                .bind(&id)
                .bind(&video_id)
                .bind(at)
                .bind(seq.next())
                .bind(profile)
                .execute(&mut **tx)
                .await?;
            }
            Ok((OpStatus::Applied, None))
        }
        Operation::Preference { key, value, at } => {
            let rev: Option<i64> = sqlx::query_scalar(
                "INSERT INTO user_preferences (user_id, key, value, at, device_id, revision, seq, profile_id) VALUES ($1, $2, $3, $4, $5, 1, $6, $7)
                 ON CONFLICT (user_id, profile_id, key) DO UPDATE SET value = EXCLUDED.value, at = EXCLUDED.at, device_id = EXCLUDED.device_id,
                   revision = user_preferences.revision + 1, seq = EXCLUDED.seq, updated_at = now()
                 WHERE (user_preferences.at, user_preferences.device_id) < (EXCLUDED.at, EXCLUDED.device_id)
                 RETURNING revision",
            )
            .bind(user)
            .bind(key)
            .bind(value)
            .bind(at)
            .bind(device)
            .bind(seq.next())
            .bind(profile)
            .fetch_optional(&mut **tx)
            .await?;
            let Some(rev) = rev else {
                seq.back();
                let rev: i64 =
                    sqlx::query_scalar("SELECT revision FROM user_preferences WHERE user_id = $1 AND profile_id = $3 AND key = $2")
                        .bind(user)
                        .bind(key)
                        .bind(profile)
                        .fetch_one(&mut **tx)
                        .await?;
                return Ok((OpStatus::Superseded, Some(rev)));
            };
            Ok((OpStatus::Applied, Some(rev)))
        }
        Operation::Profile { profile_id, name, color, deleted, at } => {
            let stored: Option<(DateTime<Utc>, Uuid, i64, String, String)> =
                sqlx::query_as("SELECT at, device_id, revision, name, color FROM profiles WHERE user_id = $1 AND profile_id = $2")
                    .bind(user)
                    .bind(profile_id)
                    .fetch_optional(&mut **tx)
                    .await?;
            if let Some((sat, sdev, rev, ..)) = &stored
                && !incoming.beats(&Stamp::new(*sat, *sdev))
            {
                return Ok((OpStatus::Superseded, Some(*rev)));
            }
            if stored.is_none() && !deleted {
                let count: i64 = sqlx::query_scalar("SELECT count(*) FROM profiles WHERE user_id = $1 AND NOT deleted")
                    .bind(user)
                    .fetch_one(&mut **tx)
                    .await?;
                if count >= MAX_ACCOUNT_PROFILES {
                    return Ok((OpStatus::Rejected, None));
                }
            }
            // A removal may come without a name and color, but the table wants them: they stay as they were.
            let (name, color) = match stored {
                Some((.., name, color)) if *deleted => (name, color),
                None if *deleted => ("Removed".to_owned(), "#000000".to_owned()),
                _ => (name.trim().to_owned(), color.to_ascii_uppercase()),
            };
            let rev: i64 = sqlx::query_scalar(
                "INSERT INTO profiles (user_id, profile_id, name, color, deleted, at, device_id, revision, seq)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, 1, $8)
                 ON CONFLICT (user_id, profile_id) DO UPDATE SET name = EXCLUDED.name, color = EXCLUDED.color, deleted = EXCLUDED.deleted,
                   at = EXCLUDED.at, device_id = EXCLUDED.device_id, revision = profiles.revision + 1, seq = EXCLUDED.seq, updated_at = now()
                 RETURNING revision",
            )
            .bind(user)
            .bind(profile_id)
            .bind(name)
            .bind(color)
            .bind(deleted)
            .bind(at)
            .bind(device)
            .bind(seq.next())
            .fetch_one(&mut **tx)
            .await?;
            if *deleted {
                // The profile's library goes with it. Other devices learn of the removal from the tombstone above and
                // drop their own copy; they don't need a record per deleted row.
                for table in
                    ["favorites", "playback_progress", "progress_hides", "user_preferences", "collections", "collection_items", "ratings"]
                {
                    // Table names are constants above, never user input.
                    sqlx::query(&format!("DELETE FROM {table} WHERE user_id = $1 AND profile_id = $2"))
                        .bind(user)
                        .bind(profile_id)
                        .execute(&mut **tx)
                        .await?;
                }
            }
            Ok((OpStatus::Applied, Some(rev)))
        }
        Operation::ExtensionVault { ciphertext_b64, nonce_b64, salt_b64, kdf_iters, at } => {
            let rev: Option<i64> = sqlx::query_scalar(
                "INSERT INTO extension_vaults (user_id, ciphertext_b64, nonce_b64, salt_b64, kdf_iters, at, device_id, revision, seq)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, 1, $8)
                 ON CONFLICT (user_id) DO UPDATE SET ciphertext_b64 = EXCLUDED.ciphertext_b64, nonce_b64 = EXCLUDED.nonce_b64,
                   salt_b64 = EXCLUDED.salt_b64, kdf_iters = EXCLUDED.kdf_iters, at = EXCLUDED.at, device_id = EXCLUDED.device_id,
                   revision = extension_vaults.revision + 1, seq = EXCLUDED.seq, updated_at = now()
                 WHERE (extension_vaults.at, extension_vaults.device_id) < (EXCLUDED.at, EXCLUDED.device_id)
                 RETURNING revision",
            )
            .bind(user)
            .bind(ciphertext_b64)
            .bind(nonce_b64)
            .bind(salt_b64)
            .bind(*kdf_iters as i32)
            .bind(at)
            .bind(device)
            .bind(seq.next())
            .fetch_optional(&mut **tx)
            .await?;
            let Some(rev) = rev else {
                seq.back();
                let rev: i64 =
                    sqlx::query_scalar("SELECT revision FROM extension_vaults WHERE user_id = $1").bind(user).fetch_one(&mut **tx).await?;
                return Ok((OpStatus::Superseded, Some(rev)));
            };
            Ok((OpStatus::Applied, Some(rev)))
        }
        Operation::Collection { collection_id, name, deleted, at } => {
            let clean_name = if *deleted { "" } else { name.trim() };
            let rev: Option<i64> = sqlx::query_scalar(
                "INSERT INTO collections (user_id, profile_id, collection_id, name, deleted, at, device_id, revision, seq)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, 1, $8)
                 ON CONFLICT (user_id, profile_id, collection_id) DO UPDATE SET
                   name = CASE WHEN EXCLUDED.deleted THEN collections.name ELSE EXCLUDED.name END,
                   deleted = EXCLUDED.deleted, at = EXCLUDED.at, device_id = EXCLUDED.device_id,
                   revision = collections.revision + 1, seq = EXCLUDED.seq, updated_at = now()
                 WHERE (collections.at, collections.device_id) < (EXCLUDED.at, EXCLUDED.device_id)
                 RETURNING revision",
            )
            .bind(user)
            .bind(profile)
            .bind(collection_id)
            .bind(clean_name)
            .bind(deleted)
            .bind(at)
            .bind(device)
            .bind(seq.next())
            .fetch_optional(&mut **tx)
            .await?;
            let Some(rev) = rev else {
                seq.back();
                let rev: i64 =
                    sqlx::query_scalar("SELECT revision FROM collections WHERE user_id = $1 AND profile_id = $2 AND collection_id = $3")
                        .bind(user)
                        .bind(profile)
                        .bind(collection_id)
                        .fetch_one(&mut **tx)
                        .await?;
                return Ok((OpStatus::Superseded, Some(rev)));
            };
            Ok((OpStatus::Applied, Some(rev)))
        }
        Operation::CollectionItem { collection_id, media, removed, at } => {
            let id = media.id.to_string();
            let rev: Option<i64> = sqlx::query_scalar(
                "INSERT INTO collection_items (user_id, profile_id, collection_id, media_id, media, removed, at, device_id, revision, seq)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 1, $9)
                 ON CONFLICT (user_id, profile_id, collection_id, media_id) DO UPDATE SET
                   media = EXCLUDED.media, removed = EXCLUDED.removed, at = EXCLUDED.at, device_id = EXCLUDED.device_id,
                   revision = collection_items.revision + 1, seq = EXCLUDED.seq, updated_at = now()
                 WHERE (collection_items.at, collection_items.device_id) < (EXCLUDED.at, EXCLUDED.device_id)
                 RETURNING revision",
            )
            .bind(user)
            .bind(profile)
            .bind(collection_id)
            .bind(&id)
            .bind(media_json(media))
            .bind(removed)
            .bind(at)
            .bind(device)
            .bind(seq.next())
            .fetch_optional(&mut **tx)
            .await?;
            let Some(rev) = rev else {
                seq.back();
                let rev: i64 = sqlx::query_scalar(
                    "SELECT revision FROM collection_items WHERE user_id = $1 AND profile_id = $2 AND collection_id = $3 AND media_id = $4",
                )
                .bind(user)
                .bind(profile)
                .bind(collection_id)
                .bind(&id)
                .fetch_one(&mut **tx)
                .await?;
                return Ok((OpStatus::Superseded, Some(rev)));
            };
            Ok((OpStatus::Applied, Some(rev)))
        }
        Operation::Rating { media, stars, at } => {
            let id = media.id.to_string();
            let rev: Option<i64> = sqlx::query_scalar(
                "INSERT INTO ratings (user_id, profile_id, media_id, media, stars, at, device_id, revision, seq)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, 1, $8)
                 ON CONFLICT (user_id, profile_id, media_id) DO UPDATE SET
                   media = EXCLUDED.media, stars = EXCLUDED.stars, at = EXCLUDED.at, device_id = EXCLUDED.device_id,
                   revision = ratings.revision + 1, seq = EXCLUDED.seq, updated_at = now()
                 WHERE (ratings.at, ratings.device_id) < (EXCLUDED.at, EXCLUDED.device_id)
                 RETURNING revision",
            )
            .bind(user)
            .bind(profile)
            .bind(&id)
            .bind(media_json(media))
            .bind(stars.map(i16::from))
            .bind(at)
            .bind(device)
            .bind(seq.next())
            .fetch_optional(&mut **tx)
            .await?;
            let Some(rev) = rev else {
                seq.back();
                let rev: i64 = sqlx::query_scalar("SELECT revision FROM ratings WHERE user_id = $1 AND profile_id = $2 AND media_id = $3")
                    .bind(user)
                    .bind(profile)
                    .bind(&id)
                    .fetch_one(&mut **tx)
                    .await?;
                return Ok((OpStatus::Superseded, Some(rev)));
            };
            Ok((OpStatus::Applied, Some(rev)))
        }
    }
}

// ───────────────────────────── pull ─────────────────────────────

type FavRow = (i64, serde_json::Value, bool, DateTime<Utc>, i64, String);
type ProgRow = (i64, serde_json::Value, String, Option<String>, i64, i64, bool, DateTime<Utc>, Option<DateTime<Utc>>, i64, String);
type PrefRow = (i64, String, serde_json::Value, DateTime<Utc>, i64, String);
type ProfileRow = (i64, String, String, String, bool, DateTime<Utc>, i64);
type VaultRow = (i64, String, String, String, i32, DateTime<Utc>, i64);
type CollectionDbRow = (i64, String, String, bool, DateTime<Utc>, i64, String);
type CollectionItemDbRow = (i64, String, serde_json::Value, bool, DateTime<Utc>, i64, String);
type RatingDbRow = (i64, serde_json::Value, Option<i16>, DateTime<Utc>, i64, String);

/// `profile_id` as records carry it: unset for the main profile, so its records look exactly as they always did.
fn record_profile(p: String) -> Option<String> {
    (p != DEFAULT_PROFILE).then_some(p)
}

/// Records changed after `cursor`, oldest first. All tables are read in one REPEATABLE READ snapshot so a push
/// committing mid-read can't leave a gap behind the returned cursor.
///
/// With `profiles` false (an app that doesn't know about profiles) only the main profile's records are returned and
/// never the profile list; the cursor still moves past everything, so such an app never sees another profile's data.
#[allow(clippy::too_many_arguments)]
pub async fn changes(
    pool: &PgPool,
    user: Uuid,
    device: Uuid,
    cursor: i64,
    limit: usize,
    profiles: bool,
    vault: bool,
    collections: bool,
) -> Result<ChangesPage> {
    let lim = limit as i64 + 1;
    let mut tx = pool.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY").execute(&mut *tx).await?;
    let latest: i64 = sqlx::query_scalar("SELECT change_seq FROM users WHERE id = $1").bind(user).fetch_one(&mut *tx).await?;
    let favs: Vec<FavRow> = sqlx::query_as(
        "SELECT seq, media, favorite, at, revision, profile_id FROM favorites
         WHERE user_id = $1 AND seq > $2 AND ($4 OR profile_id = 'default') ORDER BY seq LIMIT $3",
    )
    .bind(user)
    .bind(cursor)
    .bind(lim)
    .bind(profiles)
    .fetch_all(&mut *tx)
    .await?;
    let progs: Vec<ProgRow> = sqlx::query_as(
        "SELECT seq, media, video_id, video_title, position_ms, duration_ms, completed, at, hidden_at, revision, profile_id
         FROM playback_progress WHERE user_id = $1 AND seq > $2 AND ($4 OR profile_id = 'default') ORDER BY seq LIMIT $3",
    )
    .bind(user)
    .bind(cursor)
    .bind(lim)
    .bind(profiles)
    .fetch_all(&mut *tx)
    .await?;
    let prefs: Vec<PrefRow> = sqlx::query_as(
        "SELECT seq, key, value, at, revision, profile_id FROM user_preferences
         WHERE user_id = $1 AND seq > $2 AND ($4 OR profile_id = 'default') ORDER BY seq LIMIT $3",
    )
    .bind(user)
    .bind(cursor)
    .bind(lim)
    .bind(profiles)
    .fetch_all(&mut *tx)
    .await?;
    let profile_rows: Vec<ProfileRow> = if profiles {
        sqlx::query_as(
            "SELECT seq, profile_id, name, color, deleted, at, revision FROM profiles WHERE user_id = $1 AND seq > $2 ORDER BY seq LIMIT $3",
        )
        .bind(user)
        .bind(cursor)
        .bind(lim)
        .fetch_all(&mut *tx)
        .await?
    } else {
        Vec::new()
    };
    let vault_rows: Vec<VaultRow> = if vault {
        sqlx::query_as(
            "SELECT seq, ciphertext_b64, nonce_b64, salt_b64, kdf_iters, at, revision
             FROM extension_vaults WHERE user_id = $1 AND seq > $2 ORDER BY seq LIMIT $3",
        )
        .bind(user)
        .bind(cursor)
        .bind(lim)
        .fetch_all(&mut *tx)
        .await?
    } else {
        Vec::new()
    };
    let (collection_rows, collection_item_rows, rating_rows): (Vec<CollectionDbRow>, Vec<CollectionItemDbRow>, Vec<RatingDbRow>) =
        if collections {
            let cs = sqlx::query_as(
                "SELECT seq, collection_id, name, deleted, at, revision, profile_id FROM collections
                 WHERE user_id = $1 AND seq > $2 AND ($4 OR profile_id = 'default') ORDER BY seq LIMIT $3",
            )
            .bind(user)
            .bind(cursor)
            .bind(lim)
            .bind(profiles)
            .fetch_all(&mut *tx)
            .await?;
            let cis = sqlx::query_as(
                "SELECT seq, collection_id, media, removed, at, revision, profile_id FROM collection_items
                 WHERE user_id = $1 AND seq > $2 AND ($4 OR profile_id = 'default') ORDER BY seq LIMIT $3",
            )
            .bind(user)
            .bind(cursor)
            .bind(lim)
            .bind(profiles)
            .fetch_all(&mut *tx)
            .await?;
            let rs = sqlx::query_as(
                "SELECT seq, media, stars, at, revision, profile_id FROM ratings
                 WHERE user_id = $1 AND seq > $2 AND ($4 OR profile_id = 'default') ORDER BY seq LIMIT $3",
            )
            .bind(user)
            .bind(cursor)
            .bind(lim)
            .bind(profiles)
            .fetch_all(&mut *tx)
            .await?;
            (cs, cis, rs)
        } else {
            (Vec::new(), Vec::new(), Vec::new())
        };
    tx.commit().await?;

    let mut all: Vec<(i64, Record)> = Vec::with_capacity(
        favs.len()
            + progs.len()
            + prefs.len()
            + profile_rows.len()
            + vault_rows.len()
            + collection_rows.len()
            + collection_item_rows.len()
            + rating_rows.len(),
    );
    for (s, media, favorite, at, revision, p) in favs {
        all.push((s, Record::Favorite { media: media_from(media)?, favorite, at, revision, profile: record_profile(p) }));
    }
    for (s, media, video_id, video_title, position_ms, duration_ms, completed, at, hidden_at, revision, p) in progs {
        all.push((
            s,
            Record::Progress {
                media: media_from(media)?,
                video_id,
                video_title,
                position_ms,
                duration_ms,
                completed,
                at,
                hidden_at,
                revision,
                profile: record_profile(p),
            },
        ));
    }
    for (s, key, value, at, revision, p) in prefs {
        all.push((s, Record::Preference { key, value, at, revision, profile: record_profile(p) }));
    }
    for (s, profile_id, name, color, deleted, at, revision) in profile_rows {
        all.push((s, Record::Profile { profile_id, name, color, deleted, at, revision }));
    }
    for (s, ciphertext_b64, nonce_b64, salt_b64, kdf_iters, at, revision) in vault_rows {
        all.push((s, Record::ExtensionVault { ciphertext_b64, nonce_b64, salt_b64, kdf_iters: kdf_iters.max(0) as u32, at, revision }));
    }
    for (s, collection_id, name, deleted, at, revision, p) in collection_rows {
        all.push((s, Record::Collection { collection_id, name, deleted, at, revision, profile: record_profile(p) }));
    }
    for (s, collection_id, media, removed, at, revision, p) in collection_item_rows {
        all.push((
            s,
            Record::CollectionItem { collection_id, media: media_from(media)?, removed, at, revision, profile: record_profile(p) },
        ));
    }
    for (s, media, stars, at, revision, p) in rating_rows {
        all.push((
            s,
            Record::Rating {
                media: media_from(media)?,
                stars: stars.map(|v| v.clamp(1, 5) as u8),
                at,
                revision,
                profile: record_profile(p),
            },
        ));
    }
    all.sort_by_key(|(s, _)| *s);
    let has_more = all.len() > limit;
    all.truncate(limit);
    let next = if has_more { all.last().map(|(s, _)| *s).unwrap_or(cursor) } else { latest.max(cursor) };
    sqlx::query(
        "INSERT INTO device_cursors (user_id, device_id, cursor) VALUES ($1, $2, $3)
         ON CONFLICT (user_id, device_id) DO UPDATE SET cursor = EXCLUDED.cursor, updated_at = now()",
    )
    .bind(user)
    .bind(device)
    .bind(next)
    .execute(pool)
    .await?;
    Ok(ChangesPage { records: all.into_iter().map(|(_, r)| r).collect(), cursor: encode_cursor(next), has_more })
}

// ───────────────────────────── account ─────────────────────────────

pub async fn account(pool: &PgPool, user: Uuid) -> Result<AccountInfo> {
    let (display_name, created_at): (Option<String>, DateTime<Utc>) =
        sqlx::query_as("SELECT display_name, created_at FROM users WHERE id = $1").bind(user).fetch_one(pool).await?;
    let devices: i64 =
        sqlx::query_scalar("SELECT count(*) FROM devices WHERE user_id = $1 AND revoked_at IS NULL").bind(user).fetch_one(pool).await?;
    let favorites: i64 =
        sqlx::query_scalar("SELECT count(*) FROM favorites WHERE user_id = $1 AND favorite").bind(user).fetch_one(pool).await?;
    let progress: i64 = sqlx::query_scalar("SELECT count(*) FROM playback_progress WHERE user_id = $1").bind(user).fetch_one(pool).await?;
    Ok(AccountInfo { display_name, created_at, devices: devices as usize, favorites, progress })
}

/// Delete everything stored for this user, including the account row and
/// every device registration. Returns the number of records removed. Which
/// sessions were ended stays (hashed, see `ended_sessions`): deleting data
/// must not give a removed device its access back.
pub async fn delete_account_data(pool: &PgPool, user: Uuid) -> Result<i64> {
    let requested = Utc::now();
    let mut tx = pool.begin().await?;
    sqlx::query("SELECT 1 FROM users WHERE id = $1 FOR UPDATE").bind(user).execute(&mut *tx).await?;
    let mut n = 0i64;
    for table in [
        "favorites",
        "playback_progress",
        "progress_hides",
        "user_preferences",
        "profiles",
        "extension_vaults",
        "collections",
        "collection_items",
        "ratings",
        "sync_operations",
        "device_cursors",
        "devices",
    ] {
        // Table names are constants above, never user input.
        n += sqlx::query(&format!("DELETE FROM {table} WHERE user_id = $1")).bind(user).execute(&mut *tx).await?.rows_affected() as i64;
    }
    sqlx::query("DELETE FROM users WHERE id = $1").bind(user).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO account_deletion_jobs (id, requested_at, completed_at, records_deleted) VALUES ($1, $2, now(), $3)")
        .bind(Uuid::new_v4())
        .bind(requested)
        .bind(n)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(n)
}

/// Forget idempotency keys older than `days`. Replaying an operation that old
/// is still safe: its stamp can't beat the state it already produced.
pub async fn prune_operations(pool: &PgPool, days: i64) -> Result<u64> {
    Ok(sqlx::query("DELETE FROM sync_operations WHERE received_at < now() - make_interval(days => $1)")
        .bind(days as i32)
        .execute(pool)
        .await?
        .rows_affected())
}
