//! The Nimbus sync service.
//!
//! Optional by design: the apps work fully offline and only talk to this
//! server once the user signs in. It stores favorites, watch progress and
//! settings per account, merges changes from several devices with the rules
//! in `nimbus-sync-protocol`, and never sees add-on URLs, stream links or
//! credentials.

pub mod auth;
mod db;
pub mod presence;

use auth::{AuthError, OidcSettings, OidcVerifier, Principal, bearer};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use nimbus_sync_protocol::{
    AccountInfo, ApiError, ChangesPage, ClientConfig, DEVICE_HEADER, DeviceInfo, ErrorCode, MAX_PAGE, MAX_PUSH_OPS, PROTOCOL,
    PresenceCommandRequest, PushRequest, PushResponse, RegisterDevice, decode_cursor,
};
use std::convert::Infallible;
use serde::Deserialize;
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;
use std::sync::Arc;
use uuid::Uuid;

pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!("../../migrations/sync");

#[derive(Debug, Clone)]
pub struct Config {
    pub database_url: String,
    pub oidc: OidcSettings,
    /// OAuth client id the apps use (public client, no secret).
    pub client_id: String,
    pub scopes: Vec<String>,
    /// Sent to clients so they can request tokens for this audience.
    pub token_audience: Option<String>,
}

impl Config {
    /// Reads `DATABASE_URL`, `OIDC_ISSUER`, `OIDC_CLIENT_ID`, `OIDC_AUDIENCE`
    /// (defaults to the client id), `OIDC_SCOPES`, `OIDC_REQUEST_AUDIENCE`
    /// and `OIDC_ALLOW_HTTP`.
    pub fn from_env() -> anyhow::Result<Self> {
        // Empty counts as unset (docker compose passes `${VAR:-}` as "").
        let opt = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
        let var = |k: &str| opt(k).ok_or_else(|| anyhow::anyhow!("{k} is not set"));
        let client_id = var("OIDC_CLIENT_ID")?;
        Ok(Self {
            database_url: var("DATABASE_URL")?,
            oidc: OidcSettings {
                issuer: var("OIDC_ISSUER")?,
                audience: opt("OIDC_AUDIENCE").unwrap_or_else(|| client_id.clone()),
                allow_http: opt("OIDC_ALLOW_HTTP").is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("true")),
            },
            scopes: opt("OIDC_SCOPES")
                .unwrap_or_else(|| "openid profile offline_access".into())
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
            token_audience: opt("OIDC_REQUEST_AUDIENCE"),
            client_id,
        })
    }
}

#[derive(Clone)]
pub struct AppState {
    db: PgPool,
    verifier: Arc<OidcVerifier>,
    client_config: Arc<ClientConfig>,
    users: Arc<UserCache>,
    presence: Arc<presence::PresenceHub>,
}

/// Which account a token's (issuer, subject) belongs to, remembered for a minute so that an ordinary request doesn't
/// need a database read just to find out who it's from.
///
/// Safe to be briefly out of date: requests that read or write the account also need a registered device, which is
/// checked in the database every time, and registering one (the only way to start using an account again after its
/// data was deleted, possibly through another server instance) always looks the account up afresh.
#[derive(Default)]
struct UserCache {
    entries: std::sync::Mutex<std::collections::HashMap<(String, String), CachedUser>>,
}

struct CachedUser {
    id: Uuid,
    display_name: Option<String>,
    at: std::time::Instant,
}

const USER_CACHE_TTL: std::time::Duration = std::time::Duration::from_secs(60);
const USER_CACHE_MAX: usize = 10_000;

impl UserCache {
    fn get(&self, issuer: &str, subject: &str, display_name: Option<&str>) -> Option<Uuid> {
        let entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        let e = entries.get(&(issuer.to_owned(), subject.to_owned()))?;
        // A changed display name goes to the database so it gets saved.
        (e.at.elapsed() < USER_CACHE_TTL && (display_name.is_none() || e.display_name.as_deref() == display_name)).then_some(e.id)
    }

