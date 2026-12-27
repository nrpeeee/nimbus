//! Store operations used by the sync engine: outbox upkeep, the server
//! cursor, and merging records pulled from the server.
//!
//! Remote records are applied with the same rule the server uses: a change
//! wins only if it happened later (event time) than what this device has.
//! Equal times are this device's own changes coming back and are skipped.

use super::{Result, Store, from_json, now, parse_time, stamp_after, to_json};
use chrono::{DateTime, Utc};
use nimbus_domain::{MediaId, MediaSummary};
use nimbus_sync_protocol::{Record, still_hidden};
use rusqlite::{OptionalExtension, Transaction, params};

/// What changed locally after applying remote records.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ApplyOutcome {
    pub library_changed: bool,
    pub settings_changed: bool,
    pub vault_changed: bool,
    pub applied: usize,
}

/// Sync bookkeeping kept in `sync_state`.
#[derive(Debug, Clone, PartialEq)]
pub struct SyncSnapshot {
    pub device_id: String,
    pub cursor: Option<String>,
    pub last_success_at: Option<String>,
}

fn time(s: &str) -> Result<DateTime<Utc>> {
    parse_time(s)
}

impl Store {
    // ── outbox ──

    /// Remove operations the server has answered (applied, superseded,
    /// duplicate or rejected).
    pub fn delete_outbox(&mut self, operation_ids: &[String]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in operation_ids {
            tx.prepare_cached("DELETE FROM sync_outbox WHERE operation_id = ?1")?.execute(params![id])?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn bump_outbox_attempts(&mut self, operation_ids: &[String]) -> Result<()> {
        let tx = self.conn.transaction()?;
        for id in operation_ids {
            tx.prepare_cached("UPDATE sync_outbox SET attempts = attempts + 1 WHERE operation_id = ?1")?.execute(params![id])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Keep only the newest pending operation per record. Changes are
    /// last-writer-wins, so older ones for the same record could only ever be
    /// superseded; dropping them keeps a long offline period (or hours of
    /// playback progress) from turning into thousands of requests.
    pub fn compact_outbox(&mut self) -> Result<usize> {
        Ok(self.conn.execute(
            "DELETE FROM sync_outbox WHERE status = 'pending' AND rowid NOT IN (
                SELECT MAX(rowid) FROM sync_outbox WHERE status = 'pending'
                GROUP BY entity_type, entity_id
            )",
            [],
        )?)
    }

    // ── sync_state ──

    pub fn sync_snapshot(&self) -> Result<SyncSnapshot> {
        Ok(self.conn.query_row("SELECT device_id, server_cursor, last_success_at FROM sync_state WHERE id = 1", [], |r| {
            Ok(SyncSnapshot { device_id: r.get(0)?, cursor: r.get(1)?, last_success_at: r.get(2)? })
        })?)
    }

    pub fn set_sync_cursor(&mut self, cursor: Option<&str>) -> Result<()> {
        self.conn.execute("UPDATE sync_state SET server_cursor = ?1 WHERE id = 1", params![cursor])?;
        Ok(())
    }

    pub fn mark_sync_success(&mut self) -> Result<String> {
        let ts = now();
        self.conn.execute("UPDATE sync_state SET last_success_at = ?1 WHERE id = 1", params![ts])?;
        Ok(ts)
    }

    /// A revoked device id is dead on the server; the next sign-in registers
    /// as a new device. Also forgets the cursor.
    pub fn rotate_device_id(&mut self) -> Result<String> {
        let id = uuid::Uuid::new_v4().to_string();
        self.conn
            .execute("UPDATE sync_state SET device_id = ?1, server_cursor = NULL, last_success_at = NULL WHERE id = 1", params![id])?;
        Ok(id)
    }

    /// Re-queue the whole local library for upload (after signing in to an
    /// account, or after the cloud copy was deleted), so the server ends up
    /// with everything this device knows. Last-writer-wins makes this safe to
    /// repeat.
    pub fn enqueue_full_upload(&mut self, settings_fields: &[(String, serde_json::Value)]) -> Result<usize> {
        let tx = self.conn.transaction()?;
        let mut n = 0;
        let favs: Vec<(String, Option<String>, Option<String>, String)> = {
            let mut st = tx.prepare("SELECT media_id, deleted_at, updated_at, created_at FROM favorites")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (id, deleted, updated, created) in favs {
            let at = updated.unwrap_or(created);
            Self::enqueue(&tx, "favorite", &id, serde_json::json!({"mediaId": id, "favorite": deleted.is_none(), "at": at}))?;
            n += 1;
        }
        type Row = (String, String, Option<String>, i64, i64, bool, String, Option<String>);
        let progs: Vec<Row> = {
            let mut st = tx.prepare(
                "SELECT media_id, video_id, video_title, position_ms, duration_ms, completed, updated_at, hidden_at FROM playback_progress",
            )?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?)))?
                .collect::<rusqlite::Result<_>>()?
        };
        // Compared as times, not as text: the stored spellings of one moment can differ.
        let mut hides: std::collections::BTreeMap<String, DateTime<Utc>> = Default::default();
        for (id, video, title, pos, dur, completed, at, hidden_at) in progs {
            Self::enqueue(
                &tx,
                "progress",
                &format!("{id}|{video}"),
                serde_json::json!({"mediaId": id, "videoId": video, "videoTitle": title, "positionMs": pos.max(0), "durationMs": dur.max(0), "completed": completed, "at": at}),
            )?;
            n += 1;
            if let Some(h) = hidden_at {
                let parsed = time(&h)?;
                hides.entry(id).and_modify(|e| *e = (*e).max(parsed)).or_insert(parsed);
            }
        }
        for (id, at) in hides {
            Self::enqueue(&tx, "progress", &id, serde_json::json!({"mediaId": id, "hidden": true, "at": at.to_rfc3339()}))?;
            n += 1;
        }
        for (field, value) in settings_fields {
            let key = format!("settings.{field}");
            let at: String = tx
                .prepare_cached("SELECT at FROM pref_clock WHERE key = ?1")?
                .query_row(params![key], |r| r.get(0))
                .optional()?
                .unwrap_or_else(|| "1970-01-01T00:00:00+00:00".into());
            Self::enqueue(&tx, "preference", &key, serde_json::json!({"key": key, "value": value, "at": at}))?;
            n += 1;
        }
        let cols: Vec<(String, String, Option<String>, String)> = {
            let mut st = tx.prepare("SELECT id, name, deleted_at, updated_at FROM collections")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (id, name, deleted, at) in cols {
            Self::enqueue(
                &tx,
                "collection",
                &id,
                serde_json::json!({"collectionId": id, "name": name, "deleted": deleted.is_some(), "at": at}),
            )?;
            n += 1;
        }
        let citems: Vec<(String, String, Option<String>, String)> = {
            let mut st = tx.prepare("SELECT collection_id, media_id, deleted_at, updated_at FROM collection_items")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (cid, mid, deleted, at) in citems {
            Self::enqueue(
                &tx,
                "collection_item",
                &format!("{cid}|{mid}"),
                serde_json::json!({"collectionId": cid, "mediaId": mid, "removed": deleted.is_some(), "at": at}),
            )?;
            n += 1;
        }
        let ratings: Vec<(String, Option<i64>, Option<String>, String)> = {
            let mut st = tx.prepare("SELECT media_id, stars, deleted_at, updated_at FROM ratings")?;
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<rusqlite::Result<_>>()?
        };
        for (mid, stars, deleted, at) in ratings {
            let s = if deleted.is_some() { None } else { stars.map(|v| v.clamp(1, 5) as u8) };
            Self::enqueue(&tx, "rating", &mid, serde_json::json!({"mediaId": mid, "stars": s, "at": at}))?;
            n += 1;
        }
        tx.commit()?;
        Ok(n)
    }

    // ── settings, per field ──

    /// Change some fields of a preference blob and enqueue one sync operation (`settings.<field>`) for each that
    /// `syncs`, all in one transaction. The rest stays as stored, whatever the caller last saw: a pull may have changed
    /// it since. `base` supplies fields that aren't stored yet. Returns the blob as it now is.
    pub fn set_pref_fields(
        &mut self,
        key: &str,
        base: serde_json::Map<String, serde_json::Value>,
        changed: &[(String, serde_json::Value)],
        syncs: impl Fn(&str) -> bool,
    ) -> Result<serde_json::Value> {
        let ts = now();
        let tx = self.conn.transaction()?;
        let stored: Option<String> =
            tx.query_row("SELECT value_json FROM user_preferences WHERE key = ?1", params![key], |r| r.get(0)).optional()?;
        let mut blob = base;
        if let Some(serde_json::Value::Object(stored)) = stored.as_deref().map(from_json).transpose()? {
            blob.extend(stored);
        }
        blob.extend(changed.iter().cloned());
        let blob = serde_json::Value::Object(blob);
        let json = blob.to_string();
        if changed.is_empty() && stored.as_deref() == Some(json.as_str()) {
            // Nothing for sync to carry, and the blob is the same: no write, no new revision.
            return Ok(blob);
        }
        let rev: i64 =
            tx.query_row("SELECT COALESCE(MAX(revision), 0) + 1 FROM user_preferences WHERE key = ?1", params![key], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO user_preferences (key, value_json, revision, updated_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, revision = excluded.revision, updated_at = excluded.updated_at",
            params![key, json, rev, ts],
        )?;
        for (field, v) in changed.iter().filter(|(field, _)| syncs(field)) {
            let k = format!("{key}.{field}");
            let changed_at: Option<String> =
                tx.query_row("SELECT at FROM pref_clock WHERE key = ?1", params![k], |r| r.get(0)).optional()?;
            let ts = stamp_after([&changed_at]);
            tx.execute("INSERT INTO pref_clock (key, at) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET at = excluded.at", params![k, ts])?;
            Self::enqueue(&tx, "preference", &k, serde_json::json!({"key": k, "value": v, "at": ts}))?;
        }
        tx.commit()?;
        Ok(blob)
    }

    pub fn video_title(&self, media: &MediaId, video_id: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .prepare_cached("SELECT video_title FROM playback_progress WHERE media_id = ?1 AND video_id = ?2")?
            .query_row(params![media.to_string(), video_id], |r| r.get(0))
            .optional()?
            .flatten())
    }

    // ── applying remote records ──

    fn ensure_media_tx(tx: &Transaction<'_>, s: &MediaSummary) -> Result<()> {
        // Keep a richer local summary if we have one.
        tx.prepare_cached("INSERT INTO media_items (id, media_type, title, summary_json, cached_at) VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT(id) DO NOTHING")?.execute(params![s.id.to_string(), s.media_type.as_str(), s.name, to_json(s), now()],
        )?;
        Ok(())
    }

    /// Merge records from the server. `settings_key` is the local preference
    /// blob that `settings.<field>` records update.
    pub fn apply_sync_records(&mut self, records: &[Record], settings_key: &str) -> Result<ApplyOutcome> {
        let tx = self.conn.transaction()?;
        let mut out = ApplyOutcome::default();
        for rec in records {
            match rec {
                Record::Favorite { media, favorite, at, .. } => {
                    let id = media.id.to_string();
                    let local: Option<(Option<String>, String)> = tx
                        .prepare_cached("SELECT updated_at, created_at FROM favorites WHERE media_id = ?1")?
                        .query_row(params![id], |r| Ok((r.get(0)?, r.get(1)?)))
                        .optional()?;
                    if let Some((u, c)) = local
                        && time(&u.unwrap_or(c))? >= *at
                    {
                        continue;
                    }
                    Self::ensure_media_tx(&tx, &media.to_summary())?;
                    let ts = at.to_rfc3339();
                    tx.prepare_cached(
                        "INSERT INTO favorites (media_id, created_at, revision, deleted_at, updated_at) VALUES (?1, ?2, 1, ?3, ?2)
                         ON CONFLICT(media_id) DO UPDATE SET revision = favorites.revision + 1, deleted_at = excluded.deleted_at,
                           updated_at = excluded.updated_at,
                           created_at = CASE WHEN favorites.deleted_at IS NOT NULL THEN excluded.created_at ELSE favorites.created_at END",
                    )?
                    .execute(params![id, ts, (!favorite).then(|| ts.clone())])?;
                    out.library_changed = true;
                    out.applied += 1;
                }
                Record::Progress { media, video_id, video_title, position_ms, duration_ms, completed, at, hidden_at, .. } => {
                    let id = media.id.to_string();
                    // Whatever a remote record claims, a stored position or length is never negative.
                    let duration_ms = (*duration_ms).max(0);
                    let position_ms = (*position_ms).max(0);
                    let local: Option<(String, Option<String>)> = tx
                        .prepare_cached("SELECT updated_at, hidden_at FROM playback_progress WHERE media_id = ?1 AND video_id = ?2")?
                        .query_row(params![id, video_id], |r| Ok((r.get(0)?, r.get(1)?)))
                        .optional()?;
                    let local_at = local.as_ref().map(|(u, _)| time(u)).transpose()?;
                    let local_hidden = local.as_ref().and_then(|(_, h)| h.as_deref()).map(time).transpose()?;
                    let hidden = match (local_hidden, *hidden_at) {
                        (Some(a), Some(b)) => Some(a.max(b)),
                        (a, b) => a.or(b),
                    };
                    let newer = local_at.is_none_or(|l| *at > l);
                    if newer {
                        Self::ensure_media_tx(&tx, &media.to_summary())?;
                        let row_at = *at;
                        tx.prepare_cached("INSERT INTO playback_progress (media_id, video_id, video_title, position_ms, duration_ms, completed, updated_at, revision, hidden, hidden_at)
                             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 1, ?8, ?9)
                             ON CONFLICT(media_id, video_id) DO UPDATE SET video_title = COALESCE(excluded.video_title, playback_progress.video_title),
                               position_ms = excluded.position_ms, duration_ms = excluded.duration_ms, completed = excluded.completed,
                               updated_at = excluded.updated_at, revision = playback_progress.revision + 1,
                               hidden = excluded.hidden, hidden_at = excluded.hidden_at")?.execute(params![
                                id,
                                video_id,
                                video_title,
                                position_ms,
                                duration_ms,
                                completed,
                                row_at.to_rfc3339(),
                                still_hidden(hidden, row_at),
                                hidden.map(|h| h.to_rfc3339())
                            ],
                        )?;
                        out.library_changed = true;
                        out.applied += 1;
                    } else if hidden != local_hidden {
                        // Only the hide is new: apply it to this device's row.
                        let row_at = local_at.unwrap_or(*at);
                        tx.prepare_cached(
                            "UPDATE playback_progress SET hidden = ?3, hidden_at = ?4 WHERE media_id = ?1 AND video_id = ?2",
                        )?
                        .execute(params![
                            id,
                            video_id,
                            still_hidden(hidden, row_at),
                            hidden.map(|h| h.to_rfc3339())
                        ])?;
                        out.library_changed = true;
                        out.applied += 1;
                    }
                }
                // The profile list lives in the app's profile blob, not in a library: the app applies it.
                Record::Profile { .. } => {}
                Record::ExtensionVault { ciphertext_b64, nonce_b64, salt_b64, kdf_iters, at, .. } => {
                    // The server's copy always replaces the local one, even an older one with a change still to be
                    // sent: that change is kept in the app's vault record and merged back in before uploading.
                    tx.prepare_cached("DELETE FROM sync_outbox WHERE entity_type = 'extension_vault' AND status = 'pending'")?
                        .execute([])?;
                    tx.prepare_cached(
                        "INSERT INTO extension_vault (id, ciphertext_b64, nonce_b64, salt_b64, kdf_iters, updated_at, revision)
                         VALUES (1, ?1, ?2, ?3, ?4, ?5, 1)
                         ON CONFLICT(id) DO UPDATE SET ciphertext_b64 = excluded.ciphertext_b64, nonce_b64 = excluded.nonce_b64,
                           salt_b64 = excluded.salt_b64, kdf_iters = excluded.kdf_iters, updated_at = excluded.updated_at,
                           revision = extension_vault.revision + 1",
                    )?
                    .execute(params![ciphertext_b64, nonce_b64, salt_b64, *kdf_iters as i64, at.to_rfc3339()])?;
                    out.vault_changed = true;
                    out.applied += 1;
                }
                Record::Collection { collection_id, name, deleted, at, .. } => {
                    let local: Option<String> = tx
                        .prepare_cached("SELECT updated_at FROM collections WHERE id = ?1")?
                        .query_row(params![collection_id], |r| r.get(0))
                        .optional()?;
                    if let Some(l) = local
                        && time(&l)? >= *at
                    {
                        continue;
                    }
                    let ts = at.to_rfc3339();
                    let deleted_at = deleted.then(|| ts.clone());
                    let stored_name = if name.trim().is_empty() { "Untitled" } else { name.trim() };
                    tx.prepare_cached("INSERT INTO collections (id, name, created_at, updated_at, revision, deleted_at)
                         VALUES (?1, ?2, ?3, ?3, 1, ?4)
                         ON CONFLICT(id) DO UPDATE SET name = CASE WHEN excluded.deleted_at IS NOT NULL THEN collections.name ELSE excluded.name END,
                           updated_at = excluded.updated_at, revision = collections.revision + 1, deleted_at = excluded.deleted_at")?.execute(params![collection_id, stored_name, ts, deleted_at],
                    )?;
                    out.library_changed = true;
                    out.applied += 1;
                }
                Record::CollectionItem { collection_id, media, removed, at, .. } => {
                    let id = media.id.to_string();
                    let local: Option<String> = tx
                        .prepare_cached("SELECT updated_at FROM collection_items WHERE collection_id = ?1 AND media_id = ?2")?
                        .query_row(params![collection_id, id], |r| r.get(0))
                        .optional()?;
                    if let Some(l) = local
                        && time(&l)? >= *at
                    {
                        continue;
                    }
                    Self::ensure_media_tx(&tx, &media.to_summary())?;
                    let ts = at.to_rfc3339();
                    // Ensure parent collection row exists even if the item record arrived before the collection record.
                    tx.prepare_cached(
                        "INSERT INTO collections (id, name, created_at, updated_at, revision, deleted_at)
                         VALUES (?1, 'Untitled', '1970-01-01T00:00:00+00:00', '1970-01-01T00:00:00+00:00', 0, NULL)
                         ON CONFLICT(id) DO NOTHING",
                    )?
                    .execute(params![collection_id])?;
                    let deleted_at = removed.then(|| ts.clone());
                    tx.prepare_cached("INSERT INTO collection_items (collection_id, media_id, added_at, updated_at, revision, deleted_at)
                         VALUES (?1, ?2, ?3, ?3, 1, ?4)
                         ON CONFLICT(collection_id, media_id) DO UPDATE SET updated_at = excluded.updated_at,
                           revision = collection_items.revision + 1, deleted_at = excluded.deleted_at,
                           added_at = CASE WHEN collection_items.deleted_at IS NOT NULL AND excluded.deleted_at IS NULL THEN excluded.added_at ELSE collection_items.added_at END")?.execute(params![collection_id, id, ts, deleted_at],
                    )?;
                    out.library_changed = true;
                    out.applied += 1;
                }
                Record::Rating { media, stars, at, .. } => {
                    let id = media.id.to_string();
                    let local: Option<String> = tx
                        .prepare_cached("SELECT updated_at FROM ratings WHERE media_id = ?1")?
                        .query_row(params![id], |r| r.get(0))
                        .optional()?;
                    if let Some(l) = local
                        && time(&l)? >= *at
                    {
                        continue;
                    }
                    Self::ensure_media_tx(&tx, &media.to_summary())?;
                    let ts = at.to_rfc3339();
                    let clamped = stars.map(|s| s.clamp(1, 5) as i64);
                    let deleted_at = clamped.is_none().then(|| ts.clone());
                    tx.prepare_cached(
                        "INSERT INTO ratings (media_id, stars, updated_at, revision, deleted_at)
                         VALUES (?1, ?2, ?3, 1, ?4)
                         ON CONFLICT(media_id) DO UPDATE SET stars = excluded.stars, updated_at = excluded.updated_at,
                           revision = ratings.revision + 1, deleted_at = excluded.deleted_at",
                    )?
                    .execute(params![id, clamped, ts, deleted_at])?;
                    out.library_changed = true;
                    out.applied += 1;
                }
                Record::Preference { key, value, at, .. } => {
                    let Some(field) = key.strip_prefix(&format!("{settings_key}.")) else { continue };
                    if field.is_empty() || field.contains('.') {
                        continue;
                    }
                    let local: Option<String> =
                        tx.prepare_cached("SELECT at FROM pref_clock WHERE key = ?1")?.query_row(params![key], |r| r.get(0)).optional()?;
                    if let Some(l) = local
                        && time(&l)? >= *at
                    {
                        continue;
                    }
                    let current: Option<String> = tx
                        .prepare_cached("SELECT value_json FROM user_preferences WHERE key = ?1")?
                        .query_row(params![settings_key], |r| r.get(0))
                        .optional()?;
                    // A stored `null` (or anything that isn't an object) starts the settings over rather than failing the sync.
                    let mut obj: serde_json::Map<String, serde_json::Value> = match current {
                        Some(j) => match from_json::<serde_json::Value>(&j)? {
                            serde_json::Value::Object(m) => m,
                            _ => serde_json::Map::new(),
                        },
                        None => serde_json::Map::new(),
                    };
                    obj.insert(field.to_owned(), value.clone());
                    let ts = now();
                    tx.prepare_cached(
                        "INSERT INTO user_preferences (key, value_json, revision, updated_at) VALUES (?1, ?2, 1, ?3)
                         ON CONFLICT(key) DO UPDATE SET value_json = excluded.value_json, revision = user_preferences.revision + 1,
                           updated_at = excluded.updated_at",
                    )?
                    .execute(params![settings_key, serde_json::Value::Object(obj).to_string(), ts])?;
                    tx.prepare_cached("INSERT INTO pref_clock (key, at) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET at = excluded.at")?
                        .execute(params![key, at.to_rfc3339()])?;
                    out.settings_changed = true;
                    out.applied += 1;
                }
            }
        }
        tx.commit()?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use nimbus_domain::MediaType;
    use nimbus_sync_protocol::SyncMedia;

    fn media(id: &str) -> SyncMedia {
        SyncMedia {
            id: id.parse().unwrap(),
            media_type: MediaType::Series,
            name: format!("Remote {id}"),
            poster: None,
            poster_shape: Default::default(),
            release_info: None,
        }
    }
    fn far(s: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(4_000_000_000 + s, 0).unwrap()
    }
    fn old(s: i64) -> DateTime<Utc> {
        Utc.timestamp_opt(1_000_000_000 + s, 0).unwrap()
    }

    /// Every kind of record in turn, many times over, so that each statement is used again after all the others.
    #[test]
    fn a_page_of_mixed_records_is_applied_record_by_record() {
        let mut s = Store::open_in_memory().unwrap();
        let mut page = Vec::new();
        for i in 0..40 {
            let (m, at) = (media(&format!("nmock:{i}")), old(i));
            let collection_id = format!("c{i}");
            page.push(Record::Favorite { media: m.clone(), favorite: i % 2 == 0, at, revision: 1, profile: None });
            page.push(Record::Progress {
                media: m.clone(),
                video_id: format!("e{i}"),
                video_title: Some(format!("Episode {i}")),
                position_ms: i,
                duration_ms: 100,
                completed: false,
                at,
                hidden_at: None,
                revision: 1,
                profile: None,
            });
            page.push(Record::CollectionItem {
                collection_id: collection_id.clone(),
                media: m.clone(),
                removed: false,
                at,
                revision: 1,
                profile: None,
            });
            page.push(Record::Collection { collection_id, name: format!("List {i}"), deleted: false, at, revision: 1, profile: None });
            page.push(Record::Rating { media: m, stars: Some((i % 5 + 1) as u8), at, revision: 1, profile: None });
            page.push(Record::Preference { key: format!("settings.f{i}"), value: serde_json::json!(i), at, revision: 1, profile: None });
        }
        assert_eq!(s.apply_sync_records(&page, "settings").unwrap().applied, page.len());
        assert_eq!(s.apply_sync_records(&page, "settings").unwrap().applied, 0, "nothing is newer the second time");
        let settings: serde_json::Value = s.get_pref("settings").unwrap().unwrap();
        for i in 0..40 {
            let id: MediaId = format!("nmock:{i}").parse().unwrap();
            assert_eq!(s.is_favorite(&id).unwrap(), i % 2 == 0);
            assert_eq!(s.video_title(&id, &format!("e{i}")).unwrap(), Some(format!("Episode {i}")));
            assert_eq!(s.progress_for_media(&id).unwrap()[0].position_ms, i);
            assert_eq!(s.get_media(&id).unwrap().unwrap().name, format!("Remote nmock:{i}"));
            assert_eq!(settings[format!("f{i}")], i);
        }
        assert_eq!(s.video_title(&"nmock:1".parse().unwrap(), "e2").unwrap(), None);

        s.enqueue_full_upload(&[]).unwrap();
        let queued = s.pending_outbox(1000).unwrap();
        assert_eq!(queued.len(), 5 * 40);
        let (first, rest) = queued.split_at(50);
        s.delete_outbox(&first.iter().map(|e| e.operation_id.clone()).collect::<Vec<_>>()).unwrap();
        s.bump_outbox_attempts(&[rest[0].operation_id.clone()]).unwrap();
        let left = s.pending_outbox(1000).unwrap();
        assert_eq!(left.len(), 150);
        assert_eq!((left[0].operation_id.as_str(), left[0].attempts, left[1].attempts), (rest[0].operation_id.as_str(), 1, 0));
    }

    #[test]
    fn remote_changes_merge_by_event_time() {
        let mut s = Store::open_in_memory().unwrap();
        let summary = media("nmock:101").to_summary();
        s.set_favorite(&summary, true).unwrap();
        s.save_progress(&summary, "e1", Some("Pilot"), 10_000, 100_000).unwrap();

        // Older remote changes lose to what this device did just now.
        let out = s
            .apply_sync_records(
                &[
                    Record::Favorite { media: media("nmock:101"), favorite: false, at: old(0), revision: 1, profile: None },
                    Record::Progress {
                        media: media("nmock:101"),
                        video_id: "e1".into(),
                        video_title: None,
                        position_ms: 90_000,
                        duration_ms: 100_000,
                        completed: true,
                        at: old(0),
                        hidden_at: None,
                        revision: 1,
                        profile: None,
                    },
                ],
                "settings",
            )
            .unwrap();
        assert_eq!(out.applied, 0);
        assert!(s.is_favorite(&summary.id).unwrap());

        // Newer ones win, and unknown titles are added with the synced summary.
        let out = s
            .apply_sync_records(
                &[
                    Record::Favorite { media: media("nmock:101"), favorite: false, at: far(0), revision: 2, profile: None },
                    Record::Favorite { media: media("nmock:5"), favorite: true, at: far(0), revision: 1, profile: None },
                    Record::Progress {
                        media: media("nmock:101"),
                        video_id: "e2".into(),
                        video_title: Some("Second".into()),
                        position_ms: 30_000,
                        duration_ms: 100_000,
                        completed: false,
                        at: far(1),
                        hidden_at: None,
                        revision: 1,
                        profile: None,
                    },
                    Record::Preference {
                        key: "settings.theme".into(),
                        value: serde_json::json!("light"),
                        at: far(0),
                        revision: 1,
                        profile: None,
                    },
                    Record::Preference {
                        key: "network.approvedHosts".into(),
                        value: serde_json::json!(["x"]),
                        at: far(0),
                        revision: 1,
                        profile: None,
                    },
                ],
                "settings",
            )
            .unwrap();
        assert_eq!(out, ApplyOutcome { library_changed: true, settings_changed: true, vault_changed: false, applied: 4 });
        assert!(!s.is_favorite(&summary.id).unwrap());
        assert_eq!(s.favorites().unwrap()[0].name, "Remote nmock:5");
        let cw = s.continue_watching(10).unwrap();
        assert_eq!(cw[0].video_title.as_deref(), Some("Second"));
        let v: serde_json::Value = s.get_pref("settings").unwrap().unwrap();
        assert_eq!(v["theme"], "light");
        assert!(s.get_pref::<serde_json::Value>("network").unwrap().is_none(), "only settings.* fields apply");

        // A remote hide hides; progress after it shows the title again.
        s.apply_sync_records(
            &[Record::Progress {
                media: media("nmock:101"),
                video_id: "e2".into(),
                video_title: None,
                position_ms: 30_000,
                duration_ms: 100_000,
                completed: false,
                at: far(1),
                hidden_at: Some(far(2)),
                revision: 2,
                profile: None,
            }],
            "settings",
        )
        .unwrap();
        assert!(
            s.continue_watching(10).unwrap().iter().all(|e| e.summary.id.to_string() != "nmock:101" || e.progress.key.video_id != "e2")
        );
    }

    #[test]
    fn the_outbox_holds_only_the_latest_change_per_record() {
        let mut s = Store::open_in_memory().unwrap();
        let m = media("nmock:1").to_summary();
        for p in 1..=50 {
            s.save_progress(&m, "", None, p * 1000, 100_000).unwrap();
        }
        s.set_favorite(&m, true).unwrap();
        s.set_favorite(&m, false).unwrap();
        s.hide_from_continue_watching(&m.id).unwrap();
        let left = s.pending_outbox(10).unwrap();
        assert_eq!(left.len(), 3);
        let prog = left.iter().find(|e| e.entity_type == "progress" && e.payload.get("positionMs").is_some()).unwrap();
        assert_eq!(prog.payload["positionMs"], 50_000);
        assert_eq!(left.iter().find(|e| e.entity_type == "favorite").unwrap().payload["favorite"], false);
    }

    #[test]
    fn device_rotation_and_full_upload() {
        let mut s = Store::open_in_memory().unwrap();
        let before = s.device_id().unwrap();
        s.set_sync_cursor(Some("c5")).unwrap();
        let after = s.rotate_device_id().unwrap();
        assert_ne!(before, after);
        assert_eq!(s.sync_snapshot().unwrap().cursor, None);
        let m = media("nmock:1").to_summary();
        s.set_favorite(&m, true).unwrap();
        s.save_progress(&m, "", None, 1000, 100_000).unwrap();
        s.delete_outbox(&s.pending_outbox(10).unwrap().into_iter().map(|e| e.operation_id).collect::<Vec<_>>()).unwrap();
        let n = s.enqueue_full_upload(&[("theme".into(), serde_json::json!("dark"))]).unwrap();
        assert_eq!(n, 3);
    }
}
