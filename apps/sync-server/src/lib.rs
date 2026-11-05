//! The Nimbus sync service.
//!
//! Optional by design: the apps work fully offline and only talk to this
//! server once the user signs in. It stores favorites, watch progress and
//! settings per account, merges changes from several devices with the rules
//! in `nimbus-sync-protocol`, and never sees add-on URLs, stream links or
//! credentials.

pub mod auth;
mod db;

use auth::{AuthError, OidcSettings, OidcVerifier, Principal, bearer};
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use nimbus_sync_protocol::{
    AccountInfo, ApiError, ChangesPage, ClientConfig, DEVICE_HEADER, DeviceInfo, ErrorCode, MAX_PAGE, MAX_PUSH_OPS, PROTOCOL, PushRequest,
    PushResponse, RegisterDevice, decode_cursor,
};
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
                allow_http: opt("OIDC_ALLOW_HTTP").is_some_and(|v| v == "1" || v == "true"),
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
            }),
        })
    }
}

pub async fn connect(database_url: &str) -> anyhow::Result<PgPool> {
    let pool = PgPoolOptions::new().max_connections(16).connect(database_url).await?;
    MIGRATOR.run(&pool).await?;
    Ok(pool)
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/healthz", get(|| async { "ok" }))
        .route("/v1/client-config", get(client_config))
        .route("/v1/devices/register", post(register))
        .route("/v1/devices", get(list_devices))
        .route("/v1/devices/{id}", delete(revoke))
        .route("/v1/sync/snapshot", get(snapshot))
        .route("/v1/sync/changes", get(changes).post(push))
        .route("/v1/account", get(account))
        .route("/v1/account/data", delete(delete_data))
        .layer(DefaultBodyLimit::max(2 * 1024 * 1024))
        .with_state(state)
}

/// Delete idempotency records older than 30 days, now and then daily.
pub fn spawn_maintenance(db: PgPool) {
    tokio::spawn(async move {
        loop {
            match db::prune_operations(&db, 30).await {
                Ok(n) if n > 0 => tracing::info!(pruned = n, "old operation ids removed"),
                Ok(_) => {}
                Err(e) => tracing::warn!("maintenance failed: {e}"),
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
    device: Option<Uuid>,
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
        let Principal { issuer, subject, display_name } = state.verifier.verify(token).await?;
        let user = db::user_for(&state.db, &issuer, &subject, display_name.as_deref()).await?;
        Ok(Self { user, device: device_header(&parts.headers)? })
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
        match db::touch_device(&state.db, a.user, device).await? {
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

async fn register(State(s): State<AppState>, a: Authed, Json(req): Json<RegisterDevice>) -> ApiResult<Json<DeviceInfo>> {
    let name = req.name.trim();
    let platform = req.platform.trim();
    if name.is_empty() || name.chars().count() > 100 || platform.is_empty() || platform.chars().count() > 40 {
        return Err(ApiFailure::bad("device name or platform is empty or too long"));
    }
    if a.device.is_some_and(|d| d != req.device_id) {
        return Err(ApiFailure::bad("device header and body disagree"));
    }
    match db::register_device(&s.db, a.user, req.device_id, name, platform).await? {
        Some(d) => Ok(Json(d)),
        None => Err(ApiFailure(StatusCode::FORBIDDEN, ErrorCode::DeviceRevoked, "this device id was revoked; register a new one".into())),
    }
}

async fn list_devices(State(s): State<AppState>, d: OnDevice) -> ApiResult<Json<Vec<DeviceInfo>>> {
    Ok(Json(db::devices(&s.db, d.user, d.device).await?))
}

async fn revoke(State(s): State<AppState>, d: OnDevice, Path(id): Path<Uuid>) -> ApiResult<StatusCode> {
    if db::revoke_device(&s.db, d.user, id).await? {
        Ok(StatusCode::NO_CONTENT)
    } else {
        Err(ApiFailure(StatusCode::NOT_FOUND, ErrorCode::NotFound, "no such device".into()))
    }
}

#[derive(Deserialize)]
struct PageQuery {
    #[serde(default)]
    cursor: Option<String>,
    #[serde(default)]
    limit: Option<usize>,
}

async fn page(s: &AppState, d: &OnDevice, q: PageQuery) -> ApiResult<Json<ChangesPage>> {
    let cursor = decode_cursor(q.cursor.as_deref().unwrap_or("")).ok_or_else(|| ApiFailure::bad("bad cursor"))?;
    let limit = q.limit.unwrap_or(MAX_PAGE).clamp(1, MAX_PAGE);
    Ok(Json(db::changes(&s.db, d.user, d.device, cursor, limit).await?))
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

async fn account(State(s): State<AppState>, a: Authed) -> ApiResult<Json<AccountInfo>> {
    Ok(Json(db::account(&s.db, a.user).await?))
}

async fn delete_data(State(s): State<AppState>, a: Authed) -> ApiResult<Json<serde_json::Value>> {
    let n = db::delete_account_data(&s.db, a.user).await?;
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
        tokio::spawn(async move {
            let _ = axum::serve(listener, router(state)).await;
        });
        TestServer { url, oidc, db, admin_url: admin_url.to_owned(), db_name }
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
