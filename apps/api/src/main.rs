use std::net::SocketAddr;

use anyhow::Context;
use seo_api::{build_router, AppState, HttpSettings};
use seo_config::{ApiConfig, Env, LogFormat};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("openapi") {
        let (_, doc) = seo_api::openapi::router().split_for_parts();
        println!("{}", doc.to_pretty_json()?);
        return Ok(());
    }
    let cfg = ApiConfig::load(&Env).context("invalid configuration")?;
    seo_observability::init_tracing("seo-api", cfg.log_format == LogFormat::Json);
    let metrics = seo_observability::init_metrics().context("metrics recorder")?;

    let pool = seo_db::connect(&cfg.database)
        .await
        .context("database connection")?;
    seo_db::check_runtime_role(&pool, seo_db::RuntimeRole::Api)
        .await
        .map_err(anyhow::Error::msg)?;
    let pending = seo_db::MIGRATOR.migrations.len();
    tracing::info!(known_migrations = pending, "database connected");

    let state = AppState::from_config(pool, &cfg, Some(metrics));
    let app = build_router(state, &HttpSettings::from_config(&cfg));

    let shutdown = CancellationToken::new();
    tokio::spawn(signal_handler(shutdown.clone()));
    let listener = tokio::net::TcpListener::bind(cfg.bind)
        .await
        .context("bind")?;
    tracing::info!(addr = %cfg.bind, "listening");
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move { shutdown.cancelled().await })
    .await?;
    tracing::info!("stopped");
    Ok(())
}

async fn signal_handler(token: CancellationToken) {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutdown signal received");
    token.cancel();
}
