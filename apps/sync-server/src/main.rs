//! `nimbus-sync-server`: configured entirely by environment variables (see
//! `Config::from_env` and docs/SYNC.md). Listens on `NIMBUS_SYNC_BIND`
//! (default `0.0.0.0:8080`); put it behind a TLS-terminating reverse proxy.

use nimbus_sync_server::{AppState, Config, connect, router, spawn_maintenance};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,sqlx=warn".into()))
        .init();
    let config = Config::from_env()?;
    let bind = std::env::var("NIMBUS_SYNC_BIND").unwrap_or_else(|_| "0.0.0.0:8080".into());

    // The database may still be starting (docker compose); retry for a minute.
    let mut attempt = 0;
    let db = loop {
        match connect(&config.database_url).await {
            Ok(db) => break db,
            Err(e) if attempt < 30 => {
                attempt += 1;
                tracing::warn!("database not ready ({e}); retrying");
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Err(e) => return Err(e),
        }
    };
    spawn_maintenance(db.clone());
    let state = AppState::new(db, &config)?;
    let listener = tokio::net::TcpListener::bind(&bind).await?;
    tracing::info!(issuer = %config.oidc.issuer, "nimbus sync listening on {bind}");
    axum::serve(listener, router(state))
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

/// Resolves on Ctrl-C (SIGINT) or, on Unix, SIGTERM, which is what docker, systemd and Kubernetes send to stop a service.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut sig) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            sig.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {}
        _ = terminate => {}
    }
}
