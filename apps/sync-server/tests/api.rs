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
    /// A device signed in through identity-provider session `sid` (its tokens carry that `sid` claim).
    async fn in_session(s: &TestServer, subject: &str, name: &str, sid: &str) -> Self {
        let d = Self {
            http: reqwest::Client::new(),
            base: s.url.clone(),
            token: s.oidc.session_access_token(subject, sid, Duration::from_secs(600)),
            id: Uuid::new_v4(),
        };
        let r = d.post("/v1/devices/register", json!({"deviceId": d.id, "name": name, "platform": "test"})).await;
        assert_eq!(r.status(), StatusCode::OK, "{:?}", r.text().await);
        d
    }
    /// The same tokens, presented as a new device id (what a revoked device would try).
    fn as_new_device(&self) -> Self {
        Self { http: self.http.clone(), base: self.base.clone(), token: self.token.clone(), id: Uuid::new_v4() }
    }
    async fn register(&self, id_token: Option<&str>) -> reqwest::Response {
        let mut body = json!({"deviceId": self.id, "name": "Again", "platform": "test"});
        if let Some(t) = id_token {
            body["idToken"] = json!(t);
        }
        self.post("/v1/devices/register", body).await
    }
    fn req(&self, m: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        self.http.request(m, format!("{}{path}", self.base)).bearer_auth(&self.token).header("x-nimbus-device", self.id.to_string())
    }
    async fn post(&self, path: &str, body: Value) -> reqwest::Response {
        self.req(reqwest::Method::POST, path).json(&body).send().await.unwrap()
    }
    async fn push(&self, ops: Vec<(Uuid, Operation)>) -> PushResponse {
        let body =
            PushRequest { operations: ops.into_iter().map(|(operation_id, op)| PushOp { operation_id, op, profile: None }).collect() };
        let r = self.req(reqwest::Method::POST, "/v1/sync/changes").json(&body).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        r.json().await.unwrap()
    }
    async fn pull(&self, cursor: &str, limit: usize) -> ChangesPage {
        let r = self.req(reqwest::Method::GET, &format!("/v1/sync/changes?cursor={cursor}&limit={limit}")).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        r.json().await.unwrap()
    }
    /// Push operations as `profile`'s (`None`: the main profile).
    async fn push_as(&self, profile: Option<&str>, ops: Vec<(Uuid, Operation)>) -> PushResponse {
        let body = PushRequest {
            operations: ops
                .into_iter()
                .map(|(operation_id, op)| PushOp { operation_id, op, profile: profile.map(str::to_owned) })
                .collect(),
        };
        let r = self.req(reqwest::Method::POST, "/v1/sync/changes").json(&body).send().await.unwrap();
        assert_eq!(r.status(), StatusCode::OK);
        r.json().await.unwrap()
    }
    /// Everything, as a client that keeps profiles apart sees it.
    async fn pull_all_profiles(&self) -> Vec<Record> {
        let mut out = vec![];
        let mut cursor = String::new();
        loop {
            let r = self.req(reqwest::Method::GET, &format!("/v1/sync/changes?cursor={cursor}&limit=3&profiles=1")).send().await.unwrap();
            assert_eq!(r.status(), StatusCode::OK);
            let p: ChangesPage = r.json().await.unwrap();
            out.extend(p.records);
            cursor = p.cursor;
            if !p.has_more {
                return out;
            }
        }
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

    // A valid token alone isn't enough for the account: it takes a registered, signed-in device.
    let r = http.get(format!("{}/v1/account", s.url)).bearer_auth(&good).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "the device header is required");
    let device = Dev::new(&s, "u", "Desktop").await;
    let ok = device.req(reqwest::Method::GET, "/v1/account").send().await.unwrap();
    assert_eq!(ok.status(), StatusCode::OK);
    let r = http.get(format!("{}/v1/account", s.url)).bearer_auth(&good).header("x-nimbus-device", "not-a-uuid").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST, "a malformed device header is rejected");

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
    // The snapshot route is the same paging without a cursor, for a device starting from nothing.
    let r = b.req(reqwest::Method::GET, "/v1/sync/snapshot?limit=5").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    let snap: ChangesPage = r.json().await.unwrap();
    assert_eq!(snap.records.len(), 5);
    assert!(snap.has_more);
    assert_eq!(snap.cursor, first.cursor);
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

