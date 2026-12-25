//! Schema upgrades from older app versions, and crash safety: a process
//! killed in the middle of writing must leave a consistent database.

use nimbus_domain::{MediaId, MediaSummary, MediaType};
use nimbus_local_store::Store;
use rusqlite::{Connection, params};
use std::path::{Path, PathBuf};
use std::time::Duration;

fn temp_db(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nimbus-{tag}-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("nimbus.db")
}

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
        epg_now: None,
        epg_next: None,
    }
}

/// A database exactly as version 0.1 (schema 1) left it.
fn make_v1(path: &Path) {
    let c = Connection::open(path).unwrap();
    c.execute_batch(include_str!("../../../migrations/local/0001_init.sql")).unwrap();
    c.pragma_update(None, "user_version", 1).unwrap();
    let s = serde_json::to_string(&summary("nmock:1")).unwrap();
    let s2 = serde_json::to_string(&summary("nmock:2")).unwrap();
    c.execute("INSERT INTO media_items VALUES ('nmock:1','movie','Title nmock:1',?1,'2026-01-01T00:00:00+00:00')", params![s]).unwrap();
    c.execute("INSERT INTO media_items VALUES ('nmock:2','movie','Title nmock:2',?1,'2026-01-01T00:00:00+00:00')", params![s2]).unwrap();
    c.execute("INSERT INTO favorites VALUES ('nmock:1','2026-01-01T00:00:00+00:00',1,NULL)", []).unwrap();
    c.execute("INSERT INTO favorites VALUES ('nmock:2','2026-01-01T00:00:00+00:00',2,'2026-01-02T00:00:00+00:00')", []).unwrap();
    c.execute("INSERT INTO playback_progress VALUES ('nmock:1','',NULL,45000,90000,0,'2026-01-03T00:00:00+00:00',3,1)", []).unwrap();
    c.execute(
        "INSERT INTO user_preferences VALUES ('settings','{\"theme\":\"light\",\"quickPlay\":false}',1,'2026-01-01T00:00:00+00:00')",
        [],
    )
    .unwrap();
    c.execute(
        "INSERT INTO sync_outbox (operation_id, entity_type, entity_id, payload, created_at) VALUES
         ('8f1c2f8e-0000-4000-8000-000000000001','preference','settings','{\"key\":\"settings\",\"value\":{\"theme\":\"light\"},\"revision\":1}','2026-01-01T00:00:00+00:00')",
        [],
    )
    .unwrap();
    c.execute("INSERT INTO sync_state (id, device_id) VALUES (1, 'b8a7e0d0-0000-4000-8000-000000000001')", []).unwrap();
}

