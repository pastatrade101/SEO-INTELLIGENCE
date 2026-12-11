//! Worker runtime: bounded concurrency, lease heartbeats, cancellation,
//! panic isolation and graceful shutdown.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use serde_json::Value;
use sqlx::PgPool;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;
use tracing::Instrument;

use crate::queue::{self, ClaimedJob, FailOutcome, LeaseStatus};

#[derive(Debug, thiserror::Error)]
pub enum JobError {
    /// Transient: retried with backoff until `max_attempts`.
    #[error("{0}")]
    Retryable(String),
    /// The job can never succeed as submitted (bad payload, missing entity).
    #[error("{0}")]
    Permanent(String),
}

pub struct JobContext {
    pub job: ClaimedJob,
    pub pool: PgPool,
    /// Cancelled when an operator cancels the job or the lease is lost.
    pub cancel: CancellationToken,
}

#[async_trait]
pub trait JobHandler: Send + Sync + 'static {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError>;
}

#[derive(Default, Clone)]
pub struct Registry {
    handlers: HashMap<String, Arc<dyn JobHandler>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(mut self, kind: &str, handler: impl JobHandler) -> Self {
        self.handlers.insert(kind.to_string(), Arc::new(handler));
        self
    }

    pub fn kinds(&self) -> Vec<String> {
        let mut k: Vec<String> = self.handlers.keys().cloned().collect();
        k.sort();
        k
    }

    fn get(&self, kind: &str) -> Option<Arc<dyn JobHandler>> {
        self.handlers.get(kind).cloned()
    }
}

#[derive(Debug, Clone)]
pub struct WorkerSettings {
    pub worker_id: String,
    pub concurrency: usize,
    pub lease: Duration,
    pub poll_interval: Duration,
    pub shutdown_grace: Duration,
}

#[derive(Clone)]
pub struct Worker {
    pool: PgPool,
    registry: Arc<Registry>,
    settings: WorkerSettings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Succeeded,
    Retrying,
    Failed,
    Dead,
    Cancelled,
    LeaseLost,
}

impl Worker {
    pub fn new(pool: PgPool, registry: Registry, settings: WorkerSettings) -> Self {
        Self {
            pool,
            registry: Arc::new(registry),
            settings,
        }
    }