/// Whether the other end closed the connection during the request.
fn connection_dropped(e: &reqwest::Error) -> bool {
    use std::io::ErrorKind::{ConnectionAborted, ConnectionReset};
    std::iter::successors(std::error::Error::source(e), |e| e.source())
        .filter_map(|e| e.downcast_ref::<std::io::Error>())
        .any(|e| matches!(e.kind(), ConnectionAborted | ConnectionReset))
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
    let push = |body: String| a.req(reqwest::Method::POST, "/v1/sync/changes").header("content-type", "application/json").body(body).send();
    // A push that is fine except for its size, so that it would be stored if it got through.
    let (operation_id, op) = fav("nmock:big", true, 1);
    let fits = serde_json::to_string(&PushRequest { operations: vec![PushOp { operation_id, op, profile: None }] }).unwrap();
    match push(format!("{fits}{}", " ".repeat(3 * 1024 * 1024))).await {
        Ok(r) => assert_eq!(r.status(), StatusCode::PAYLOAD_TOO_LARGE),
        // The server answers and closes without reading the rest. Windows then drops the connection, answer included.
        Err(e) => assert!(cfg!(windows) && connection_dropped(&e), "{e:?}"),
    }
    let stored: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM sync_operations) + (SELECT count(*) FROM favorites)")
        .fetch_one(&s.db)
        .await
        .unwrap();
    assert_eq!(stored, 0, "nothing of it was stored");
    let r: PushResponse = push(fits).await.unwrap().json().await.unwrap();
    assert_eq!(r.results[0].status, OpStatus::Applied, "only its size was wrong, and it is new to the server");
    let ops: Vec<_> = (0..501).map(|i| fav(&format!("nmock:{i}"), true, i)).collect();
    let body = PushRequest { operations: ops.into_iter().map(|(operation_id, op)| PushOp { operation_id, op, profile: None }).collect() };
    let r = a.req(reqwest::Method::POST, "/v1/sync/changes").json(&body).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::BAD_REQUEST);
    // SQL-looking input is just data.
    let r = a.push(vec![fav("nmock:x'); DROP TABLE favorites;--", true, 1)]).await;
    assert_eq!(r.results[0].status, OpStatus::Applied);
    assert_eq!(a.pull_all().await.len(), 2);
    s.cleanup().await;
}

#[tokio::test]
async fn a_signed_out_device_can_neither_wipe_the_account_nor_come_back_under_a_new_id() {
    let s = server!();
    let a = Dev::in_session(&s, "ivan", "Desktop", "sid-a").await;
    let b = Dev::in_session(&s, "ivan", "Laptop", "sid-b").await;
    // A second app in the same browser shares that sign-in session.
    let b_twin = Dev::in_session(&s, "ivan", "Laptop (second app)", "sid-b").await;
    a.push(vec![fav("nmock:1", true, 1)]).await;
    let signed_in_before = s.oidc.now();
    tokio::time::sleep(Duration::from_millis(1100)).await; // auth_time has whole-second precision

    let r = a.req(reqwest::Method::DELETE, &format!("/v1/devices/{}", b.id)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);

    // The revoked device can't read the account or delete its data.
    let r = b.req(reqwest::Method::GET, "/v1/account").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    let r = b.req(reqwest::Method::DELETE, "/v1/account/data").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "deviceRevoked");
    assert_eq!(a.pull_all().await.len(), 1, "the library is still there");

    // Everything that signed in through the same session went with it.
    let r = b_twin.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "deviceRevoked");
    let r = a.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK, "other sessions are untouched");

    // Its tokens can't register a fresh device id...
    let fresh_id = b.as_new_device();
    let r = fresh_id.register(None).await;
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "sessionRevoked");
    // ...not with an ID token from before the sign-out (which a copied refresh token would still produce)...
    let stale = s.oidc.id_token("ivan", "sid-b", signed_in_before);
    assert_eq!(fresh_id.register(Some(&stale)).await.status(), StatusCode::FORBIDDEN);
    // ...nor with a fresh one from another session, another person, or the wrong audience.
    let other_session = s.oidc.id_token("ivan", "sid-a", s.oidc.now());
    assert_eq!(fresh_id.register(Some(&other_session)).await.status(), StatusCode::FORBIDDEN);
    let other_person = s.oidc.id_token("mallory", "sid-b", s.oidc.now());
    assert_eq!(fresh_id.register(Some(&other_person)).await.status(), StatusCode::FORBIDDEN);
    let access_not_id = s.oidc.session_access_token("ivan", "sid-b", Duration::from_secs(600));
    assert_eq!(fresh_id.register(Some(&access_not_id)).await.status(), StatusCode::FORBIDDEN);

    // Entering the password again does let the person back in on that computer.
    let reauth = s.oidc.id_token("ivan", "sid-b", s.oidc.now());
    let r = fresh_id.register(Some(&reauth)).await;
    assert_eq!(r.status(), StatusCode::OK, "{:?}", r.text().await);
    let r = fresh_id.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    // Retrying the sign-out of the already signed-out device changes nothing: the person who just signed in again
    // can still bring in another device with that same password entry.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let r = a.req(reqwest::Method::DELETE, &format!("/v1/devices/{}", b.id)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    let r = fresh_id.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK, "retrying an already-revoked device must not invalidate a newer sign-in");
    let r = fresh_id.as_new_device().register(Some(&reauth)).await;
    assert_eq!(r.status(), StatusCode::OK, "the retry must not move the cut-off past the new sign-in: {:?}", r.text().await);
    // Signing that one out again moves the cut-off on: the earlier password entry no longer counts.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let r = a.req(reqwest::Method::DELETE, &format!("/v1/devices/{}", fresh_id.id)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    assert_eq!(fresh_id.as_new_device().register(Some(&reauth)).await.status(), StatusCode::FORBIDDEN);
    s.cleanup().await;
}