    fn put(&self, issuer: &str, subject: &str, display_name: Option<&str>, id: Uuid) {
        let mut entries = self.entries.lock().unwrap_or_else(|e| e.into_inner());
        if entries.len() >= USER_CACHE_MAX {
            entries.retain(|_, e| e.at.elapsed() < USER_CACHE_TTL);
            if entries.len() >= USER_CACHE_MAX {
                entries.clear();
            }
        }
        let display_name = display_name.map(str::to_owned);
        entries.insert((issuer.to_owned(), subject.to_owned()), CachedUser { id, display_name, at: std::time::Instant::now() });
    }

    fn forget(&self, id: Uuid) {
        self.entries.lock().unwrap_or_else(|e| e.into_inner()).retain(|_, e| e.id != id);
    }
}

/// The account for a verified token, from the database (and remembered).
async fn lookup_user(s: &AppState, issuer: &str, subject: &str, display_name: Option<&str>) -> ApiResult<Uuid> {
    let id = db::user_for(&s.db, issuer, subject, display_name).await?;
    s.users.put(issuer, subject, display_name, id);
    Ok(id)
}

impl AppState {
    pub fn new(db: PgPool, config: &Config) -> anyhow::Result<Self> {
        Ok(Self {
            db,
            verifier: Arc::new(OidcVerifier::new(config.oidc.clone())?),
            client_config: Arc::new(ClientConfig {
                protocol: PROTOCOL.into(),
                issuer: config.oidc.issuer.clone(),
                client_id: config.client_id.clone(),
                scopes: config.scopes.clone(),
                audience: config.token_audience.clone(),
                features: vec![
                    nimbus_sync_protocol::FEATURE_PROFILES.into(),
                    nimbus_sync_protocol::FEATURE_VAULT.into(),
                    nimbus_sync_protocol::FEATURE_COLLECTIONS.into(),
                    nimbus_sync_protocol::FEATURE_CONNECT.into(),
                ],
            }),
            users: Arc::default(),
            presence: Arc::default(),
        })
    }
}

pub async fn connect(database_url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new().max_connections(16).connect(database_url).await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

pub fn router(state: AppState) -> Router {
    let rest = Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/client-config", get(client_config))
        .route("/v1/devices/register", post(register))
        .route("/v1/devices", get(list_devices))
        .route("/v1/devices/{id}", delete(revoke))
        .route("/v1/sync/snapshot", get(snapshot))
        .route("/v1/sync/changes", get(changes).post(push))
        .route("/v1/presence/command", post(presence_command))
        .route("/v1/account", get(account))
        .route("/v1/account/data", delete(delete_data))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        // A request that hasn't finished in this long is answered with 408 and dropped, so slow clients and a stuck
        // identity provider can't hold connections (and database rows) open indefinitely.
        .layer(tower_http::timeout::TimeoutLayer::with_status_code(
            axum::http::StatusCode::REQUEST_TIMEOUT,
            std::time::Duration::from_secs(30),
        ));
    // Long-lived SSE stream stays outside the 30s request timeout.
    let sse = Router::new().route("/v1/presence/stream", get(presence_stream));
    rest.merge(sse).with_state(state)
}

/// Delete idempotency records older than 30 days and expired ended sessions, now and then daily.
pub fn spawn_maintenance(db: PgPool) {
    tokio::spawn(async move {
        loop {
            match db::prune_operations(&db, 30).await {
                Ok(n) if n > 0 => tracing::info!(pruned = n, "old operation ids removed"),
                Ok(_) => {}
                Err(e) => tracing::warn!("maintenance failed: {e}"),
            }
            if let Err(e) = db::prune_ended_sessions(&db).await {
                tracing::warn!("maintenance failed: {e}");
            }
            tokio::time::sleep(std::time::Duration::from_secs(24 * 3600)).await;
        }
    });
}

// ───────────────────────────── errors ─────────────────────────────

pub struct ApiFailure(StatusCode, ErrorCode, String);

impl ApiFailure {
    fn bad(msg: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, ErrorCode::BadRequest, msg.into())
    }
}