    /// Run until `shutdown` is cancelled, then drain in-flight jobs for up to
    /// `shutdown_grace`. Jobs still running after that are reclaimed by other
    /// workers once their lease expires.
    pub async fn run(&self, shutdown: CancellationToken) {
        let kinds = self.registry.kinds();
        let permits = Arc::new(Semaphore::new(self.settings.concurrency));
        tracing::info!(worker_id = %self.settings.worker_id, ?kinds, concurrency = self.settings.concurrency, "worker started");
        while !shutdown.is_cancelled() {
            let available = permits.available_permits();
            if available == 0 {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    p = permits.clone().acquire_owned() => drop(p),
                }
                continue;
            }
            let claimed = match queue::claim(
                &self.pool,
                &self.settings.worker_id,
                self.settings.lease,
                available as i64,
                &kinds,
            )
            .await
            {
                Ok(jobs) => jobs,
                Err(e) => {
                    tracing::error!(error = %e, "claim failed; backing off");
                    Vec::new()
                }
            };
            if claimed.is_empty() {
                tokio::select! {
                    _ = shutdown.cancelled() => break,
                    _ = tokio::time::sleep(self.settings.poll_interval) => {}
                }
                continue;
            }
            for job in claimed {
                let Ok(permit) = permits.clone().acquire_owned().await else {
                    break;
                };
                let this = self.clone();
                tokio::spawn(async move {
                    this.process(job).await;
                    drop(permit);
                });
            }
        }
        tracing::info!("shutdown requested; draining in-flight jobs");
        let all = self.settings.concurrency as u32;
        match tokio::time::timeout(
            self.settings.shutdown_grace,
            permits.clone().acquire_many_owned(all),
        )
        .await
        {
            Ok(_) => tracing::info!("worker drained cleanly"),
            Err(_) => tracing::warn!(
                "grace period elapsed; remaining jobs will be reclaimed after lease expiry"
            ),
        }
    }

    /// Claim and process at most `limit` jobs sequentially. Used by tests and
    /// the CLI to run work deterministically.
    pub async fn run_once(
        &self,
        limit: i64,
    ) -> Result<Vec<(uuid::Uuid, Outcome)>, seo_db::DbError> {
        let jobs = queue::claim(
            &self.pool,
            &self.settings.worker_id,
            self.settings.lease,
            limit,
            &self.registry.kinds(),
        )
        .await?;
        let mut out = Vec::new();
        for job in jobs {
            let id = job.id;
            out.push((id, self.process(job).await));
        }
        Ok(out)
    }

    async fn process(&self, job: ClaimedJob) -> Outcome {
        let span =
            tracing::info_span!("job", job_id = %job.id, kind = %job.kind, attempt = job.attempts);
        self.process_inner(job).instrument(span).await
    }

    async fn process_inner(&self, job: ClaimedJob) -> Outcome {
        let Some(handler) = self.registry.get(&job.kind) else {
            // Unreachable in practice: we only claim registered kinds.
            return self
                .record_failure(&job, "no handler registered", false)
                .await;
        };
        let cancel = CancellationToken::new();
        let ctx = Arc::new(JobContext {
            job: job.clone(),
            pool: self.pool.clone(),
            cancel: cancel.clone(),
        });
        let run_ctx = ctx.clone();
        // Spawned so a panic in the handler is isolated and reported as a failure.
        let mut task = tokio::spawn(async move { handler.handle(&run_ctx).await });
        let mut ticker = tokio::time::interval(self.settings.lease / 3);
        ticker.tick().await;
        let mut lease_lost = false;
        let result = loop {
            tokio::select! {
                res = &mut task => break res,
                _ = ticker.tick() => {
                    match queue::heartbeat(&self.pool, &job, &self.settings.worker_id, self.settings.lease).await {
                        Ok(LeaseStatus::Held { cancel_requested: true }) => cancel.cancel(),
                        Ok(LeaseStatus::Held { .. }) => {}
                        Ok(LeaseStatus::Lost) => {
                            tracing::warn!("lease lost; abandoning job");
                            lease_lost = true;
                            cancel.cancel();
                            task.abort();
                        }
                        Err(e) => tracing::warn!(error = %e, "heartbeat failed"),
                    }
                }
            }
        };
        if lease_lost {
            return Outcome::LeaseLost;
        }
        let outcome = match result {
            Err(join) if join.is_panic() => {
                self.record_failure(&job, "handler panicked", true).await
            }
            Err(_) => self.record_failure(&job, "handler aborted", true).await,
            Ok(_) if cancel.is_cancelled() => {
                match queue::mark_cancelled(&self.pool, &job, &self.settings.worker_id).await {
                    Ok(true) => Outcome::Cancelled,
                    Ok(false) => Outcome::LeaseLost,
                    Err(e) => {
                        tracing::error!(error = %e, "could not record cancellation");
                        Outcome::LeaseLost
                    }
                }
            }
            Ok(Ok(value)) => {
                match queue::complete(&self.pool, &job, &self.settings.worker_id, &value).await {
                    Ok(true) => Outcome::Succeeded,
                    Ok(false) => Outcome::LeaseLost,
                    Err(e) => {
                        tracing::error!(error = %e, "could not record completion; job will be retried after lease expiry");
                        Outcome::LeaseLost
                    }
                }
            }
            Ok(Err(JobError::Retryable(msg))) => self.record_failure(&job, &msg, true).await,
            Ok(Err(JobError::Permanent(msg))) => self.record_failure(&job, &msg, false).await,
        };
        tracing::info!(outcome = ?outcome, "job finished");
        outcome
    }

    async fn record_failure(&self, job: &ClaimedJob, msg: &str, retryable: bool) -> Outcome {
        match queue::fail(&self.pool, job, &self.settings.worker_id, msg, retryable).await {
            Ok(FailOutcome::Retrying { run_at }) => {
                tracing::warn!(error = msg, %run_at, "job failed; will retry");
                Outcome::Retrying
            }
            Ok(FailOutcome::Failed) => {
                tracing::error!(error = msg, "job failed permanently");
                Outcome::Failed
            }
            Ok(FailOutcome::Dead) => {
                tracing::error!(error = msg, "job exhausted retries; dead-lettered");
                Outcome::Dead
            }
            Ok(FailOutcome::LeaseLost) => Outcome::LeaseLost,
            Err(e) => {
                tracing::error!(error = %e, "could not record failure");
                Outcome::LeaseLost
            }
        }
    }
}