#[test]
fn upgrades_a_version_1_database_without_losing_anything() {
    let path = temp_db("upgrade");
    make_v1(&path);
    let s = Store::open(&path).unwrap();
    assert_eq!(s.schema_version().unwrap(), 6, "an old database is brought up to the current schema");
    assert_eq!(s.device_id().unwrap(), "b8a7e0d0-0000-4000-8000-000000000001", "device identity survives");
    let id: MediaId = "nmock:1".parse().unwrap();
    assert!(s.is_favorite(&id).unwrap());
    assert!(!s.is_favorite(&"nmock:2".parse().unwrap()).unwrap(), "tombstone survives");
    assert!(s.continue_watching(10).unwrap().is_empty(), "hidden progress stays hidden");
    assert_eq!(s.history(10).unwrap()[0].progress.position_ms, 45000);
    let v: serde_json::Value = s.get_pref("settings").unwrap().unwrap();
    assert_eq!(v["theme"], "light");
    let pending = s.pending_outbox(10).unwrap();
    assert_eq!(pending.len(), 1, "unsent changes from the old version are still queued");
    drop(s);
    // The backfilled columns are filled in.
    let c = Connection::open(&path).unwrap();
    let missing: i64 = c.query_row("SELECT count(*) FROM favorites WHERE updated_at IS NULL", [], |r| r.get(0)).unwrap();
    assert_eq!(missing, 0);
    let hidden_at: Option<String> = c.query_row("SELECT hidden_at FROM playback_progress", [], |r| r.get(0)).unwrap();
    assert!(hidden_at.is_some());
    // Opening again is a no-op.
    drop(c);
    assert_eq!(Store::open(&path).unwrap().schema_version().unwrap(), 6);
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

/// A database as version 0.4 (schema 3) left it, signed out: hours of playback queued, and a title that was hidden and
/// then watched again.
#[test]
fn upgrading_from_schema_3_keeps_when_a_title_was_hidden_and_shrinks_the_queue() {
    let path = temp_db("upgrade3");
    make_v1(&path);
    let c = Connection::open(&path).unwrap();
    c.execute_batch(include_str!("../../../migrations/local/0002_sync.sql")).unwrap();
    c.execute_batch(include_str!("../../../migrations/local/0003_indexes.sql")).unwrap();
    c.pragma_update(None, "user_version", 3).unwrap();
    let hidden = "2026-01-02T00:00:00+00:00";
    c.execute("UPDATE playback_progress SET hidden = 0, hidden_at = ?1", [hidden]).unwrap();
    for n in 0..500 {
        c.execute(
            "INSERT INTO sync_outbox (operation_id, entity_type, entity_id, payload, created_at) VALUES (?1, 'progress', 'nmock:1|', ?2, ?3)",
            params![uuid::Uuid::new_v4().to_string(), format!("{{\"positionMs\":{n}}}"), hidden],
        )
        .unwrap();
    }
    drop(c);

    let mut s = Store::open(&path).unwrap();
    let progress: Vec<_> = s.pending_outbox(1000).unwrap().into_iter().filter(|e| e.entity_type == "progress").collect();
    assert_eq!(progress.len(), 1);
    assert_eq!(progress[0].payload["positionMs"], 499);
    s.save_progress(&summary("nmock:1"), "", None, 50_000, 90_000).unwrap();
    drop(s);
    let c = Connection::open(&path).unwrap();
    let kept: Option<String> = c.query_row("SELECT hidden_at FROM playback_progress", [], |r| r.get(0)).unwrap();
    assert_eq!(kept.as_deref(), Some(hidden), "neither the upgrade nor watching on forgets it");
    drop(c);
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}

const CHILD_ENV: &str = "NIMBUS_CRASH_WRITER_DB";

/// Runs only as the child of `killed_writer_leaves_a_consistent_database`:
/// writes progress and favorites as fast as it can until it is killed.
#[test]
fn crash_writer_child() {
    let Ok(path) = std::env::var(CHILD_ENV) else { return };
    let mut s = Store::open(Path::new(&path)).unwrap();
    let m = summary("nmock:1");
    let mut i = 0i64;
    loop {
        i += 1;
        s.save_progress(&m, "", None, i * 100, 10_000_000).unwrap();
        s.set_favorite(&summary("nmock:2"), i % 2 == 0).unwrap();
    }
}

#[test]
fn killed_writer_leaves_a_consistent_database() {
    let path = temp_db("crash");
    drop(Store::open(&path).unwrap());
    for round in 0..5 {
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "crash_writer_child", "--nocapture", "--test-threads", "1"])
            .env(CHILD_ENV, &path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(300 + round * 70));
        child.kill().unwrap(); // SIGKILL: no destructors, no rollback
        child.wait().unwrap();

        // The database opens, passes SQLite's integrity check, and every
        // saved change still has its sync entry (they're written together).
        let s = Store::open(&path).expect("reopens after a crash");
        drop(s);
        let c = Connection::open(&path).unwrap();
        let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, "ok");
        let rev: i64 = c.query_row("SELECT COALESCE(MAX(revision),0) FROM playback_progress", [], |r| r.get(0)).unwrap();
        let queued = |kind: &str| -> i64 {
            let sql = "SELECT json_extract(payload, '$.revision') FROM sync_outbox WHERE entity_type = ?1";
            c.query_row(sql, [kind], |r| r.get(0)).unwrap()
        };
        assert!(rev > 0, "round {round}: the child wrote something");
        assert_eq!(rev, queued("progress"), "round {round}: progress and outbox are in step");
        let fav_rev: i64 = c.query_row("SELECT COALESCE(MAX(revision),0) FROM favorites", [], |r| r.get(0)).unwrap();
        assert_eq!(fav_rev, queued("favorite"));
    }
    std::fs::remove_dir_all(path.parent().unwrap()).ok();
}
