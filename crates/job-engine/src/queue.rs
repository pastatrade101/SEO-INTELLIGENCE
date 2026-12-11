//! Queue operations. Every state change after claiming is conditioned on the
//! caller still holding the lease (`lease_owner` and `attempts` match), so a
//! worker that lost its lease can never overwrite another worker's outcome.

use std::time::Duration;

use chrono::{DateTime, Utc};
use rand::Rng;
use seo_core::PageRequest;
use seo_db::{DbError, DbResult, TenantTx};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct NewJob {
    pub organization_id: Option<Uuid>,
    pub kind: String,
    pub payload: Value,
    pub priority: i16,
    pub run_at: Option<DateTime<Utc>>,
    pub max_attempts: i32,
    pub idempotency_key: Option<String>,
}

impl NewJob {
    pub fn new(organization_id: Option<Uuid>, kind: impl Into<String>, payload: Value) -> Self {
        Self {
            organization_id,
            kind: kind.into(),
            payload,
            priority: 100,
            run_at: None,
            max_attempts: 5,
            idempotency_key: None,
        }
    }

    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = Some(key.into());
        self
    }

    pub fn max_attempts(mut self, n: i32) -> Self {
        self.max_attempts = n;
        self
    }

    pub fn run_at(mut self, at: DateTime<Utc>) -> Self {
        self.run_at = Some(at);
        self
    }

    pub fn priority(mut self, p: i16) -> Self {
        self.priority = p;
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Enqueued {
    pub id: Uuid,
    /// False when an existing job with the same idempotency key was returned.
    pub created: bool,
}

/// Enqueue on any connection, so callers can create the job inside the same
/// transaction as the change that requires it.
pub async fn enqueue(conn: &mut PgConnection, j: &NewJob) -> DbResult<Enqueued> {
    let inserted: Option<Uuid> = sqlx::query_scalar(
        "INSERT INTO jobs (id, organization_id, kind, payload, priority, run_at, max_attempts, idempotency_key)
         VALUES ($1, $2, $3, $4, $5, coalesce($6, now()), $7, $8)
         ON CONFLICT ((coalesce(organization_id, '00000000-0000-0000-0000-000000000000'::uuid)), kind, idempotency_key)
             WHERE idempotency_key IS NOT NULL
         DO NOTHING
         RETURNING id",
    )
    .bind(Uuid::now_v7())
    .bind(j.organization_id)
    .bind(&j.kind)
    .bind(&j.payload)
    .bind(j.priority)
    .bind(j.run_at)
    .bind(j.max_attempts)
    .bind(&j.idempotency_key)
    .fetch_optional(&mut *conn)
    .await?;
    if let Some(id) = inserted {
        return Ok(Enqueued { id, created: true });
    }
    let id: Uuid = sqlx::query_scalar(
        "SELECT id FROM jobs
         WHERE coalesce(organization_id, '00000000-0000-0000-0000-000000000000'::uuid)
               = coalesce($1, '00000000-0000-0000-0000-000000000000'::uuid)
           AND kind = $2 AND idempotency_key = $3",
    )
    .bind(j.organization_id)
    .bind(&j.kind)
    .bind(&j.idempotency_key)
    .fetch_one(&mut *conn)
    .await?;
    Ok(Enqueued { id, created: false })
}

#[derive(Debug, Clone, FromRow)]
pub struct ClaimedJob {
    pub id: Uuid,
    pub organization_id: Option<Uuid>,
    pub kind: String,
    pub payload: Value,
    pub attempts: i32,
    pub max_attempts: i32,
}

/// Claim up to `limit` runnable jobs of the given kinds. Also reclaims jobs
/// whose lease expired (worker crash) and dead-letters expired jobs that had
/// already used their final attempt.
pub async fn claim(
    pool: &PgPool,
    worker_id: &str,
    lease: Duration,
    limit: i64,
    kinds: &[String],
) -> DbResult<Vec<ClaimedJob>> {
    let mut tx = pool.begin().await?;
    let lost: Vec<Uuid> = sqlx::query_scalar(
        "UPDATE jobs SET status = 'dead', finished_at = now(), lease_owner = NULL, lease_expires_at = NULL,
                last_error = 'lease expired during final attempt'
         WHERE status = 'running' AND lease_expires_at < now() AND attempts >= max_attempts
         RETURNING id",
    )
    .fetch_all(&mut *tx)
    .await?;
    let jobs: Vec<(ClaimedJob, bool)> = sqlx::query_as::<_, (Uuid, Option<Uuid>, String, Value, i32, i32, bool)>(
        "WITH picked AS (
             SELECT id, status = 'running' AS reclaimed FROM jobs
             WHERE ((status = 'queued' AND run_at <= now())
                 OR (status = 'running' AND lease_expires_at < now()))
               AND kind = ANY($4)
             ORDER BY priority, run_at
             FOR UPDATE SKIP LOCKED
             LIMIT $3)
         UPDATE jobs j SET
             status = 'running',
             attempts = j.attempts + 1,
             lease_owner = $1,
             lease_expires_at = now() + make_interval(secs => $2),
             last_error = CASE WHEN j.status = 'running' THEN 'lease expired; reclaimed' ELSE j.last_error END
         FROM picked WHERE j.id = picked.id
         RETURNING j.id, j.organization_id, j.kind, j.payload, j.attempts, j.max_attempts, picked.reclaimed",
    )
    .bind(worker_id)
    .bind(lease.as_secs_f64())
    .bind(limit)
    .bind(kinds)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(id, organization_id, kind, payload, attempts, max_attempts, reclaimed)| {
        (
            ClaimedJob {
                id,
                organization_id,
                kind,
                payload,
                attempts,
                max_attempts,
            },
            reclaimed,
        )
    })
    .collect();

    let mut lease_lost: Vec<Uuid> = jobs.iter().filter(|(_, r)| *r).map(|(j, _)| j.id).collect();
    lease_lost.extend(lost);
    if !lease_lost.is_empty() {
        sqlx::query(
            "UPDATE job_attempts SET outcome = 'lease_lost', finished_at = now()
             WHERE job_id = ANY($1) AND finished_at IS NULL",
        )
        .bind(&lease_lost)
        .execute(&mut *tx)
        .await?;
    }
    for (j, _) in &jobs {
        sqlx::query(
            "INSERT INTO job_attempts (id, job_id, organization_id, attempt, worker_id) VALUES ($1, $2, $3, $4, $5)",
        )
        .bind(Uuid::now_v7())
        .bind(j.id)
        .bind(j.organization_id)
        .bind(j.attempts)
        .bind(worker_id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(jobs.into_iter().map(|(j, _)| j).collect())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LeaseStatus {
    Held { cancel_requested: bool },
    Lost,
}

pub async fn heartbeat(
    pool: &PgPool,
    job: &ClaimedJob,
    worker_id: &str,
    lease: Duration,
) -> DbResult<LeaseStatus> {
    let row: Option<bool> = sqlx::query_scalar(
        "UPDATE jobs SET lease_expires_at = now() + make_interval(secs => $4)
         WHERE id = $1 AND lease_owner = $2 AND attempts = $3 AND status = 'running'
         RETURNING cancel_requested",
    )
    .bind(job.id)
    .bind(worker_id)
    .bind(job.attempts)
    .bind(lease.as_secs_f64())
    .fetch_optional(pool)
    .await?;
    Ok(match row {
        Some(cancel_requested) => LeaseStatus::Held { cancel_requested },
        None => LeaseStatus::Lost,
    })
}

async fn finish_attempt(
    conn: &mut PgConnection,
    job: &ClaimedJob,
    outcome: &str,
    error: Option<&str>,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE job_attempts SET finished_at = now(), outcome = $3, error = $4
         WHERE job_id = $1 AND attempt = $2 AND finished_at IS NULL",
    )
    .bind(job.id)
    .bind(job.attempts)
    .bind(outcome)
    .bind(error)
    .execute(conn)
    .await?;
    Ok(())
}

/// Returns false if the lease was lost (the result is discarded).
pub async fn complete(
    pool: &PgPool,
    job: &ClaimedJob,
    worker_id: &str,
    result: &Value,
) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let n = sqlx::query(
        "UPDATE jobs SET status = 'succeeded', result = $4, finished_at = now(),
                lease_owner = NULL, lease_expires_at = NULL, last_error = NULL
         WHERE id = $1 AND lease_owner = $2 AND attempts = $3 AND status = 'running'",
    )
    .bind(job.id)
    .bind(worker_id)
    .bind(job.attempts)
    .bind(result)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        tx.rollback().await?;
        return Ok(false);
    }
    finish_attempt(&mut tx, job, "succeeded", None).await?;
    tx.commit().await?;
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailOutcome {
    Retrying {
        run_at: DateTime<Utc>,
    },
    /// Non-retryable error.
    Failed,
    /// Retries exhausted: dead-lettered.
    Dead,
    LeaseLost,
}