#[tokio::test]
async fn deleting_cloud_data_does_not_give_a_removed_device_its_access_back() {
    let s = server!();
    let a = Dev::in_session(&s, "lena", "Laptop", "sid-a").await;
    let lost = Dev::in_session(&s, "lena", "Lost TV", "sid-b").await;
    let r = a.req(reqwest::Method::DELETE, &format!("/v1/devices/{}", lost.id)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    let r = a.req(reqwest::Method::DELETE, "/v1/account/data").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);

    let r = lost.as_new_device().register(None).await;
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "sessionRevoked");
    // The same session name under another account is another session.
    let other = Dev::in_session(&s, "mona", "Phone", "sid-b").await;
    assert_eq!(other.as_new_device().register(None).await.status(), StatusCode::OK);

    // A year without anyone trying it, and it is forgotten.
    sqlx::query("UPDATE ended_sessions SET expires_at = now() - interval '1 second'").execute(&s.db).await.unwrap();
    assert_eq!(lost.as_new_device().register(None).await.status(), StatusCode::OK);
    s.cleanup().await;
}

#[tokio::test]
async fn signing_out_on_the_device_itself_leaves_its_session_alone() {
    let s = server!();
    let a = Dev::in_session(&s, "kate", "Laptop", "sid-k").await;
    let twin = Dev::in_session(&s, "kate", "Laptop, other app", "sid-k").await;
    let r = a.req(reqwest::Method::DELETE, &format!("/v1/devices/{}", a.id)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    let r = a.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "deviceRevoked");
    let r = twin.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK, "nobody signed that one out");
    assert_eq!(a.as_new_device().register(None).await.status(), StatusCode::OK, "the next sign-in works");
    s.cleanup().await;
}

#[tokio::test]
async fn without_a_session_claim_revocation_works_per_device_as_before() {
    let s = server!();
    let a = Dev::new(&s, "judy", "A").await;
    let b = Dev::new(&s, "judy", "B").await;
    let r = a.req(reqwest::Method::DELETE, &format!("/v1/devices/{}", b.id)).send().await.unwrap();
    assert_eq!(r.status(), StatusCode::NO_CONTENT);
    let r = b.req(reqwest::Method::DELETE, "/v1/account/data").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN, "the destructive call needs a device that is still signed in");
    assert_eq!(b.as_new_device().register(None).await.status(), StatusCode::OK, "no session to tie it to");
    s.cleanup().await;
}

/// How many times a device's row has been rewritten: `xmin` changes with every update.
async fn row_version(s: &TestServer, device: Uuid) -> String {
    sqlx::query_scalar("SELECT xmin::text FROM devices WHERE id = $1").bind(device).fetch_one(&s.db).await.unwrap()
}

