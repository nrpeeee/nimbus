//! Development bridge: the same `AppCore` the Tauri shell uses, exposed as
//! `POST /api/{command}` plus `GET /api/events` (SSE) on 127.0.0.1.
//!
//!     cargo run -p nimbus-dev-bridge -- [--port 5174] [--data ./nimbus-dev-data] [--headless]
//!     (cd apps/desktop && pnpm dev:browser)   # then open http://localhost:5173
//!
//! Loopback only; POSTs need an `X-Nimbus-Dev` header (blocks cross-site
//! form posts) and Host/Origin headers must be local (blocks DNS rebinding).

use axum::body::Bytes;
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
use serde::Serialize;
use serde_json::{Value, json};
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{broadcast, watch};

#[derive(Clone)]
struct Ctx {
    core: Arc<AppCore>,
    engine: Arc<MpvPlayer>,
    shutdown: watch::Receiver<bool>,
}

#[derive(Debug, PartialEq, Eq)]
struct CliArgs {
    port: u16,
    data: PathBuf,
    headless: bool,
}

fn parse_args_from<I>(args: I) -> Result<Option<CliArgs>, String>
where
    I: IntoIterator<Item = String>,
{
    let mut cfg = CliArgs { port: 5174, data: PathBuf::from("nimbus-dev-data"), headless: false };
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => return Ok(None),
            "--headless" => cfg.headless = true,
            "--port" => {
                let raw = args.next().ok_or("--port requires a value")?;
                cfg.port = raw.parse().map_err(|_| format!("invalid --port value: {raw}"))?;
            }
            _ if arg.starts_with("--port=") => {
                let raw = &arg["--port=".len()..];
                cfg.port = raw.parse().map_err(|_| format!("invalid --port value: {raw}"))?;
            }
            "--data" => {
                let raw = args.next().ok_or("--data requires a path")?;
                cfg.data = PathBuf::from(raw);
            }
            _ if arg.starts_with("--data=") => {
                cfg.data = PathBuf::from(&arg["--data=".len()..]);
            }
            other => eprintln!("ignoring {other}"),
        }
    }
    Ok(Some(cfg))
}

fn parse_args() -> Result<Option<CliArgs>, String> {
    parse_args_from(std::env::args().skip(1))
}

fn parse_command_body(body: &Bytes) -> Result<Value, String> {
    if body.is_empty() { Ok(Value::Null) } else { serde_json::from_slice(body).map_err(|err| err.to_string()) }
}

async fn sync_player_settings(ctx: &Ctx) {
    if let Ok(s) = ctx.core.settings().await {
        ctx.engine.set_hardware_decoding(s.hardware_decoding);
        ctx.engine.set_match_frame_rate(s.match_frame_rate);
    }
}