/// Exponential backoff with ±20% jitter: 10s, 20s, 40s, ... capped at 1 hour.
pub fn backoff(attempt: i32) -> Duration {
    let exp = attempt.clamp(1, 20) - 1;
    let base = 10u64.saturating_mul(1u64 << exp).min(3600);
    let jitter = rand::thread_rng().gen_range(0.8..=1.2);
    Duration::from_secs_f64(base as f64 * jitter)
}

pub async fn fail(
    pool: &PgPool,
    job: &ClaimedJob,
    worker_id: &str,
    error: &str,
    retryable: bool,
) -> DbResult<FailOutcome> {
    let error: String = error.chars().take(4000).collect();
    let exhausted = job.attempts >= job.max_attempts;
    let (status, outcome_hint) = match (retryable, exhausted) {
        (false, _) => ("failed", FailOutcome::Failed),
        (true, true) => ("dead", FailOutcome::Dead),
        (true, false) => ("queued", FailOutcome::Retrying { run_at: Utc::now() }),
    };
    let delay = backoff(job.attempts);
    let mut tx = pool.begin().await?;
    let run_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "UPDATE jobs SET
             status = $4,
             last_error = $5,
             lease_owner = NULL,
             lease_expires_at = NULL,
             run_at = CASE WHEN $4 = 'queued' THEN now() + make_interval(secs => $6) ELSE run_at END,
             finished_at = CASE WHEN $4 = 'queued' THEN NULL ELSE now() END
         WHERE id = $1 AND lease_owner = $2 AND attempts = $3 AND status = 'running'
         RETURNING run_at",
    )
    .bind(job.id)
    .bind(worker_id)
    .bind(job.attempts)
    .bind(status)
    .bind(&error)
    .bind(delay.as_secs_f64())
    .fetch_optional(&mut *tx)
    .await?;
    let Some(run_at) = run_at else {
        tx.rollback().await?;
        return Ok(FailOutcome::LeaseLost);
    };
    finish_attempt(&mut tx, job, "failed", Some(&error)).await?;
    tx.commit().await?;
    Ok(match outcome_hint {
        FailOutcome::Retrying { .. } => FailOutcome::Retrying { run_at },
        other => other,
    })
}