#[tokio::test]
async fn polling_doesnt_rewrite_the_device_row_every_time() {
    let s = server!();
    let d = Dev::in_session(&s, "karl", "TV", "sid-k").await;
    let before = row_version(&s, d.id).await;
    for _ in 0..10 {
        assert_eq!(d.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap().status(), StatusCode::OK);
    }
    assert_eq!(row_version(&s, d.id).await, before, "ten polls, no writes");

    // A last-seen time that's old enough gets brought up to date.
    sqlx::query("UPDATE devices SET last_seen_at = now() - interval '10 minutes' WHERE id = $1").bind(d.id).execute(&s.db).await.unwrap();
    let stale = row_version(&s, d.id).await;
    d.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_ne!(row_version(&s, d.id).await, stale);
    let seen: chrono::DateTime<Utc> =
        sqlx::query_scalar("SELECT last_seen_at FROM devices WHERE id = $1").bind(d.id).fetch_one(&s.db).await.unwrap();
    assert!(Utc::now() - seen < CDuration::seconds(30));

    // A new sign-in session is recorded straight away, throttle or not (revoking depends on it).
    let mut again = d.as_new_device();
    again.id = d.id;
    again.token = s.oidc.session_access_token("karl", "sid-k2", Duration::from_secs(600));
    again.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    let sid: Option<String> = sqlx::query_scalar("SELECT session_id FROM devices WHERE id = $1").bind(d.id).fetch_one(&s.db).await.unwrap();
    assert_eq!(sid.as_deref(), Some("sid-k2"));
    s.cleanup().await;
}

#[tokio::test]
async fn an_account_deleted_through_another_server_instance_can_start_again() {
    let s = server!();
    // A second instance on the same database, with its own memory of who is who.
    let config = nimbus_sync_server::Config {
        database_url: String::new(),
        oidc: nimbus_sync_server::auth::OidcSettings { issuer: s.oidc.issuer.clone(), audience: TEST_AUDIENCE.into(), allow_http: true },
        client_id: TEST_CLIENT_ID.into(),
        scopes: vec!["openid".into()],
        token_audience: Some(TEST_AUDIENCE.into()),
    };
    let state = nimbus_sync_server::AppState::new(s.db.clone(), &config).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let other_url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, nimbus_sync_server::router(state)).await.unwrap() });

    let a = Dev::new(&s, "lena", "A").await;
    let mut b = Dev::new(&s, "lena", "B").await;
    b.base = other_url;
    b.push(vec![fav("nmock:1", true, 1)]).await; // the second instance now remembers lena's account

    // Deleted through the first instance...
    let r = a.req(reqwest::Method::DELETE, "/v1/account/data").send().await.unwrap();
    assert_eq!(r.status(), StatusCode::OK);
    // ...the second one still turns the old device away, and signing in again there starts a fresh account.
    let r = b.req(reqwest::Method::GET, "/v1/sync/changes").send().await.unwrap();
    assert_eq!(r.json::<Value>().await.unwrap()["error"], "deviceNotRegistered");
    let mut fresh = b.as_new_device();
    let r = fresh.register(None).await;
    assert_eq!(r.status(), StatusCode::OK, "{:?}", r.text().await);
    fresh.base = b.base.clone();
    let pushed = fresh.push(vec![fav("nmock:2", true, 2)]).await;
    assert_eq!(pushed.results[0].status, OpStatus::Applied);
    assert_eq!(fresh.pull_all().await.len(), 1, "only what came after the deletion");
    s.cleanup().await;
}

#[tokio::test]
async fn a_batch_that_repeats_an_operation_applies_it_once() {
    let s = server!();
    let d = Dev::new(&s, "mona", "A").await;
    let (id1, op1) = fav("nmock:1", true, 1);
    let (id2, op2) = fav("nmock:2", true, 2);
    // A retried request can carry the same operation twice, next to ones that are new.
    let r = d.push(vec![(id1, op1.clone()), (id2, op2), (id1, op1.clone())]).await;
    let statuses: Vec<_> = r.results.iter().map(|o| o.status).collect();
    assert_eq!(statuses, vec![OpStatus::Applied, OpStatus::Applied, OpStatus::Duplicate]);
    assert_eq!(r.results[2].revision, r.results[0].revision, "the duplicate reports the first one's revision");
    // And across requests, as before.
    let again = d.push(vec![(id1, op1)]).await;
    assert_eq!(again.results[0].status, OpStatus::Duplicate);
    assert_eq!(again.results[0].revision, r.results[0].revision);
    let records: i64 = sqlx::query_scalar("SELECT count(*) FROM sync_operations").fetch_one(&s.db).await.unwrap();
    assert_eq!(records, 2, "one idempotency record per distinct operation");
    s.cleanup().await;
}

