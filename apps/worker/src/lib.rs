//! Job handlers registered by the worker. Phase 1 ships maintenance jobs;
//! crawling and analysis handlers arrive with their phases.

use std::time::Duration;

use async_trait::async_trait;
use seo_job_engine::{JobContext, JobError, JobHandler, Registry};
use serde_json::{json, Value};

pub const PRUNE_NONCES: &str = "maintenance.prune_agent_nonces";
pub const PRUNE_SESSIONS: &str = "maintenance.prune_sessions";
pub const PRUNE_JOBS: &str = "maintenance.prune_jobs";

fn db_err(e: seo_db::DbError) -> JobError {
    JobError::Retryable(e.to_string())
}

struct PruneNonces;

#[async_trait]
impl JobHandler for PruneNonces {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let n = seo_db::agents::prune_nonces(&mut conn, seo_agent_protocol::NONCE_RETENTION_SECS)
            .await
            .map_err(db_err)?;
        Ok(json!({ "deleted": n }))
    }
}

struct PruneSessions;

#[async_trait]
impl JobHandler for PruneSessions {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let n = seo_db::users::prune_sessions(&mut conn)
            .await
            .map_err(db_err)?;
        Ok(json!({ "deleted": n }))
    }
}

struct PruneJobs {
    retention: Duration,
}

#[async_trait]
impl JobHandler for PruneJobs {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let n = seo_job_engine::queue::prune_jobs(&mut conn, self.retention)
            .await
            .map_err(db_err)?;
        Ok(json!({ "deleted": n }))
    }
}

pub fn registry(job_retention: Duration) -> Registry {
    Registry::new()
        .register(PRUNE_NONCES, PruneNonces)
        .register(PRUNE_SESSIONS, PruneSessions)
        .register(
            PRUNE_JOBS,
            PruneJobs {
                retention: job_retention,
            },
        )
}