/// A running job whose handler stopped because cancellation was requested.
pub async fn mark_cancelled(pool: &PgPool, job: &ClaimedJob, worker_id: &str) -> DbResult<bool> {
    let mut tx = pool.begin().await?;
    let n = sqlx::query(
        "UPDATE jobs SET status = 'cancelled', finished_at = now(), lease_owner = NULL, lease_expires_at = NULL
         WHERE id = $1 AND lease_owner = $2 AND attempts = $3 AND status = 'running'",
    )
    .bind(job.id)
    .bind(worker_id)
    .bind(job.attempts)
    .execute(&mut *tx)
    .await?
    .rows_affected();
    if n == 0 {
        tx.rollback().await?;
        return Ok(false);
    }
    finish_attempt(&mut tx, job, "cancelled", None).await?;
    tx.commit().await?;
    Ok(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CancelOutcome {
    /// Queued job cancelled immediately.
    Cancelled,
    /// Running job flagged; the worker stops it at its next heartbeat.
    CancelRequested,
    /// Already finished.
    NotCancellable,
}

pub async fn cancel(tx: &mut TenantTx, job_id: Uuid) -> DbResult<CancelOutcome> {
    let status: Option<String> =
        sqlx::query_scalar("SELECT status FROM jobs WHERE id = $1 FOR UPDATE")
            .bind(job_id)
            .fetch_optional(tx.conn())
            .await?;
    match status.as_deref() {
        None => Err(DbError::NotFound),
        Some("queued") => {
            sqlx::query("UPDATE jobs SET status = 'cancelled', finished_at = now() WHERE id = $1")
                .bind(job_id)
                .execute(tx.conn())
                .await?;
            Ok(CancelOutcome::Cancelled)
        }
        Some("running") => {
            sqlx::query("UPDATE jobs SET cancel_requested = true WHERE id = $1")
                .bind(job_id)
                .execute(tx.conn())
                .await?;
            Ok(CancelOutcome::CancelRequested)
        }
        Some(_) => Ok(CancelOutcome::NotCancellable),
    }
}

// --------------------------------------------------------------- read side

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Job {
    pub id: Uuid,
    pub kind: String,
    pub status: String,
    pub priority: i16,
    pub run_at: DateTime<Utc>,
    pub attempts: i32,
    pub max_attempts: i32,
    pub idempotency_key: Option<String>,
    pub cancel_requested: bool,
    pub last_error: Option<String>,
    #[schema(value_type = Option<Object>)]
    pub result: Option<Value>,
    pub created_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct JobAttempt {
    pub attempt: i32,
    pub worker_id: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
    pub outcome: Option<String>,
    pub error: Option<String>,
}

const JOB_COLS: &str =
    "id, kind, status, priority, run_at, attempts, max_attempts, idempotency_key,
    cancel_requested, last_error, result, created_at, finished_at";

pub struct JobFilter {
    pub status: Option<String>,
    pub kind: Option<String>,
}

/// Newest first.
pub async fn list_jobs(tx: &mut TenantTx, f: &JobFilter, page: &PageRequest) -> DbResult<Vec<Job>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {JOB_COLS} FROM jobs
         WHERE ($1::uuid IS NULL OR id < $1) AND ($2::text IS NULL OR status = $2) AND ($3::text IS NULL OR kind = $3)
         ORDER BY id DESC LIMIT $4"
    ))
    .bind(page.after.map(|c| c.0))
    .bind(&f.status)
    .bind(&f.kind)
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get_job(tx: &mut TenantTx, id: Uuid) -> DbResult<(Job, Vec<JobAttempt>)> {
    let job: Job = sqlx::query_as(&format!("SELECT {JOB_COLS} FROM jobs WHERE id = $1"))
        .bind(id)
        .fetch_optional(tx.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let attempts = sqlx::query_as(
        "SELECT attempt, worker_id, started_at, finished_at, outcome, error
         FROM job_attempts WHERE job_id = $1 ORDER BY attempt",
    )
    .bind(id)
    .fetch_all(tx.conn())
    .await?;
    Ok((job, attempts))
}

/// Delete finished jobs past retention (failed/dead are kept three times longer).
pub async fn prune_jobs(conn: &mut PgConnection, retention: Duration) -> DbResult<u64> {
    Ok(sqlx::query(
        "DELETE FROM jobs WHERE
            (status IN ('succeeded', 'cancelled') AND finished_at < now() - make_interval(secs => $1))
         OR (status IN ('failed', 'dead') AND finished_at < now() - make_interval(secs => $1 * 3))",
    )
    .bind(retention.as_secs_f64())
    .execute(conn)
    .await?
    .rows_affected())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_caps() {
        for _ in 0..50 {
            let b1 = backoff(1).as_secs_f64();
            assert!((8.0..=12.0).contains(&b1), "{b1}");
            let b3 = backoff(3).as_secs_f64();
            assert!((32.0..=48.0).contains(&b3), "{b3}");
            let big = backoff(50).as_secs_f64();
            assert!((3600.0 * 0.8..=3600.0 * 1.2).contains(&big), "{big}");
        }
        assert!(backoff(0).as_secs_f64() <= 12.0);
    }
}