#[tokio::test]
async fn a_full_batch_goes_through() {
    let s = server!();
    let d = Dev::new(&s, "nils", "A").await;
    let ops: Vec<_> = (0..500).map(|i| fav(&format!("nmock:{i}"), i % 3 != 0, i + 1)).collect();
    let began = std::time::Instant::now();
    let r = d.push(ops).await;
    eprintln!("500 operations pushed in {:?}", began.elapsed());
    assert_eq!(r.results.len(), 500);
    assert!(r.results.iter().all(|o| o.status == OpStatus::Applied));
    assert_eq!(d.pull_all().await.len(), 500);
    s.cleanup().await;
}

fn profile_op(id: &str, name: &str, deleted: bool, at: i64) -> (Uuid, Operation) {
    (Uuid::new_v4(), Operation::Profile { profile_id: id.into(), name: name.into(), color: "#3B82F6".into(), deleted, at: t(at) })
}

#[tokio::test]
async fn profiles_keep_their_own_library_and_old_clients_see_only_the_main_one() {
    let s = server!();
    let http = reqwest::Client::new();
    let cfg: Value = http.get(format!("{}/v1/client-config", s.url)).send().await.unwrap().json().await.unwrap();
    assert!(cfg["features"].as_array().unwrap().iter().any(|f| f == "profiles"), "{cfg}");

    let a = Dev::new(&s, "user-p", "A").await;
    let r = a.push_as(None, vec![profile_op("kid1", "Kids", false, 1), fav("imdb:tt0000001", true, 2)]).await;
    assert!(r.results.iter().all(|x| x.status == OpStatus::Applied), "{:?}", r.results);
    let r = a.push_as(Some("kid1"), vec![fav("imdb:tt0000002", true, 3), fav("imdb:tt0000001", false, 4)]).await;
    assert!(r.results.iter().all(|x| x.status == OpStatus::Applied), "{:?}", r.results);

    // Same media in two profiles: two separate rows, the main one's still a favorite.
    let all = a.pull_all_profiles().await;
    let favs: Vec<_> = all
        .iter()
        .filter_map(|r| match r {
            Record::Favorite { media, favorite, profile, .. } => Some((media.id.to_string(), *favorite, profile.clone())),
            _ => None,
        })
        .collect();
    assert!(favs.contains(&("imdb:tt0000001".into(), true, None)), "{favs:?}");
    assert!(favs.contains(&("imdb:tt0000001".into(), false, Some("kid1".into()))), "{favs:?}");
    assert!(favs.contains(&("imdb:tt0000002".into(), true, Some("kid1".into()))), "{favs:?}");
    assert!(all.iter().any(|r| matches!(r, Record::Profile { profile_id, name, .. } if profile_id == "kid1" && name == "Kids")));

    // A client from before profiles sees exactly the main profile, as it always did.
    let old = a.pull_all().await;
    assert!(old.iter().all(|r| r.profile_id() == Some("default")), "{old:?}");
    assert_eq!(old.iter().filter(|r| matches!(r, Record::Favorite { .. })).count(), 1);

    // Other accounts never see it.
    let b = Dev::new(&s, "user-q", "B").await;
    assert!(b.pull_all_profiles().await.is_empty());

    // An unknown or malformed profile id is refused, and "default" can't be redefined.
    let r = a.push_as(Some("Bad Id!"), vec![fav("imdb:tt0000003", true, 5)]).await;
    assert_eq!(r.results[0].status, OpStatus::Rejected);
    let r = a.push_as(None, vec![profile_op("default", "Main", false, 5)]).await;
    assert_eq!(r.results[0].status, OpStatus::Rejected);

    // An older rename loses to the newer one.
    let r = a.push_as(None, vec![profile_op("kid1", "Old name", false, 0)]).await;
    assert_eq!(r.results[0].status, OpStatus::Superseded);

    // Deleting a profile removes its library and supersedes late changes from a device that hadn't heard yet.
    a.push_as(None, vec![profile_op("kid1", "Kids", true, 10)]).await;
    let all = a.pull_all_profiles().await;
    assert!(all.iter().all(|r| r.profile_id() != Some("kid1")), "{all:?}");
    assert!(all.iter().any(|r| matches!(r, Record::Profile { profile_id, deleted: true, .. } if profile_id == "kid1")));
    let r = a.push_as(Some("kid1"), vec![fav("imdb:tt0000004", true, 11)]).await;
    assert_eq!(r.results[0].status, OpStatus::Superseded);
    // A newer re-creation brings it back (empty).
    let r = a.push_as(None, vec![profile_op("kid1", "Kids again", false, 12)]).await;
    assert_eq!(r.results[0].status, OpStatus::Applied);
    let r = a.push_as(Some("kid1"), vec![fav("imdb:tt0000005", true, 13)]).await;
    assert_eq!(r.results[0].status, OpStatus::Applied);
    s.cleanup().await;
}

