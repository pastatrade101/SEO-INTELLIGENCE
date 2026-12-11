use anyhow::Context;
use seo_config::{Env, LogFormat, WorkerConfig};
use seo_job_engine::{Worker, WorkerSettings};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = WorkerConfig::load(&Env).context("invalid configuration")?;
    seo_observability::init_tracing("seo-worker", cfg.log_format == LogFormat::Json);
    let pool = seo_db::connect(&cfg.database)
        .await
        .context("database connection")?;
    seo_db::check_runtime_role(&pool, seo_db::RuntimeRole::Worker)
        .await
        .map_err(anyhow::Error::msg)?;

    let worker = Worker::new(
        pool,
        seo_worker::registry(
            std::sync::Arc::new(
                seo_worker::Deps::from_config(&cfg).context("worker dependencies")?,
            ),
            cfg.job_retention,
        ),
        WorkerSettings {
            worker_id: cfg.worker_id.clone(),
            concurrency: cfg.concurrency,
            lease: cfg.lease,
            poll_interval: cfg.poll_interval,
            shutdown_grace: cfg.shutdown_grace,
        },
    );
    let shutdown = CancellationToken::new();
    let token = shutdown.clone();
    tokio::spawn(async move {
        wait_for_signal().await;
        tracing::info!("shutdown signal received");
        token.cancel();
    });
    worker.run(shutdown).await;
    Ok(())
}

async fn wait_for_signal() {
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
}