impl IntoResponse for ApiFailure {
    fn into_response(self) -> Response {
        (self.0, Json(ApiError { error: self.1, message: self.2 })).into_response()
    }
}

impl From<db::DbError> for ApiFailure {
    fn from(e: db::DbError) -> Self {
        tracing::error!("database: {e}");
        Self(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal, "internal error".into())
    }
}

impl From<AuthError> for ApiFailure {
    fn from(e: AuthError) -> Self {
        match e {
            AuthError::Provider(m) => {
                tracing::warn!("identity provider: {m}");
                Self(StatusCode::SERVICE_UNAVAILABLE, ErrorCode::Internal, "identity provider unavailable".into())
            }
            other => {
                // The reason (wrong audience, issuer, expired...) is what someone setting up their own
                // identity provider needs to see; it never contains the token itself.
                tracing::info!("auth: {other}");
                Self(StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized, other.to_string())
            }
        }
    }
}

type ApiResult<T> = Result<T, ApiFailure>;

// ───────────────────────────── extractors ─────────────────────────────

/// A verified user. The user id comes only from the token.
pub struct Authed {
    user: Uuid,
    issuer: String,
    subject: String,
    display_name: Option<String>,
    device: Option<Uuid>,
    /// The identity-provider session the token came from, when the provider names it.
    session: Option<String>,
}

fn device_header(h: &HeaderMap) -> ApiResult<Option<Uuid>> {
    match h.get(DEVICE_HEADER) {
        None => Ok(None),
        Some(v) => v.to_str().ok().and_then(|s| Uuid::parse_str(s).ok()).map(Some).ok_or_else(|| ApiFailure::bad("bad device id")),
    }
}

impl FromRequestParts<AppState> for Authed {
    type Rejection = ApiFailure;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let token = bearer(parts.headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()))?;
        let Principal { issuer, subject, display_name, session } = state.verifier.verify(token).await?;
        let user = match state.users.get(&issuer, &subject, display_name.as_deref()) {
            Some(id) => id,
            None => lookup_user(state, &issuer, &subject, display_name.as_deref()).await?,
        };
        Ok(Self { user, issuer, subject, display_name, device: device_header(&parts.headers)?, session })
    }
}

impl Authed {
    fn session_of(&self) -> Option<db::SessionOf<'_>> {
        self.session.as_deref().map(|id| db::SessionOf { issuer: &self.issuer, subject: &self.subject, id })
    }
}

/// A verified user on a registered, unrevoked device.
pub struct OnDevice {
    user: Uuid,
    device: Uuid,
}

impl FromRequestParts<AppState> for OnDevice {
    type Rejection = ApiFailure;
    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> ApiResult<Self> {
        let a = Authed::from_request_parts(parts, state).await?;
        let device = a.device.ok_or_else(|| ApiFailure::bad(format!("{DEVICE_HEADER} header required")))?;
        match db::touch_device(&state.db, a.user, device, a.session_of()).await? {
            db::DeviceState::Active => Ok(Self { user: a.user, device }),
            db::DeviceState::Revoked => {
                Err(ApiFailure(StatusCode::FORBIDDEN, ErrorCode::DeviceRevoked, "this device was signed out".into()))
            }
            db::DeviceState::Unknown => {
                Err(ApiFailure(StatusCode::FORBIDDEN, ErrorCode::DeviceNotRegistered, "this device is not registered".into()))
            }
        }
    }
}

// ───────────────────────────── handlers ─────────────────────────────

async fn client_config(State(s): State<AppState>) -> Json<ClientConfig> {
    Json((*s.client_config).clone())
}

