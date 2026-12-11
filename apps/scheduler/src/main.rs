use anyhow::Context;
use seo_config::{Env, LogFormat, SchedulerConfig};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cfg = SchedulerConfig::load(&Env).context("invalid configuration")?;
    seo_observability::init_tracing("seo-scheduler", cfg.log_format == LogFormat::Json);
    let pool = seo_db::connect(&cfg.database)
        .await
        .context("database connection")?;
    seo_db::check_runtime_role(&pool, seo_db::RuntimeRole::Worker)
        .await
        .map_err(anyhow::Error::msg)?;

    let shutdown = CancellationToken::new();
    let token = shutdown.clone();
    tokio::spawn(async move {
        let ctrl_c = async {
            let _ = tokio::signal::ctrl_c().await;
        };
        #[cfg(unix)]
        let term = async {
            if let Ok(mut s) =
                tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            {
                s.recv().await;
            }
        };
        #[cfg(not(unix))]
        let term = std::future::pending::<()>();
        tokio::select! { _ = ctrl_c => {}, _ = term => {} }
        token.cancel();
    });
    seo_job_engine::scheduler::run(pool, cfg.tick, shutdown).await;
    Ok(())
}