async fn dispatch(ctx: &Ctx, cmd: &str, a: &Value) -> Result<Value, AppError> {
    match cmd {
        "player_engine" => Ok(match ctx.engine.probe() {
            Ok(detail) => json!({"available": true, "detail": detail, "embedded": false}),
            Err(detail) => json!({"available": false, "detail": detail, "embedded": false}),
        }),
        "window_fullscreen" => Ok(json!(false)),
        // Desktop-shell commands: there's no shell here, so answer the way a browser dev session can.
        "install_info" => Ok(json!({"kind": "other", "canSelfUpdate": false})),
        "display_hdr" => Ok(Value::Null),
        "diagnostics_open" => Ok(Value::Null),
        "sync_open_login_page" => Ok(Value::Null),
        "deep_link_take_pending" => Ok(json!([])),
        // The bridge itself doesn't start without its database.
        "startup_failure" => Ok(Value::Null),
        "startup_open_data_folder" => Ok(Value::Null),
        "startup_set_database_aside" => Err(nimbus_application::AppError::invalid("The database is fine")),
        "network_adapters_list" => Ok(json!([])),
        // No casting from a browser dev session: no devices, and nothing to control.
        "start_cast_discovery" => Ok(Value::Null),
        "stop_cast_discovery" => Ok(Value::Null),
        "cast_play" => Ok(Value::Null),
        "cast_pause" => Ok(Value::Null),
        "cast_seek" => Ok(Value::Null),
        "cast_set_volume" => Ok(Value::Null),
        "cast_stop" => Ok(Value::Null),
        "get_cast_devices" => Ok(json!([])),
        "cast_load_media" => Err(nimbus_application::AppError::new(nimbus_application::ErrorCode::Player, "Casting needs the desktop app")),
        "kiosk_config" => Ok(json!({
            "envEnabled": std::env::var("NIMBUS_KIOSK").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")),
            "platform": std::env::consts::OS,
            "systemControlsSupported": false
        })),
        "kiosk_system_status" => Ok(json!({
            "network": { "connected": true, "kind": "wifi", "ssid": "Preview Wi-Fi", "signal": 82, "device": "wlan0" },
            "battery": { "percent": 78, "charging": false, "status": "Discharging", "name": "BAT0" },
            "brightness": { "available": true, "percent": 75, "device": "preview_backlight" },
            "audio": { "available": true, "volumePercent": 65, "muted": false, "sinks": [{ "id": "default", "name": "Built-in Speakers", "isDefault": true }], "backend": "preview" }
        })),
        "kiosk_wifi_scan" => Ok(json!([])),
        "kiosk_bluetooth_list" => Ok(json!([])),
        "kiosk_brightness_get" => Ok(json!({ "available": false, "percent": 100, "device": null })),
        "kiosk_audio_get" => Ok(json!({ "available": false, "volumePercent": 100, "muted": false, "sinks": [], "backend": null })),
        "kiosk_lock_status" => Ok(json!({ "enabled": false, "mode": "off", "profileId": null, "profileName": null, "unlocked": true })),
        "kiosk_lock_relock" => Ok(json!({ "enabled": false, "mode": "off", "profileId": null, "profileName": null, "unlocked": true })),
        "kiosk_wifi_connect" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_wifi_forget" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_bluetooth_connect" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_bluetooth_disconnect" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_bluetooth_remove" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_brightness_set" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_audio_set_volume" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_audio_set_mute" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_audio_set_sink" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_power_action" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_os_update_status" => Ok(json!({
            "available": false,
            "activeSlot": null,
            "activeVersion": null,
            "stagedVersion": null,
            "bootHealth": "unknown",
            "rebootRequired": false,
            "updating": false,
            "updateState": "idle",
            "detail": null
        })),
        "kiosk_os_update_trigger" => Err(nimbus_application::AppError::invalid("Nimbus OS updates need the desktop app on Linux")),
        "kiosk_lock_verify" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        "kiosk_lock_configure" => Err(nimbus_application::AppError::invalid("System controls need the desktop app on Linux")),
        _ => {
            let v = nimbus_application::commands::dispatch(&ctx.core, cmd, a).await?;
            if cmd == "settings_set"
                && let Some(hw) = v.get("hardwareDecoding").and_then(Value::as_bool)
            {
                ctx.engine.set_hardware_decoding(hw);
            } else if matches!(cmd, "profile_select" | "settings_reset") {
                // Another profile or reset settings may change hardware-decoding preference.
                sync_player_settings(ctx).await;
            }
            Ok(v)
        }
    }
}

async fn api(State(ctx): State<Ctx>, Path(cmd): Path<String>, body: Bytes) -> Response {
    let args = match parse_command_body(&body) {
        Ok(v) => v,
        Err(err) => {
            tracing::warn!(command = %cmd, "invalid JSON request body: {err}");
            return (StatusCode::BAD_REQUEST, format!("invalid JSON body: {err}")).into_response();
        }
    };
    match dispatch(&ctx, &cmd, &args).await {
        Ok(v) => Json(v).into_response(),
        Err(e) => {
            tracing::warn!(command = %cmd, code = ?e.code, "{}", e.message);
            (StatusCode::BAD_REQUEST, Json(e)).into_response()
        }
    }
}

fn event_stream<T>(mut rx: broadcast::Receiver<T>, mut shutdown: watch::Receiver<bool>) -> impl Stream<Item = Result<Event, Infallible>>
where
    T: Serialize + Clone + Send + 'static,
{
    async_stream(move |tx| async move {
        loop {
            if *shutdown.borrow() {
                break;
            }
            tokio::select! {
                biased;
                _ = shutdown.changed() => break,
                res = rx.recv() => match res {
                    Ok(ev) => match serde_json::to_string(&ev) {
                        Ok(payload) => {
                            if tx.send(Ok(Event::default().data(payload))).await.is_err() {
                                break;
                            }
                        }
                        Err(err) => {
                            tracing::warn!("failed to serialize SSE event: {err}");
                        }
                    },
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        tracing::debug!(skipped, "SSE subscriber lagged");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
        }
    })
}

async fn events(State(ctx): State<Ctx>) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    Sse::new(event_stream(ctx.core.subscribe(), ctx.shutdown.clone())).keep_alive(KeepAlive::default())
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

fn extract_hostname(authority: &str) -> Option<&str> {
    if let Some(rest) = authority.strip_prefix('[') {
        let end = rest.find(']')?;
        let host = &authority[..=end + 1];
        let suffix = &rest[end + 1..];
        if suffix.is_empty() || suffix.strip_prefix(':').is_some_and(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())) {
            Some(host)
        } else {
            None
        }
    } else if let Some((host, port)) = authority.split_once(':') {
        if !host.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) { Some(host) } else { None }
    } else if !authority.is_empty() {
        Some(authority)
    } else {
        None
    }
}

