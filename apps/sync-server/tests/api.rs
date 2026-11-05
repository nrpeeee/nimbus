//! The sync API against a real PostgreSQL and the test identity provider.
//! Set `NIMBUS_TEST_DATABASE_URL` (see docs/SYNC.md); skipped otherwise.

use chrono::{Duration as CDuration, TimeZone, Utc};
use nimbus_sync_protocol::{ChangesPage, OpStatus, Operation, PushOp, PushRequest, PushResponse, Record, SyncMedia};
use nimbus_sync_server::testing::{TestServer, admin_url, spawn};
use nimbus_test_fixtures::oidc::{TEST_AUDIENCE, TEST_CLIENT_ID};
use reqwest::StatusCode;
use serde_json::{Value, json};
use std::time::Duration;
use uuid::Uuid;

macro_rules! server {
    () => {{
        let Some(admin) = admin_url() else {
            eprintln!("NIMBUS_TEST_DATABASE_URL not set; skipping");
            return;
        };
        spawn(&admin).await
    }};
}

struct Dev {
    http: reqwest::Client,
    base: String,
    token: String,
    id: Uuid,
}

impl Dev {
    async fn new(s: &TestServer, subject: &str, name: &str) -> Self {
        let d = Self {
            http: reqwest::Client::new(),
            base: s.url.clone(),
            token: s.oidc.access_token(subject, TEST_AUDIENCE, Duration::from_secs(600)),
            id: Uuid::new_v4(),
        };
        let r = d.post("/v1/devices/register", json!({"deviceId": d.id, "name": name, "platform": "test"})).await;
        assert_eq!(r.status(), StatusCode::OK, "{:?}", r.text().await);
        d
    }
    fn req(&self, m: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(m, format!("{}{path}", self.base)).bearer_auth(&self.token).header("x-nimbus-device", self.id.to_string())
    }
    async fn post(&self, path: &str, body: Value) -> reqwest::Response {
        self.req(reqwest::Method::POST, path).json(&body).send().await.unwrap()
    }
    async fn push(&self, ops: Vec<(Uuid, Operation)>) -> PushResponse {
        let body = PushRequest { operations: ops.into_iter().map(|(operation_id, op)| PushOp { operation_id, op }).collect() };
        let r = self.req(reqwest::Method::POST, "/v1/sync/changes").json(&body).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        r.json().await.unwrap()
    }
    async fn pull(&self, cursor: &str, limit: usize) -> ChangesPage {
        let r = self.req(reqwest::Method::GET, &format!("/v1/sync/changes?cursor={cursor}&limit={limit}")).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        r.json().await.unwrap()
    }
    async fn pull_all(&self) -> Vec<Record> {
        let mut out = vec![];
        let mut cursor = String::new();
        loop {
            let p = self.pull(&cursor, 3).await;
            out.extend(p.records);
            cursor = p.cursor;
            if !p.has_more {
                return out;
            }
        }
    }
}

fn t(s: i64) -> chrono::DateTime<Utc> {
    Utc.timestamp_opt(1_750_000_000 + s, 0).unwrap()
}

fn media(id: &str) -> SyncMedia {
    SyncMedia {
        id: id.parse().unwrap(),
        media_type: nimbus_domain::MediaType::Movie,
        name: format!("Title {id}"),
        poster: Some("https://img.example/p.jpg".into()),
        poster_shape: Default::default(),
        release_info: None,
    }
}

fn fav(id: &str, favorite: bool, at: i64) -> (Uuid, Operation) {
    (Uuid::new_v4(), Operation::Favorite { media: media(id), favorite, at: t(at) })
}

fn prog(id: &str, video: &str, pos: i64, at: i64) -> (Uuid, Operation) {
    (
        Uuid::new_v4(),
        Operation::Progress {
            media: media(id),
            video_id: video.into(),
            video_title: None,
            position_ms: pos,
            duration_ms: 100_000,
            completed: false,
            at: t(at),
        },
    )
}