async fn register(State(s): State<AppState>, mut a: Authed, Json(req): Json<RegisterDevice>) -> ApiResult<Json<DeviceInfo>> {
    // Always from the database: the account may have been deleted (and its id retired) since it was remembered.
    a.user = lookup_user(&s, &a.issuer, &a.subject, a.display_name.as_deref()).await?;
    let name = req.name.trim();
    let platform = req.platform.trim();
    if name.is_empty() || name.chars().count() > 100 || platform.is_empty() || platform.chars().count() > 40 {
        return Err(ApiFailure::bad("device name or platform is empty or too long"));
    }
    if a.device.is_some_and(|d| d != req.device_id) {
        return Err(ApiFailure::bad("device header and body disagree"));
    }
    if let Some(session) = a.session_of()
        && let Some(revoked_at) = db::session_revoked_at(&s.db, session).await?
        && !signed_in_since(&s, &a, session.id, req.id_token.as_deref(), revoked_at).await
    {
        return Err(ApiFailure(
            StatusCode::FORBIDDEN,
            ErrorCode::SessionRevoked,
            "this sign-in was ended from another device; sign in again with your password to use it here".into(),
        ));
    }
    match db::register_device(&s.db, a.user, req.device_id, name, platform, a.session.as_deref()).await? {
        Some(d) => Ok(Json(d)),
        None => Err(ApiFailure(StatusCode::FORBIDDEN, ErrorCode::DeviceRevoked, "this device id was revoked; register a new one".into())),
    }
}

/// Whether `id_token` proves the person entered their password in this session after it was revoked. Without it, the
/// revoked device's own refresh token could keep minting access tokens for the session and register a "new" device.
async fn signed_in_since(
    s: &AppState,
    a: &Authed,
    session: &str,
    id_token: Option<&str>,
    revoked_at: chrono::DateTime<chrono::Utc>,
) -> bool {
    let Some(token) = id_token else { return false };
    match s.verifier.verify_id_token(token, &s.client_config.client_id).await {
        Ok(sign_in) => {
            sign_in.subject == a.subject
                && sign_in.session.as_deref() == Some(session)
                // Whole seconds: a password entered in the same second as the revoke counts as after it.
                && sign_in.auth_time.is_some_and(|t| t >= revoked_at.timestamp())
        }
        Err(e) => {
            tracing::info!("register: ID token refused: {e}");
            false
        }
    }
}

async fn list_devices(State(s): State<AppState>, d: OnDevice) -> ApiResult<Json<Vec<DeviceInfo>>> {
    Ok(Json(db::devices(&s.db, d.user, d.device).await?))
}

async fn revoke(State(s): State<AppState>, d: OnDevice, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    if db::revoke_device(&s.db, d.user, id, d.device).await? {
        s.presence.disconnect_device(d.user, id).await;
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiFailure(StatusCode::NOT_FOUND, ErrorCode::NotFound, "no such device".into()))
    }
}

async fn presence_stream(State(s): State<AppState>, d: OnDevice) -> ApiResult<impl IntoResponse> {
    let (name, platform) = db::device_identity(&s.db, d.user, d.device)
        .await?
        .ok_or_else(|| ApiFailure(StatusCode::FORBIDDEN, ErrorCode::DeviceRevoked, "this device was signed out".into()))?;
    let (conn_id, rx) = s
        .presence
        .connect(d.user, d.device, name, platform)
        .await
        .ok_or_else(|| ApiFailure(StatusCode::TOO_MANY_REQUESTS, ErrorCode::BadRequest, "too many connected devices".into()))?;
    let hub = s.presence.clone();
    let user = d.user;
    let device = d.device;
    let stream = PresenceSseStream { rx, hub, user, device, conn_id };
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(std::time::Duration::from_secs(20)).text("ping")))
}

struct PresenceSseStream {
    rx: tokio::sync::mpsc::Receiver<nimbus_sync_protocol::PresenceEvent>,
    hub: Arc<presence::PresenceHub>,
    user: Uuid,
    device: Uuid,
    conn_id: u64,
}