fn is_loopback_host(host: &str) -> bool {
    matches!(host.to_ascii_lowercase().as_str(), "127.0.0.1" | "localhost" | "[::1]")
}

fn is_allowed_origin(origin: &str) -> bool {
    let Some((_, rest)) = origin.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let Some(host) = extract_hostname(authority) else {
        return false;
    };
    is_loopback_host(host) || host.eq_ignore_ascii_case("tauri.localhost")
}

async fn guard(headers: HeaderMap, req: Request, next: Next) -> Response {
    let host = headers.get("host").and_then(|h| h.to_str().ok()).unwrap_or("");
    if !extract_hostname(host).is_some_and(is_loopback_host) {
        return (StatusCode::FORBIDDEN, "bad host").into_response();
    }
    if let Some(origin) = headers.get("origin")
        && !origin.to_str().ok().is_some_and(is_allowed_origin)
    {
        return (StatusCode::FORBIDDEN, "bad origin").into_response();
    }
    if req.method() == axum::http::Method::POST && !headers.contains_key("x-nimbus-dev") {
        return (StatusCode::FORBIDDEN, "missing X-Nimbus-Dev header").into_response();
    }
    next.run(req).await
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };

    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut sig) => {
                sig.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}

fn main() {
    // On Unix, set `LC_NUMERIC=C` once on the main thread before spawning Tokio worker threads.
    nimbus_playback_mpv::init_c_numeric_locale();
    tokio::runtime::Builder::new_multi_thread().enable_all().build().expect("build tokio runtime").block_on(async_main());
}