#[tokio::test]
async fn an_episode_title_from_an_older_app_is_mended_not_refused() {
    let s = server!();
    let a = Dev::new(&s, "liam", "A").await;
    let (op_id, mut op) = prog("nmock:101", "e1", 5_000, 1);
    let Operation::Progress { video_title, .. } = &mut op else { unreachable!() };
    *video_title = Some(format!("One\n{}", "long ".repeat(100)));
    assert_eq!(a.push(vec![(op_id, op)]).await.results[0].status, OpStatus::Applied);
    let all = a.pull_all().await;
    let Some(Record::Progress { video_title: Some(title), position_ms: 5_000, .. }) = all.first() else { panic!("{all:?}") };
    assert!(title.starts_with("One long long") && title.len() <= 300);
    s.cleanup().await;
}

#[tokio::test]
async fn one_bad_change_does_not_hold_up_the_others() {
    let s = server!();
    let a = Dev::new(&s, "mia", "A").await;
    a.push(vec![profile_op("kid1", "Kids", false, 0)]).await;
    let bare_removal = |id: &str| {
        (Uuid::new_v4(), Operation::Profile { profile_id: id.into(), name: String::new(), color: String::new(), deleted: true, at: t(5) })
    };
    // PostgreSQL can't store a NUL character.
    let nul = (Uuid::new_v4(), Operation::Preference { key: "settings.theme".into(), value: json!("a\u{0}b"), at: t(1) });
    let batch = vec![fav("nmock:1", true, 1), nul.clone(), bare_removal("kid1"), bare_removal("never-seen"), fav("nmock:2", true, 1)];
    let r = a.push(batch).await;
    let statuses: Vec<_> = r.results.iter().map(|x| x.status).collect();
    use OpStatus::{Applied, Rejected};
    assert_eq!(statuses, [Applied, Rejected, Applied, Applied, Applied]);

    let all = a.pull_all_profiles().await;
    assert_eq!(all.iter().filter(|r| matches!(r, Record::Favorite { .. })).count(), 2);
    let gone: Vec<_> = all
        .iter()
        .filter_map(|r| match r {
            Record::Profile { profile_id, name, deleted: true, .. } => Some((profile_id.as_str(), name.as_str())),
            _ => None,
        })
        .collect();
    assert_eq!(gone, [("kid1", "Kids"), ("never-seen", "Removed")]);
    // It was answered for good: the same change again is a duplicate, not another try.
    assert_eq!(a.push(vec![nul]).await.results[0].status, OpStatus::Duplicate);
    s.cleanup().await;
}

#[tokio::test]
async fn an_account_can_hold_only_so_many_profiles() {
    let s = server!();
    let a = Dev::new(&s, "user-cap", "A").await;
    let max = nimbus_sync_protocol::MAX_ACCOUNT_PROFILES;
    let ops: Vec<_> = (0..max).map(|i| profile_op(&format!("p{i}"), "P", false, 1)).collect();
    let r = a.push_as(None, ops).await;
    assert!(r.results.iter().all(|x| x.status == OpStatus::Applied));
    let r = a.push_as(None, vec![profile_op("one-more", "P", false, 2)]).await;
    assert_eq!(r.results[0].status, OpStatus::Rejected);
    // Updating one that exists is still fine.
    let r = a.push_as(None, vec![profile_op("p0", "Renamed", false, 3)]).await;
    assert_eq!(r.results[0].status, OpStatus::Applied);
    s.cleanup().await;
}