impl Drop for PresenceSseStream {
    fn drop(&mut self) {
        let (hub, user, device, conn_id) = (self.hub.clone(), self.user, self.device, self.conn_id);
        tokio::spawn(async move {
            hub.disconnect(user, device, conn_id).await;
        });
    }
}

impl futures::Stream for PresenceSseStream {
    type Item = Result<SseEvent, Infallible>;
    fn poll_next(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Option<Self::Item>> {
        self.rx.poll_recv(cx).map(|opt| {
            opt.map(|ev| {
                let data = serde_json::to_string(&ev).unwrap_or_else(|_| "{\"kind\":\"ping\"}".into());
                Ok(SseEvent::default().data(data))
            })
        })
    }
}

async fn presence_command(State(s): State<AppState>, d: OnDevice, Json(req): Json<PresenceCommandRequest>) -> ApiResult<Json<serde_json::Value>> {
    let delivered = s
        .presence
        .send_command(d.user, d.device, req.target_device_id, req.command)
        .await
        .map_err(|e| ApiFailure::bad(e.to_string()))?;
    if delivered {
        Ok(Json(serde_json::json!({ "delivered": true })))
    } else {
        Err(ApiFailure(StatusCode::NOT_FOUND, ErrorCode::NotFound, "target device is offline".into()))
    }
}

#[derive(Deserialize)]
struct PageQuery {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
    /// `?profiles=1`: the app keeps profiles apart, so send every profile's records and the profile list.
    #[serde(default)]
    profiles: Option<String>,
    /// `?vault=1`: include the account's opaque client-encrypted extension vault.
    #[serde(default)]
    vault: Option<String>,
    /// `?collections=1`: include per-profile collections, collection items, and star ratings.
    #[serde(default)]
    collections: Option<String>,
}

async fn page(s: &AppState, d: &OnDevice, q: PageQuery) -> ApiResult<Json<ChangesPage>> {
    let cursor = decode_cursor(q.cursor.as_deref().unwrap_or("")).ok_or_else(|| ApiFailure::bad("bad cursor"))?;
    let limit = q.limit.unwrap_or(MAX_PAGE).clamp(1, MAX_PAGE);
    let profiles = matches!(q.profiles.as_deref(), Some("1" | "true"));
    let vault = matches!(q.vault.as_deref(), Some("1" | "true"));
    let collections = matches!(q.collections.as_deref(), Some("1" | "true"));
    Ok(Json(db::changes(&s.db, d.user, d.device, cursor, limit, profiles, vault, collections).await?))
}

/// Everything, from the beginning (paged like `changes`).
async fn snapshot(State(s): State<AppState>, d: OnDevice, Query(mut q): Query<PageQuery>) -> ApiResult<Json<ChangesPage>> {
    q.cursor = q.cursor.or(Some(String::new()));
    page(&s, &d, q).await
}

async fn changes(State(s): State<AppState>, d: OnDevice, Query(q): Query<PageQuery>) -> ApiResult<Json<ChangesPage>> {
    page(&s, &d, q).await
}

async fn push(State(s): State<AppState>, d: OnDevice, Json(req): Json<PushRequest>) -> ApiResult<Json<PushResponse>> {
    if req.operations.len() > MAX_PUSH_OPS {
        return Err(ApiFailure::bad(format!("at most {MAX_PUSH_OPS} operations per request")));
    }
    Ok(Json(db::push(&s.db, d.user, d.device, req.operations, nimbus_security::is_shareable_url).await?))
}

// Both need a registered device that is still signed in: a device that was signed out from another one must not be
// able to read the account or, worse, delete everything in it.
async fn account(State(s): State<AppState>, d: OnDevice) -> ApiResult<Json<AccountInfo>> {
    Ok(Json(db::account(&s.db, d.user).await?))
}

async fn delete_data(State(s): State<AppState>, d: OnDevice) -> ApiResult<Json<serde_json::Value>> {
    let n = db::delete_account_data(&s.db, d.user).await?;
    s.users.forget(d.user);
    tracing::info!(records = n, "account data deleted");
    Ok(Json(serde_json::json!({ "recordsDeleted": n })))
}

/// Helpers for tests in this and other crates: a throwaway database, the
/// test identity provider and a running server.
#[cfg(feature = "testing")]
#[doc(hidden)]
pub mod testing {
    use super::*;
    use nimbus_test_fixtures::oidc::{MockOidc, TEST_AUDIENCE, TEST_CLIENT_ID, spawn_oidc};