async fn async_main() {
    let CliArgs { port, data, headless } = match parse_args() {
        Ok(Some(cfg)) => cfg,
        Ok(None) => {
            println!("Usage: nimbus-dev-bridge [--port 5174] [--data ./nimbus-dev-data] [--headless]");
            return;
        }
        Err(err) => {
            eprintln!("{err}\nUsage: nimbus-dev-bridge [--port 5174] [--data ./nimbus-dev-data] [--headless]");
            std::process::exit(2);
        }
    };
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
    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let ctx = Ctx { core, engine: engine.expect("player"), shutdown: shutdown_rx };
    sync_player_settings(&ctx).await;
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
            shutdown_signal().await;
            let _ = shutdown_tx.send(true);
            let _ = ctx.core.stop().await;
        })
        .await
        .expect("serve");
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::{TcpListener, TcpStream};
    use tokio::time::{Duration, timeout};

    fn args(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn cli_args_parse_and_validate() {
        assert_eq!(
            parse_args_from(args(&[])).unwrap(),
            Some(CliArgs { port: 5174, data: PathBuf::from("nimbus-dev-data"), headless: false })
        );
        assert_eq!(
            parse_args_from(args(&["--port=6100", "--data", "/tmp/nimbus", "--headless"])).unwrap(),
            Some(CliArgs { port: 6100, data: PathBuf::from("/tmp/nimbus"), headless: true })
        );
        assert_eq!(parse_args_from(args(&["--help"])).unwrap(), None);
        assert!(parse_args_from(args(&["--port"])).is_err());
        assert!(parse_args_from(args(&["--port", "--headless"])).is_err());
        assert!(parse_args_from(args(&["--data"])).is_err());
    }

    #[test]
    fn host_and_origin_validation_handles_ipv6_and_rejects_spoofs() {
        assert_eq!(extract_hostname("127.0.0.1:5174"), Some("127.0.0.1"));
        assert_eq!(extract_hostname("LOCALHOST"), Some("LOCALHOST"));
        assert_eq!(extract_hostname("[::1]"), Some("[::1]"));
        assert_eq!(extract_hostname("[::1]:5174"), Some("[::1]"));
        assert_eq!(extract_hostname("[::1"), None);
        assert_eq!(extract_hostname("[::1]:abc"), None);
        assert_eq!(extract_hostname("127.0.0.1:abc"), None);

        assert!(is_loopback_host("127.0.0.1"));
        assert!(is_loopback_host("LOCALHOST"));
        assert!(is_loopback_host("[::1]"));
        assert!(!is_loopback_host("127.0.0.2"));
        assert!(!is_loopback_host("localhost.evil.com"));

        assert!(is_allowed_origin("http://localhost:5173"));
        assert!(is_allowed_origin("http://127.0.0.1:5173"));
        assert!(is_allowed_origin("http://[::1]:5173"));
        assert!(is_allowed_origin("tauri://localhost"));
        assert!(is_allowed_origin("https://tauri.localhost"));
        assert!(!is_allowed_origin("https://evil.example"));
        assert!(!is_allowed_origin("http://localhost.evil.example"));
        assert!(!is_allowed_origin("null"));
    }

    #[test]
    fn command_body_accepts_empty_and_valid_json() {
        assert_eq!(parse_command_body(&Bytes::new()).unwrap(), Value::Null);
        assert_eq!(parse_command_body(&Bytes::from_static(br#"{"volume":80}"#)).unwrap(), json!({"volume": 80}));
        assert!(parse_command_body(&Bytes::from_static(b"{not-json")).is_err());
    }

    async fn send_raw(addr: SocketAddr, raw_req: &str) -> String {
        let mut stream = TcpStream::connect(addr).await.unwrap();
        stream.write_all(raw_req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        String::from_utf8_lossy(&buf).into_owned()
    }

    #[tokio::test]
    async fn guard_enforces_host_origin_and_dev_header() {
        let app = Router::new()
            .route(
                "/api/ping",
                post(|body: Bytes| async move {
                    match parse_command_body(&body) {
                        Ok(v) => Json(v).into_response(),
                        Err(e) => (StatusCode::BAD_REQUEST, e).into_response(),
                    }
                }),
            )
            .layer(middleware::from_fn(guard));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let bad_host = send_raw(
            addr,
            "POST /api/ping HTTP/1.1\r\nHost: evil.example\r\nX-Nimbus-Dev: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(bad_host.starts_with("HTTP/1.1 403"));

        let bad_origin = send_raw(
            addr,
            "POST /api/ping HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: https://evil.example\r\nX-Nimbus-Dev: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(bad_origin.starts_with("HTTP/1.1 403"));

        let missing_header =
            send_raw(addr, "POST /api/ping HTTP/1.1\r\nHost: [::1]\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").await;
        assert!(missing_header.starts_with("HTTP/1.1 403"));

        let empty_ok = send_raw(
            addr,
            "POST /api/ping HTTP/1.1\r\nHost: [::1]\r\nOrigin: http://localhost:5173\r\nX-Nimbus-Dev: 1\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await;
        assert!(empty_ok.starts_with("HTTP/1.1 200"));
        assert!(empty_ok.ends_with("\r\n\r\nnull"));

        server.abort();
    }

    #[tokio::test]
    async fn sse_stream_emits_events_and_closes_on_shutdown() {
        let (event_tx, _) = broadcast::channel::<Value>(8);
        let (shutdown_tx, shutdown_rx) = watch::channel(false);

        let app = Router::new()
            .route(
                "/api/events",
                get({
                    let event_tx = event_tx.clone();
                    let shutdown_rx = shutdown_rx.clone();
                    move || async move { Sse::new(event_stream(event_tx.subscribe(), shutdown_rx)) }
                }),
            )
            .layer(middleware::from_fn(guard));

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mut srv_shutdown = shutdown_rx.clone();
        let server = tokio::spawn(async move {
            axum::serve(listener, app)
                .with_graceful_shutdown(async move {
                    let _ = srv_shutdown.wait_for(|&done| done).await;
                })
                .await
                .unwrap();
        });

        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(b"GET /api/events HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://localhost:5173\r\nConnection: close\r\n\r\n")
            .await
            .unwrap();

        let mut buf = [0u8; 512];
        let n = timeout(Duration::from_secs(2), client.read(&mut buf)).await.unwrap().unwrap();
        let head = String::from_utf8_lossy(&buf[..n]);
        assert!(head.starts_with("HTTP/1.1 200"));

        event_tx.send(json!({"type": "ready"})).unwrap();
        let mut received = head.into_owned();
        while !received.contains(r#"data: {"type":"ready"}"#) {
            let n = timeout(Duration::from_secs(2), client.read(&mut buf)).await.unwrap().unwrap();
            assert!(n > 0, "SSE stream closed before delivering event");
            received.push_str(&String::from_utf8_lossy(&buf[..n]));
        }

        shutdown_tx.send(true).unwrap();
        // The response is chunked, so the closing "0\r\n\r\n" chunk can arrive before the connection closes: read until EOF.
        let mut tail = Vec::new();
        loop {
            let n = timeout(Duration::from_secs(2), client.read(&mut buf)).await.unwrap().unwrap();
            if n == 0 {
                break;
            }
            tail.extend_from_slice(&buf[..n]);
        }
        assert!(tail.is_empty() || tail.ends_with(b"0\r\n\r\n"), "unexpected data after shutdown: {tail:?}");
        timeout(Duration::from_secs(2), server).await.unwrap().unwrap();
    }
}