#[tokio::test]
async fn auth_is_required_and_checked() {
    let s = server!();
    let http = reqwest::Client::new();
    let cfg: Value = http.get(format!("{}/v1/client-config", s.url)).send().await.unwrap().json().await.unwrap();
    assert_eq!(cfg["clientId"], TEST_CLIENT_ID);
    assert_eq!(cfg["issuer"], s.oidc.issuer);

    let r = http.get(format!("{}/v1/account", s.url)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
    for token in [
        s.oidc.access_token("u", "some-other-api", Duration::from_secs(600)), // wrong audience
        "eyJhbGciOiJub25lIn0.eyJzdWIiOiJ1In0.".to_string(),                   // alg none
        "garbage".to_string(),
    ] {
        let r = http.get(format!("{}/v1/account", s.url)).bearer_auth(token).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::UNAUTHORIZED);
        let e: Value = r.json().await.unwrap();
        assert_eq!(e["error"], "unauthorized");
    }
    // A forged signature: valid header and claims, signature from another token.
    let good = s.oidc.access_token("u", TEST_AUDIENCE, Duration::from_secs(600));
    let other = s.oidc.access_token("someone-else", TEST_AUDIENCE, Duration::from_secs(600));
    let forged = format!("{}.{}", other.rsplit_once('.').unwrap().0, good.rsplit_once('.').unwrap().1);
    let r = http.get(format!("{}/v1/account", s.url)).bearer_auth(forged).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

    let ok = http.get(format!("{}/v1/account", s.url)).bearer_auth(good).send().await.unwrap();
    assert_eq!(ok.status(), StatusCode::OK);

    // Sync endpoints need a registered device.
    let r = http
        .get(format!("{}/v1/sync/changes", s.url))
        .bearer_auth(s.oidc.access_token("u", TEST_AUDIENCE, Duration::from_secs(600)))
        .header("x-nimbus-device", Uuid::new_v4().to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "deviceNotRegistered");
    s.cleanup().await;
}

#[tokio::test]
async fn changes_merge_by_event_time_with_tombstones_and_idempotency() {
    let s = server!();
    let a = Dev::new(&s, "alice", "Desktop").await;
    let b = Dev::new(&s, "alice", "TV").await;

    let add = fav("nmock:1", true, 10);
    let r = a.push(vec![add.clone(), prog("nmock:2", "", 30_000, 10)]).await;
    assert!(r.results.iter().all(|x| x.status == OpStatus::Applied));
    // Replaying the same operation id is a no-op.
    let r = a.push(vec![add]).await;
    assert_eq!(r.results[0].status, OpStatus::Duplicate);

    // B removes the favorite later; an older "add" that arrives late can't bring it back.
    assert_eq!(b.push(vec![fav("nmock:1", false, 20)]).await.results[0].status, OpStatus::Applied);
    assert_eq!(a.push(vec![fav("nmock:1", true, 15)]).await.results[0].status, OpStatus::Superseded);
    // Progress: a delayed earlier position loses; a newer rewatch from the start wins.
    assert_eq!(b.push(vec![prog("nmock:2", "", 80_000, 5)]).await.results[0].status, OpStatus::Superseded);
    assert_eq!(b.push(vec![prog("nmock:2", "", 2_000, 40)]).await.results[0].status, OpStatus::Applied);

    let all = b.pull_all().await;
    let fav_state = all.iter().find_map(|r| match r {
        Record::Favorite { media, favorite, .. } if media.id.to_string() == "nmock:1" => Some(*favorite),
        _ => None,
    });
    assert_eq!(fav_state, Some(false), "tombstone wins");
    let pos = all.iter().find_map(|r| match r {
        Record::Progress { position_ms, .. } => Some(*position_ms),
        _ => None,
    });
    assert_eq!(pos, Some(2_000));
    assert_eq!(all.len(), 2, "one current record per item, not one per change");
    s.cleanup().await;
}

#[tokio::test]
async fn cursors_page_across_tables_and_resume() {
    let s = server!();
    let a = Dev::new(&s, "bob", "A").await;
    let b = Dev::new(&s, "bob", "B").await;
    let mut ops = vec![];
    for i in 0..4 {
        ops.push(fav(&format!("nmock:{i}"), true, i));
        ops.push(prog(&format!("nmock:{i}"), "", 1000, i));
        ops.push((Uuid::new_v4(), Operation::Preference { key: format!("settings.k{i}"), value: json!(i), at: t(i) }));
    }
    a.push(ops).await;
    let first = b.pull("", 5).await;
    assert_eq!(first.records.len(), 5);
    assert!(first.has_more);
    let rest = b.pull(&first.cursor, 100).await;
    assert_eq!(rest.records.len(), 7);
    assert!(!rest.has_more);
    // Nothing new: same cursor, no records.
    let again = b.pull(&rest.cursor, 100).await;
    assert!(again.records.is_empty());
    assert_eq!(again.cursor, rest.cursor);
    // A later change shows up after the saved cursor.
    a.push(vec![fav("nmock:0", false, 100)]).await;
    let next = b.pull(&rest.cursor, 100).await;
    assert_eq!(next.records.len(), 1);
    let bad = b.req(reqwest::Method::GET, "/v1/sync/changes?cursor=x1").send().await.unwrap();
    assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
    s.cleanup().await;
}

