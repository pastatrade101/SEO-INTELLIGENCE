//! Interval scheduler. Safe to run more than once: schedule rows are locked
//! with SKIP LOCKED and each due tick enqueues with a deterministic
//! idempotency key, so duplicate schedulers cannot double-enqueue. An advisory
//! lock additionally keeps one active leader to avoid wasted work.

use std::time::Duration;

use chrono::{DateTime, Utc};
use seo_db::DbResult;
use serde_json::Value;
use sqlx::pool::PoolConnection;
use sqlx::{PgPool, Postgres};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::queue::{enqueue, NewJob};

/// Arbitrary constant identifying the scheduler's advisory lock.
const LEADER_LOCK_KEY: i64 = 0x5E0_5C4E_D01E;

#[derive(sqlx::FromRow)]
struct DueSchedule {
    id: Uuid,
    organization_id: Option<Uuid>,
    kind: String,
    payload: Value,
    next_run_at: DateTime<Utc>,
}

/// Enqueue every due schedule once and advance it past `now`, skipping any
/// missed intervals (no burst of catch-up jobs after downtime).
pub async fn tick(pool: &PgPool) -> DbResult<usize> {
    let mut tx = pool.begin().await?;
    let due: Vec<DueSchedule> = sqlx::query_as(
        "SELECT id, organization_id, kind, payload, next_run_at FROM schedules
         WHERE enabled AND next_run_at <= now()
         ORDER BY next_run_at
         FOR UPDATE SKIP LOCKED
         LIMIT 500",
    )
    .fetch_all(&mut *tx)
    .await?;
    for s in &due {
        let job = NewJob::new(s.organization_id, s.kind.clone(), s.payload.clone())
            .idempotency_key(format!("schedule:{}:{}", s.id, s.next_run_at.timestamp()));
        enqueue(&mut tx, &job).await?;
        sqlx::query(
            "UPDATE schedules SET
                 last_enqueued_at = now(),
                 next_run_at = next_run_at + make_interval(secs =>
                     interval_seconds * (floor(extract(epoch FROM now() - next_run_at) / interval_seconds) + 1))
             WHERE id = $1",
        )
        .bind(s.id)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(due.len())
}

async fn try_lead(pool: &PgPool) -> DbResult<Option<PoolConnection<Postgres>>> {
    let mut conn = pool.acquire().await?;
    let got: bool = sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
        .bind(LEADER_LOCK_KEY)
        .fetch_one(&mut *conn)
        .await?;
    Ok(got.then_some(conn))
}

pub async fn run(pool: PgPool, tick_every: Duration, shutdown: CancellationToken) {
    let mut leader: Option<PoolConnection<Postgres>> = None;
    loop {
        if leader.is_none() {
            match try_lead(&pool).await {
                Ok(Some(conn)) => {
                    tracing::info!("acquired scheduler leadership");
                    leader = Some(conn);
                }
                Ok(None) => tracing::debug!("another scheduler is leader; standing by"),
                Err(e) => tracing::error!(error = %e, "leadership check failed"),
            }
        }
        if let Some(conn) = leader.as_mut() {
            // Confirm the session holding the lock is still alive.
            if sqlx::query("SELECT 1").execute(&mut **conn).await.is_err() {
                tracing::warn!("lost leader connection");
                leader = None;
            } else {
                match tick(&pool).await {
                    Ok(0) => {}
                    Ok(n) => tracing::info!(enqueued = n, "scheduled jobs enqueued"),
                    Err(e) => tracing::error!(error = %e, "scheduler tick failed"),
                }
            }
        }
        tokio::select! {
            _ = shutdown.cancelled() => break,
            _ = tokio::time::sleep(tick_every) => {}
        }
    }
    if let Some(mut conn) = leader {
        let _ = sqlx::query("SELECT pg_advisory_unlock($1)")
            .bind(LEADER_LOCK_KEY)
            .execute(&mut *conn)
            .await;
    }
    tracing::info!("scheduler stopped");
}
