//! First-class per-profile collections, star ratings, and the encrypted extension vault.
//!
//! Every write commits the row change and its sync-outbox entry in one SQLite
//! transaction, using tombstones (`deleted_at`) so deletions never resurrect
//! during last-writer-wins sync merging.

use super::{Result, Store, from_json, stamp_after};
use nimbus_domain::MediaSummary;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

const LEGACY_USER_LISTS_KEY: &str = "ui.lists";
const LEGACY_MIGRATED_KEY: &str = "ui.lists.migrated";
pub const SKIPPED_FEATURED_KEY: &str = "ui.skipped";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRow {
    pub id: String,
    pub name: String,
    pub items: Vec<MediaSummary>,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RatingRow {
    pub media: MediaSummary,
    pub stars: u8,
    pub updated_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VaultRow {
    pub ciphertext_b64: String,
    pub nonce_b64: String,
    pub salt_b64: String,
    pub kdf_iters: u32,
    pub updated_at: String,
    pub revision: i64,
}

#[derive(Deserialize)]
struct LegacyLists {
    #[serde(default)]
    ratings: HashMap<String, LegacyRating>,
    #[serde(default)]
    collections: Vec<LegacyCollection>,
    #[serde(default)]
    skipped: HashMap<String, i64>,
}

#[derive(Deserialize)]
struct LegacyRating {
    stars: u8,
    #[serde(default)]
    at: Option<i64>,
    summary: MediaSummary,
}

#[derive(Deserialize)]
struct LegacyCollection {
    id: String,
    name: String,
    #[serde(default)]
    items: Vec<MediaSummary>,
}

fn sanitize_collection_id(raw: &str) -> String {
    let cleaned: String = raw.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_').take(64).collect();
    if cleaned.is_empty() { format!("c{}", uuid::Uuid::new_v4().simple()) } else { cleaned }
}

fn clamp_name(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return "Untitled".into();
    }
    trimmed.chars().filter(|c| !c.is_control()).take(80).collect()
}

fn ms_to_rfc3339(ms: i64) -> Option<String> {
    chrono::DateTime::from_timestamp_millis(ms).map(|dt| dt.to_rfc3339())
}

impl Store {
    // ───────────────────────────── legacy ui.lists migration ─────────────────────────────

    /// Safely and idempotently migrate any existing Desktop `ui.lists` preference blob into the
    /// typed `collections`, `collection_items`, and `ratings` tables. Returns `true` if a legacy
    /// blob was migrated during this call.
    pub fn migrate_legacy_user_lists(&mut self) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let already: Option<String> = tx
            .query_row("SELECT value_json FROM user_preferences WHERE key = ?1", params![LEGACY_MIGRATED_KEY], |r| r.get(0))
            .optional()?;
        if already.as_deref() == Some("true") {
            return Ok(false);
        }
        let raw: Option<String> = tx
            .query_row("SELECT value_json FROM user_preferences WHERE key = ?1", params![LEGACY_USER_LISTS_KEY], |r| r.get(0))
            .optional()?;
        let Some(raw) = raw else {
            return Ok(false);
        };
        let legacy: LegacyLists = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) => {
                // Corrupt or unrecognized JSON blob: mark migrated so startup never loops on it.
                tx.execute(
                    "INSERT INTO user_preferences (key, value_json, revision, updated_at) VALUES (?1, 'true', 1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value_json = 'true', updated_at = excluded.updated_at",
                    params![LEGACY_MIGRATED_KEY, super::now()],
                )?;
                tx.commit()?;
                return Ok(false);
            }
        };

        let ts_now = stamp_after([]);
        for col in legacy.collections {
            let cid = sanitize_collection_id(&col.id);
            let name = clamp_name(&col.name);
            tx.execute(
                "INSERT INTO collections (id, name, created_at, updated_at, revision, deleted_at)
                 VALUES (?1, ?2, ?3, ?3, 1, NULL)
                 ON CONFLICT(id) DO NOTHING",
                params![cid, name, ts_now],
            )?;
            Self::enqueue(
                &tx,
                "collection",
                &cid,
                serde_json::json!({"collectionId": cid, "name": name, "deleted": false, "at": ts_now}),
            )?;
            for item in col.items {
                Self::upsert_media_tx(&tx, &item)?;
                let mid = item.id.to_string();
                tx.execute(
                    "INSERT INTO collection_items (collection_id, media_id, added_at, updated_at, revision, deleted_at)
                     VALUES (?1, ?2, ?3, ?3, 1, NULL)
                     ON CONFLICT(collection_id, media_id) DO NOTHING",
                    params![cid, mid, ts_now],
                )?;
                Self::enqueue(
                    &tx,
                    "collection_item",
                    &format!("{cid}|{mid}"),
                    serde_json::json!({"collectionId": cid, "mediaId": mid, "removed": false, "at": ts_now}),
                )?;
            }
        }

        for r in legacy.ratings.into_values() {
            if !(1..=5).contains(&r.stars) {
                continue;
            }
            Self::upsert_media_tx(&tx, &r.summary)?;
            let mid = r.summary.id.to_string();
            let ts = r.at.and_then(ms_to_rfc3339).unwrap_or_else(|| ts_now.clone());
            tx.execute(
                "INSERT INTO ratings (media_id, stars, updated_at, revision, deleted_at)
                 VALUES (?1, ?2, ?3, 1, NULL)
                 ON CONFLICT(media_id) DO NOTHING",
                params![mid, r.stars as i64, ts],
            )?;
            Self::enqueue(
                &tx,
                "rating",
                &mid,
                serde_json::json!({"mediaId": mid, "stars": r.stars, "at": ts}),
            )?;
        }

        if !legacy.skipped.is_empty() {
            let skipped_json = serde_json::to_string(&legacy.skipped).unwrap_or_else(|_| "{}".into());
            tx.execute(
                "INSERT INTO user_preferences (key, value_json, revision, updated_at) VALUES (?1, ?2, 1, ?3)
                 ON CONFLICT(key) DO NOTHING",
                params![SKIPPED_FEATURED_KEY, skipped_json, ts_now],
            )?;
        }

        tx.execute("DELETE FROM user_preferences WHERE key = ?1", params![LEGACY_USER_LISTS_KEY])?;
        tx.execute(
            "INSERT INTO user_preferences (key, value_json, revision, updated_at) VALUES (?1, 'true', 1, ?2)
             ON CONFLICT(key) DO UPDATE SET value_json = 'true', updated_at = excluded.updated_at",
            params![LEGACY_MIGRATED_KEY, ts_now],
        )?;
        tx.commit()?;
        Ok(true)
    }

    // ───────────────────────────── collections ─────────────────────────────

    pub fn collections(&self) -> Result<Vec<CollectionRow>> {
        let mut st = self.conn.prepare(
            "SELECT id, name, updated_at FROM collections WHERE deleted_at IS NULL ORDER BY created_at ASC, id ASC",
        )?;
        let cols: Vec<(String, String, String)> =
            st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?;
        let mut item_st = self.conn.prepare(
            "SELECT m.summary_json FROM collection_items ci
             JOIN media_items m ON m.id = ci.media_id
             WHERE ci.collection_id = ?1 AND ci.deleted_at IS NULL
             ORDER BY ci.added_at DESC, ci.media_id ASC",
        )?;
        let mut out = Vec::with_capacity(cols.len());
        for (id, name, updated_at) in cols {
            let items: Vec<MediaSummary> = item_st
                .query_map(params![id], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .map(|j| from_json(&j))
                .collect::<Result<_>>()?;
            out.push(CollectionRow { id, name, items, updated_at });
        }
        Ok(out)
    }

    pub fn create_collection(&mut self, id: &str, name: &str) -> Result<CollectionRow> {
        let tx = self.conn.transaction()?;
        let clean_name = clamp_name(name);
        let prev: Option<String> =
            tx.query_row("SELECT updated_at FROM collections WHERE id = ?1", params![id], |r| r.get(0)).optional()?;
        let ts = stamp_after([&prev]);
        let rev: i64 =
            tx.query_row("SELECT COALESCE(MAX(revision), 0) + 1 FROM collections WHERE id = ?1", params![id], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO collections (id, name, created_at, updated_at, revision, deleted_at)
             VALUES (?1, ?2, ?3, ?3, ?4, NULL)
             ON CONFLICT(id) DO UPDATE SET name = excluded.name, updated_at = excluded.updated_at,
               revision = excluded.revision, deleted_at = NULL",
            params![id, clean_name, ts, rev],
        )?;
        Self::enqueue(
            &tx,
            "collection",
            id,
            serde_json::json!({"collectionId": id, "name": clean_name, "deleted": false, "revision": rev, "at": ts}),
        )?;
        tx.commit()?;
        Ok(CollectionRow { id: id.to_owned(), name: clean_name, items: Vec::new(), updated_at: ts })
    }

    pub fn delete_collection(&mut self, id: &str) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let row: Option<(bool, String, String)> = tx
            .query_row(
                "SELECT deleted_at IS NULL, name, updated_at FROM collections WHERE id = ?1",
                params![id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let Some((alive, name, prev_at)) = row else { return Ok(false) };
        if !alive {
            return Ok(false);
        }
        let ts = stamp_after([&Some(prev_at)]);
        let rev: i64 =
            tx.query_row("SELECT COALESCE(MAX(revision), 0) + 1 FROM collections WHERE id = ?1", params![id], |r| r.get(0))?;
        tx.execute(
            "UPDATE collections SET deleted_at = ?2, updated_at = ?2, revision = ?3 WHERE id = ?1",
            params![id, ts, rev],
        )?;
        Self::enqueue(
            &tx,
            "collection",
            id,
            serde_json::json!({"collectionId": id, "name": name, "deleted": true, "revision": rev, "at": ts}),
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Toggle a title in a collection. Returns `true` if the title is now in the collection,
    /// `false` if it was removed.
    pub fn toggle_collection_item(&mut self, collection_id: &str, summary: &MediaSummary) -> Result<bool> {
        let tx = self.conn.transaction()?;
        let alive: Option<bool> = tx
            .query_row("SELECT deleted_at IS NULL FROM collections WHERE id = ?1", params![collection_id], |r| r.get(0))
            .optional()?;
        if alive != Some(true) {
            return Err(super::StoreError::Corrupt(format!("collection '{collection_id}' not found")));
        }
        Self::upsert_media_tx(&tx, summary)?;
        let mid = summary.id.to_string();
        let existing: Option<(bool, String)> = tx
            .query_row(
                "SELECT deleted_at IS NULL, updated_at FROM collection_items WHERE collection_id = ?1 AND media_id = ?2",
                params![collection_id, mid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let (now_present, prev_at) = match existing {
            Some((true, at)) => (false, Some(at)),
            Some((false, at)) => (true, Some(at)),
            None => (true, None),
        };
        let ts = stamp_after([&prev_at]);
        let rev: i64 = tx.query_row(
            "SELECT COALESCE(MAX(revision), 0) + 1 FROM collection_items WHERE collection_id = ?1 AND media_id = ?2",
            params![collection_id, mid],
            |r| r.get(0),
        )?;
        let deleted_at = (!now_present).then(|| ts.clone());
        tx.execute(
            "INSERT INTO collection_items (collection_id, media_id, added_at, updated_at, revision, deleted_at)
             VALUES (?1, ?2, ?3, ?3, ?4, ?5)
             ON CONFLICT(collection_id, media_id) DO UPDATE SET updated_at = excluded.updated_at,
               revision = excluded.revision, deleted_at = excluded.deleted_at,
               added_at = CASE WHEN collection_items.deleted_at IS NOT NULL AND excluded.deleted_at IS NULL THEN excluded.added_at ELSE collection_items.added_at END",
            params![collection_id, mid, ts, rev, deleted_at],
        )?;
        Self::enqueue(
            &tx,
            "collection_item",
            &format!("{collection_id}|{mid}"),
            serde_json::json!({"collectionId": collection_id, "mediaId": mid, "removed": !now_present, "revision": rev, "at": ts}),
        )?;
        tx.commit()?;
        Ok(now_present)
    }

    // ───────────────────────────── ratings ─────────────────────────────

    pub fn ratings(&self) -> Result<Vec<RatingRow>> {
        let mut st = self.conn.prepare(
            "SELECT m.summary_json, r.stars, r.updated_at FROM ratings r
             JOIN media_items m ON m.id = r.media_id
             WHERE r.deleted_at IS NULL AND r.stars IS NOT NULL
             ORDER BY r.updated_at DESC, r.media_id ASC",
        )?;
        let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
        rows.map(|r| {
            let (json, stars, updated_at) = r?;
            Ok(RatingRow { media: from_json(&json)?, stars: stars.clamp(1, 5) as u8, updated_at })
        })
        .collect()
    }

    pub fn set_rating(&mut self, summary: &MediaSummary, stars: Option<u8>) -> Result<()> {
        let tx = self.conn.transaction()?;
        Self::upsert_media_tx(&tx, summary)?;
        let mid = summary.id.to_string();
        let existing: Option<(Option<i64>, Option<String>, String)> = tx
            .query_row(
                "SELECT stars, deleted_at, updated_at FROM ratings WHERE media_id = ?1",
                params![mid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        let (prev_stars, prev_deleted, prev_at) = match existing {
            Some((s, d, a)) => (s, d, Some(a)),
            None => (None, None, None),
        };
        if prev_deleted.is_none() && prev_stars == stars.map(i64::from) {
            return Ok(());
        }
        if prev_stars.is_none() && stars.is_none() {
            return Ok(());
        }
        let ts = stamp_after([&prev_at]);
        let rev: i64 =
            tx.query_row("SELECT COALESCE(MAX(revision), 0) + 1 FROM ratings WHERE media_id = ?1", params![mid], |r| r.get(0))?;
        let deleted_at = stars.is_none().then(|| ts.clone());
        tx.execute(
            "INSERT INTO ratings (media_id, stars, updated_at, revision, deleted_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(media_id) DO UPDATE SET stars = excluded.stars, updated_at = excluded.updated_at,
               revision = excluded.revision, deleted_at = excluded.deleted_at",
            params![mid, stars.map(i64::from), ts, rev, deleted_at],
        )?;
        Self::enqueue(
            &tx,
            "rating",
            &mid,
            serde_json::json!({"mediaId": mid, "stars": stars, "revision": rev, "at": ts}),
        )?;
        tx.commit()?;
        Ok(())
    }

    // ───────────────────────────── extension vault ─────────────────────────────

    pub fn get_extension_vault(&self) -> Result<Option<VaultRow>> {
        self.conn
            .query_row(
                "SELECT ciphertext_b64, nonce_b64, salt_b64, kdf_iters, updated_at, revision FROM extension_vault WHERE id = 1",
                [],
                |r| {
                    Ok(VaultRow {
                        ciphertext_b64: r.get(0)?,
                        nonce_b64: r.get(1)?,
                        salt_b64: r.get(2)?,
                        kdf_iters: r.get::<_, i64>(3)?.max(0) as u32,
                        updated_at: r.get(4)?,
                        revision: r.get(5)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }

    /// Store an encrypted extension vault envelope locally and optionally enqueue it for sync.
    pub fn put_extension_vault(
        &mut self,
        ciphertext_b64: &str,
        nonce_b64: &str,
        salt_b64: &str,
        kdf_iters: u32,
        queue_sync: bool,
    ) -> Result<VaultRow> {
        let tx = self.conn.transaction()?;
        let prev: Option<String> =
            tx.query_row("SELECT updated_at FROM extension_vault WHERE id = 1", [], |r| r.get(0)).optional()?;
        let ts = stamp_after([&prev]);
        let rev: i64 =
            tx.query_row("SELECT COALESCE(MAX(revision), 0) + 1 FROM extension_vault WHERE id = 1", [], |r| r.get(0))?;
        tx.execute(
            "INSERT INTO extension_vault (id, ciphertext_b64, nonce_b64, salt_b64, kdf_iters, updated_at, revision)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET ciphertext_b64 = excluded.ciphertext_b64, nonce_b64 = excluded.nonce_b64,
               salt_b64 = excluded.salt_b64, kdf_iters = excluded.kdf_iters, updated_at = excluded.updated_at,
               revision = excluded.revision",
            params![ciphertext_b64, nonce_b64, salt_b64, kdf_iters as i64, ts, rev],
        )?;
        if queue_sync {
            Self::enqueue(
                &tx,
                "extension_vault",
                "vault",
                serde_json::json!({
                    "ciphertextB64": ciphertext_b64,
                    "nonceB64": nonce_b64,
                    "saltB64": salt_b64,
                    "kdfIters": kdf_iters,
                    "revision": rev,
                    "at": ts
                }),
            )?;
        }
        tx.commit()?;
        Ok(VaultRow {
            ciphertext_b64: ciphertext_b64.to_owned(),
            nonce_b64: nonce_b64.to_owned(),
            salt_b64: salt_b64.to_owned(),
            kdf_iters,
            updated_at: ts,
            revision: rev,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nimbus_domain::MediaType;

    fn summary(id: &str) -> MediaSummary {
        MediaSummary {
            id: id.parse().unwrap(),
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
        }
    }

    #[test]
    fn collections_and_ratings_round_trip_with_tombstones_and_outbox() {
        let mut s = Store::open_in_memory().unwrap();
        let m = summary("imdb:tt1");
        let c = s.create_collection("c1", "Weekend").unwrap();
        assert_eq!(c.name, "Weekend");
        assert!(s.toggle_collection_item("c1", &m).unwrap());
        assert_eq!(s.collections().unwrap()[0].items.len(), 1);
        assert!(!s.toggle_collection_item("c1", &m).unwrap());
        assert!(s.collections().unwrap()[0].items.is_empty());
        assert!(s.delete_collection("c1").unwrap());
        assert!(s.collections().unwrap().is_empty());

        s.set_rating(&m, Some(4)).unwrap();
        assert_eq!(s.ratings().unwrap()[0].stars, 4);
        s.set_rating(&m, None).unwrap();
        assert!(s.ratings().unwrap().is_empty());

        let out = s.pending_outbox(20).unwrap();
        assert!(out.iter().any(|e| e.entity_type == "collection" && e.payload["deleted"] == true));
        assert!(out.iter().any(|e| e.entity_type == "collection_item" && e.payload["removed"] == true));
        assert!(out.iter().any(|e| e.entity_type == "rating" && e.payload["stars"].is_null()));
    }

    #[test]
    fn migrates_legacy_ui_lists_idempotently() {
        let mut s = Store::open_in_memory().unwrap();
        let m = summary("imdb:tt42");
        let legacy = serde_json::json!({
            "ratings": {
                "movie/imdb:tt42": { "stars": 5, "at": 1700000000000i64, "summary": m }
            },
            "collections": [
                { "id": "c_abc", "name": "Favorites Plus", "items": [m] }
            ],
            "skipped": { "movie/imdb:tt99": 1700000000000i64 }
        });
        s.set_pref(LEGACY_USER_LISTS_KEY, &legacy, false).unwrap();
        assert!(s.migrate_legacy_user_lists().unwrap());
        assert!(!s.migrate_legacy_user_lists().unwrap(), "idempotent on second call");

        let cols = s.collections().unwrap();
        assert_eq!(cols.len(), 1);
        assert_eq!(cols[0].id, "c_abc");
        assert_eq!(cols[0].items.len(), 1);

        let ratings = s.ratings().unwrap();
        assert_eq!(ratings.len(), 1);
        assert_eq!(ratings[0].stars, 5);
        assert!(s.get_pref::<serde_json::Value>(LEGACY_USER_LISTS_KEY).unwrap().is_none());
        assert!(s.get_pref::<serde_json::Value>(SKIPPED_FEATURED_KEY).unwrap().is_some());
    }
}