#[tokio::test]
async fn concurrent_pushes_leave_no_gaps_behind_cursors() {
    let s = server!();
    let devs: Vec<Dev> = futures_join(&s).await;
    let reader = Dev::new(&s, "carol", "reader").await;
    // Read while four devices push 25 changes each.
    let mut seen = std::collections::HashSet::new();
    let mut cursor = String::new();
    let pushes = devs.iter().enumerate().map(|(d, dev)| async move {
        for i in 0..25 {
            dev.push(vec![fav(&format!("nmock:{d}x{i}"), true, i)]).await;
        }
    });
    let reading = async {
        for _ in 0..40 {
            let p = reader.pull(&cursor, 7).await;
            for r in p.records {
                if let Record::Favorite { media, .. } = r {
                    seen.insert(media.id.to_string());
                }
            }
            cursor = p.cursor;
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::join!(futures::future::join_all(pushes), reading);
    loop {
        let p = reader.pull(&cursor, 50).await;
        for r in p.records {
            if let Record::Favorite { media, .. } = r {
                seen.insert(media.id.to_string());
            }
        }
        cursor = p.cursor;
        if !p.has_more {
            break;
        }
    }
    assert_eq!(seen.len(), 100, "every change seen exactly via cursors, none skipped");
    s.cleanup().await;
}

async fn futures_join(s: &TestServer) -> Vec<Dev> {
    let mut v = vec![];
    for i in 0..4 {
        v.push(Dev::new(s, "carol", &format!("dev{i}")).await);
    }
    v
}

#[tokio::test]
async fn hide_covers_earlier_progress_only() {
    let s = server!();
    let a = Dev::new(&s, "dana", "A").await;
    a.push(vec![prog("nmock:101", "e1", 5000, 10), prog("nmock:101", "e2", 5000, 20)]).await;
    a.push(vec![(Uuid::new_v4(), Operation::HideProgress { media_id: "nmock:101".parse().unwrap(), at: t(25) })]).await;
    // Progress that happened before the hide but arrives after it is hidden too.
    a.push(vec![prog("nmock:101", "e3", 5000, 22)]).await;
    // Watching again afterwards un-hides that episode.
    a.push(vec![prog("nmock:101", "e2", 9000, 30)]).await;
    let mut hidden: Vec<(String, bool)> = a
        .pull_all()
        .await
        .into_iter()
        .filter_map(|r| match r {
            Record::Progress { video_id, hidden_at, .. } => Some((video_id, hidden_at.is_some())),
            _ => None,
        })
        .collect();
    hidden.sort();
    assert_eq!(hidden, vec![("e1".into(), true), ("e2".into(), false), ("e3".into(), true)]);
    s.cleanup().await;
}

#[tokio::test]
async fn validation_clock_skew_and_secret_posters() {
    let s = server!();
    let a = Dev::new(&s, "erin", "A").await;
    let mut m = media("nmock:1");
    m.poster = Some("https://addon.example/eyJ0b2tlbiI6InNlY3JldC1hcGkta2V5In0/poster.jpg".into());
    let far_future = Utc::now() + CDuration::days(365);
    let r = a
        .push(vec![
            (Uuid::new_v4(), Operation::Favorite { media: m, favorite: true, at: far_future }),
            (Uuid::new_v4(), Operation::Preference { key: "network.approvedHosts".into(), value: json!(["10.0.0.1"]), at: t(0) }),
            prog("nmock:2", "", -5, 0),
        ])
        .await;
    assert_eq!(r.results[0].status, OpStatus::Applied);
    assert_eq!(r.results[1].status, OpStatus::Rejected);
    assert_eq!(r.results[2].status, OpStatus::Rejected);
    let all = a.pull_all().await;
    let Some(Record::Favorite { media, at, .. }) = all.first() else { panic!("{all:?}") };
    assert_eq!(media.poster, None, "a poster URL that might hold a token isn't stored");
    assert!(*at <= Utc::now() + CDuration::minutes(6), "future timestamps are clamped");
    s.cleanup().await;
}

#[tokio::test]
async fn devices_can_be_revoked_and_users_are_isolated() {
    let s = server!();
    let a = Dev::new(&s, "frank", "Desktop").await;
    let b = Dev::new(&s, "frank", "TV").await;
    let other = Dev::new(&s, "grace", "Phone").await;
    a.push(vec![fav("nmock:1", true, 1)]).await;
    assert!(other.pull_all().await.is_empty(), "another account sees nothing");

    let list: Vec<Value> = a.req(reqwest::Method::GET, "/v1/devices").send().await.unwrap().json().await.unwrap();
    assert_eq!(list.len(), 2);
    assert!(list.iter().any(|d| d["current"] == true && d["name"] == "Desktop"));
    // Grace can't revoke Frank's device.
    let r = other.req(reqwest::Method::DELETE, &format!("/v1/devices/{}", b.id)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NOT_FOUND);

    let r = a.req(reqwest::Method::DELETE, &format!("/v1/devices/{}", b.id)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    let r = b.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "deviceRevoked");
    // The revoked id can't simply register again.
    let r = b.post("/v1/devices/register", json!({"deviceId": b.id, "name": "TV", "platform": "test"})).await;
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    s.cleanup().await;
}

#[tokio::test]
async fn account_data_can_be_deleted() {
    let s = server!();
    let a = Dev::new(&s, "heidi", "A").await;
    a.push(vec![fav("nmock:1", true, 1), prog("nmock:1", "", 10, 1)]).await;
    let info: Value = a.req(reqwest::Method::GET, "/v1/account").send().await.unwrap().json().await.unwrap();
    assert_eq!(info["favorites"], 1);
    let r: Value = a.req(reqwest::Method::DELETE, "/v1/account/data").send().await.unwrap().json().await.unwrap();
    assert!(r["recordsDeleted"].as_i64().unwrap() >= 3);
    let jobs: i64 =
        sqlx::query_scalar("SELECT count(*) FROM account_deletion_jobs WHERE completed_at IS NOT NULL").fetch_one(&s.db).await.unwrap();
    assert_eq!(jobs, 1);
    let left: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM users) + (SELECT count(*) FROM favorites) + (SELECT count(*) FROM playback_progress)",
    )
    .fetch_one(&s.db)
    .await
    .unwrap();
    assert_eq!(left, 0);
    // The device registration went with it (signing in again starts an empty account).
    let r = a.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "deviceNotRegistered");
    s.cleanup().await;
}