    pub struct TestServer {
        pub url: String,
        pub oidc: MockOidc,
        pub db: PgPool,
        /// When set, the client configuration names this identity provider instead.
        pub advertised_issuer: Arc<std::sync::Mutex<Option<String>>>,
        admin_url: String,
        db_name: String,
    }

    /// `NIMBUS_TEST_DATABASE_URL` (a database the test user can `CREATE
    /// DATABASE` from), or `None` to skip.
    pub fn admin_url() -> Option<String> {
        std::env::var("NIMBUS_TEST_DATABASE_URL").ok().filter(|s| !s.is_empty())
    }

    pub async fn spawn(admin_url: &str) -> TestServer {
        let admin = PgPool::connect(admin_url).await.expect("connect to NIMBUS_TEST_DATABASE_URL");
        let db_name = format!("nimbus_test_{}", Uuid::new_v4().simple());
        sqlx::query(&format!("CREATE DATABASE {db_name}")).execute(&admin).await.expect("create test database");
        admin.close().await;
        let mut url = url::Url::parse(admin_url).unwrap();
        url.set_path(&db_name);
        let db = connect(url.as_str()).await.expect("migrate");
        let oidc = spawn_oidc("127.0.0.1:0".parse().unwrap()).await.unwrap();
        let config = Config {
            database_url: url.to_string(),
            oidc: OidcSettings { issuer: oidc.issuer.clone(), audience: TEST_AUDIENCE.into(), allow_http: true },
            client_id: TEST_CLIENT_ID.into(),
            scopes: vec!["openid".into(), "offline_access".into()],
            token_audience: Some(TEST_AUDIENCE.into()),
        };
        let state = AppState::new(db.clone(), &config).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let advertised_issuer = Arc::new(std::sync::Mutex::new(None));
        let app = router(state).layer(axum::middleware::map_response_with_state(advertised_issuer.clone(), advertise));
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        TestServer { url, oidc, db, advertised_issuer, admin_url: admin_url.to_owned(), db_name }
    }

    /// Swap the issuer in the client configuration (the only response with that field) if a test asks for it.
    async fn advertise(State(issuer): State<Arc<std::sync::Mutex<Option<String>>>>, response: Response) -> Response {
        let Some(issuer) = issuer.lock().unwrap().clone() else { return response };
        let (mut parts, body) = response.into_parts();
        let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap_or_default();
        let bytes = match serde_json::from_slice::<serde_json::Value>(&bytes) {
            Ok(mut v) if v.get("issuer").is_some() => {
                v["issuer"] = issuer.into();
                parts.headers.remove(axum::http::header::CONTENT_LENGTH);
                serde_json::to_vec(&v).unwrap().into()
            }
            _ => bytes,
        };
        Response::from_parts(parts, axum::body::Body::from(bytes))
    }

    impl TestServer {
        /// Drop the throwaway database.
        pub async fn cleanup(self) {
            self.db.close().await;
            if let Ok(admin) = PgPool::connect(&self.admin_url).await {
                let _ = sqlx::query(&format!("DROP DATABASE IF EXISTS {} WITH (FORCE)", self.db_name)).execute(&admin).await;
            }
        }
    }
}
