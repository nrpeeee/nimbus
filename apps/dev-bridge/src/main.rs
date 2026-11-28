//! Development bridge: the same `AppCore` the Tauri shell uses, exposed as
//! `POST /api/{command}` plus `GET /api/events` (SSE) on 127.0.0.1.
//!
//!     cargo run -p nimbus-dev-bridge -- [--port 5174] [--data ./nimbus-dev-data] [--headless]
//!     (cd apps/desktop && pnpm dev:browser)   # then open http://localhost:5173
//!
//! Loopback only; POSTs need an `X-Nimbus-Dev` header (blocks cross-site
//! form posts) and the Host header must be local (blocks DNS rebinding).

use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::Stream;
use nimbus_application::{AppCore, AppError};
use nimbus_playback_mpv::{MpvConfig, MpvPlayer};
use serde_json::{Value, json};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
struct Ctx {
    core: Arc<AppCore>,
    engine: Arc<MpvPlayer>,
}

async fn dispatch(ctx: &Ctx, cmd: &str, a: &Value) -> Result<Value, AppError> {
    match cmd {
        "player_engine" => Ok(match ctx.engine.probe() {
            Ok(detail) => json!({"available": true, "detail": detail, "embedded": false}),
            Err(detail) => json!({"available": false, "detail": detail, "embedded": false}),
        }),
        "window_fullscreen" => Ok(json!(false)),
        _ => {
            let v = nimbus_application::commands::dispatch(&ctx.core, cmd, a).await?;
            if cmd == "settings_set"
                && let Some(hw) = v.get("hardwareDecoding").and_then(Value::as_bool)
            {
                ctx.engine.set_hardware_decoding(hw);
            }
            // Another profile has its own hardware-decoding choice.
            if cmd == "profile_select"
                && let Ok(s) = ctx.core.settings().await
            {
                ctx.engine.set_hardware_decoding(s.hardware_decoding);
            }
            Ok(v)
        }
    }
}

async fn api(State(ctx): State<Ctx>, Path(cmd): Path<String>, body: Option<Json<Value>>) -> Response {
    let args = body.map(|Json(v)| v).unwrap_or(Value::Null);
    match dispatch(&ctx, &cmd, &args).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            tracing::warn!(command = %cmd, code = ?e.code, "{}", e.message);
            (StatusCode::BAD_REQUEST, Json(e)).into_response()
        }
    }
}

async fn events(State(ctx): State<Ctx>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    let mut rx = ctx.core.subscribe();
    let stream = async_stream(move |tx| async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if tx.send(Ok(Event::default().data(serde_json::to_string(&ev).unwrap_or_default()))).await.is_err() {
                        break;
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::default())
}

/// Minimal channel-backed stream (avoids pulling in async-stream).
fn async_stream<F, Fut>(f: F) -> impl Stream<Item = Result<Event, Infallible>>
where
    F: FnOnce(tokio::sync::mpsc::Sender<Result<Event, Infallible>>) -> Fut,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    let (tx, mut rx) = tokio::sync::mpsc::channel(64);
    tokio::spawn(f(tx));
    futures::stream::poll_fn(move |cx| rx.poll_recv(cx))
}

async fn guard(headers: HeaderMap, req: Request, next: Next) -> Response {
    let host = headers.get("host").and_then(|h| h.to_str().ok()).unwrap_or("");
    let hostname = host.rsplit_once(':').map(|(h, _)| h).unwrap_or(host);
    if !matches!(hostname, "127.0.0.1" | "localhost" | "[::1]") {
        return (StatusCode::FORBIDDEN, "bad host").into_response();
    }
    if req.method() == axum::http::Method::POST && !headers.contains_key("x-nimbus-dev") {
        return (StatusCode::FORBIDDEN, "missing X-Nimbus-Dev header").into_response();
    }
    next.run(req).await
}

#[tokio::main]
async fn main() {
    let mut port: u16 = 5174;
    let mut data = PathBuf::from("nimbus-dev-data");
    let mut headless = false;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--port" => port = args.next().and_then(|p| p.parse().ok()).unwrap_or(port),
            "--data" => data = args.next().map(PathBuf::from).unwrap_or(data),
            "--headless" => headless = true,
            other => eprintln!("ignoring {other}"),
        }
    }
    // Log to the console and to a size-limited file in the data folder (Settings → About → diagnostic report).
    {
        use tracing_subscriber::prelude::*;
        let filter = tracing_subscriber::EnvFilter::try_from_env("NIMBUS_LOG").unwrap_or_else(|_| "info".into());
        tracing_subscriber::registry()
            .with(filter)
            .with(tracing_subscriber::fmt::layer())
            .with(tracing_subscriber::fmt::layer().with_ansi(false).with_writer(nimbus_application::diagnostics::RotatingLog::open(&data)))
            .init();
    }
    nimbus_application::diagnostics::install_panic_hook(&data);
    let mut engine = None;
    let core = AppCore::start(&data, |sink| {
        let p = Arc::new(MpvPlayer::new(MpvConfig { headless, hardware_decoding: true, embed_window: None, surface: None }, sink));
        engine = Some(p.clone());
        p
    })
    .await
    .unwrap_or_else(|e| panic!("could not start: {e}"));
    // Dev only: the sync sign-in lives in memory for this process.
    let _ = core
        .configure_sync(nimbus_application::SyncPlatform {
            device_name: "Nimbus dev bridge".into(),
            platform: "dev".into(),
            secrets: Arc::new(nimbus_application::MemorySecrets::default()),
        })
        .await;
    let ctx = Ctx { core, engine: engine.expect("player") };
    let app = Router::new()
        .route("/api/events", get(events))
        .route("/api/{cmd}", post(api))
        .layer(middleware::from_fn(guard))
        .with_state(ctx.clone());
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await.expect("bind");
    println!("nimbus dev bridge on http://{addr} (data: {}){}", data.display(), if headless { " [headless player]" } else { "" });
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            let _ = ctx.core.stop().await;
        })
        .await
        .expect("serve");
}