#[tokio::test]
async fn hostile_tokens_and_requests_are_refused() {
    let s = server!();
    let http = reqwest::Client::new();
    let get = |t: String| http.get(format!("{}/v1/account", s.url)).bearer_auth(t).send();
    let b64 = |v: &Value| {
        use base64::Engine;
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(v.to_string())
    };
    let now = chrono::Utc::now().timestamp();
    let claims = json!({"iss": s.oidc.issuer, "sub": "mallory", "aud": TEST_AUDIENCE, "exp": now + 600, "iat": now});
    // HS256 "signed" with public material (classic algorithm confusion).
    let hs = {
        use hmac_sha256::HMAC;
        let head = b64(&json!({"alg": "HS256", "kid": nimbus_test_fixtures::oidc::TEST_KID}));
        let body = b64(&claims);
        let sig = HMAC::mac(format!("{head}.{body}").as_bytes(), b"AQAB");
        use base64::Engine;
        format!("{head}.{body}.{}", base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sig))
    };
    assert_eq!(get(hs).await.unwrap().status(), StatusCode::UNAUTHORIZED, "HS256 is never accepted");
    // Unsigned.
    let none = format!("{}.{}.", b64(&json!({"alg": "none"})), b64(&claims));
    assert_eq!(get(none).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    // Expired beyond the 30 s leeway.
    assert_eq!(get(s.oidc.expired_token("u", TEST_AUDIENCE, 120)).await.unwrap().status(), StatusCode::UNAUTHORIZED);
    // Only the Bearer scheme.
    let good = s.oidc.access_token("u", TEST_AUDIENCE, Duration::from_secs(600));
    let r = http.get(format!("{}/v1/account", s.url)).header("authorization", format!("Token {good}")).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::UNAUTHORIZED);

    // Using another account's device id doesn't work.
    let a = Dev::new(&s, "victim", "A").await;
    let mut eve = Dev::new(&s, "eve", "E").await;
    eve.id = a.id;
    let r = eve.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "deviceNotRegistered");

    // Size limits.
    let big = "x".repeat(3 * 1024 * 1024);
    let r = a.req(reqwest::Method::POST, "/v1/sync/changes").header("content-type", "application/json").body(big).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE);
    let ops: Vec<_> = (0..501).map(|i| fav(&format!("nmock:{i}"), true, i)).collect();
    let body = PushRequest { operations: ops.into_iter().map(|(operation_id, op)| PushOp { operation_id, op }).collect() };
    let r = a.req(reqwest::Method::POST, "/v1/sync/changes").json(&body).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    // SQL-looking input is just data.
    let r = a.push(vec![fav("nmock:x'); DROP TABLE favorites;--", true, 1)]).await;
    assert_eq!(r.results[0].status, OpStatus::Applied);
    assert_eq!(a.pull_all().await.len(), 1);
    s.cleanup().await;
}
