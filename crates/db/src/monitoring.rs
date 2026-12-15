//! Website monitors (HTTP, TLS certificate, DNS, robots.txt, sitemap) and
//! their check history.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbResult, TenantTx};
use seo_core::PageRequest;

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Monitor {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub website_id: Uuid,
    /// `http`, `ssl`, `dns`, `robots` or `sitemap`.
    pub kind: String,
    pub name: String,
    pub target: String,
    #[schema(value_type = Object)]
    pub config: Value,
    pub interval_seconds: i32,
    /// Consecutive failed checks before the monitor is considered down.
    pub failure_threshold: i32,
    pub enabled: bool,
    /// `unknown`, `up`, `degraded` or `down`.
    pub state: String,
    pub consecutive_failures: i32,
    #[serde(skip)]
    pub last_fingerprint: Option<String>,
    pub last_checked_at: Option<DateTime<Utc>>,
    pub last_state_change_at: Option<DateTime<Utc>>,
    pub next_check_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

const MONITOR_COLS: &str =
    "id, organization_id, website_id, kind, name, target, config, interval_seconds,
    failure_threshold, enabled, state, consecutive_failures, last_fingerprint, last_checked_at,
    last_state_change_at, next_check_at, created_at";

pub struct NewMonitor<'a> {
    pub website_id: Uuid,
    pub kind: &'a str,
    pub name: &'a str,
    pub target: &'a str,
    pub config: &'a Value,
    pub interval_seconds: i32,
    pub failure_threshold: i32,
    /// When the first check runs (default now). Daily form checks start at
    /// a set time of day and keep it.
    pub first_check_at: Option<DateTime<Utc>>,
}

pub async fn create_monitor(tx: &mut TenantTx, m: &NewMonitor<'_>) -> DbResult<Monitor> {
    let org = tx.org_id();
    Ok(sqlx::query_as(&format!(
        "INSERT INTO monitors (id, organization_id, website_id, kind, name, target, config, interval_seconds,
                               failure_threshold, next_check_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, COALESCE($10, now())) RETURNING {MONITOR_COLS}"
    ))
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(m.website_id)
    .bind(m.kind)
    .bind(m.name)
    .bind(m.target)
    .bind(m.config)
    .bind(m.interval_seconds)
    .bind(m.failure_threshold)
    .bind(m.first_check_at)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn list_monitors(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Vec<Monitor>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {MONITOR_COLS} FROM monitors WHERE website_id = $1 ORDER BY id LIMIT 500"
    ))
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get_monitor(tx: &mut TenantTx, id: Uuid) -> DbResult<Monitor> {
    Ok(sqlx::query_as(&format!(
        "SELECT {MONITOR_COLS} FROM monitors WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn load_monitor(conn: &mut PgConnection, id: Uuid) -> DbResult<Monitor> {
    Ok(sqlx::query_as(&format!(
        "SELECT {MONITOR_COLS} FROM monitors WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(conn)
    .await?)
}

#[derive(Debug, Clone, Default)]
pub struct MonitorUpdate {
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub interval_seconds: Option<i32>,
    pub failure_threshold: Option<i32>,
    pub config: Option<Value>,
}

pub async fn update_monitor(tx: &mut TenantTx, id: Uuid, u: &MonitorUpdate) -> DbResult<Monitor> {
    Ok(sqlx::query_as(&format!(
        "UPDATE monitors SET name = COALESCE($2, name), enabled = COALESCE($3, enabled),
                interval_seconds = COALESCE($4, interval_seconds),
                failure_threshold = COALESCE($5, failure_threshold), config = COALESCE($6, config)
         WHERE id = $1 RETURNING {MONITOR_COLS}"
    ))
    .bind(id)
    .bind(&u.name)
    .bind(u.enabled)
    .bind(u.interval_seconds)
    .bind(u.failure_threshold)
    .bind(&u.config)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn delete_monitor(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query("DELETE FROM monitors WHERE id = $1")
        .bind(id)
        .execute(tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(crate::DbError::NotFound);
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct MonitorCheck {
    pub id: Uuid,
    pub monitor_id: Uuid,
    pub checked_at: DateTime<Utc>,
    /// `up`, `degraded` or `down`.
    pub outcome: String,
    pub latency_ms: Option<i32>,
    pub status_code: Option<i32>,
    pub error: Option<String>,
    #[schema(value_type = Object)]
    pub details: Value,
}

pub async fn list_checks(
    tx: &mut TenantTx,
    monitor_id: Uuid,
    page: &PageRequest,
) -> DbResult<Vec<MonitorCheck>> {
    // Newest first: keyset on id descending (UUID v7 is time-ordered).
    let before = page.after.map(|c| c.0).unwrap_or(Uuid::max());
    Ok(sqlx::query_as(
        "SELECT id, monitor_id, checked_at, outcome, latency_ms, status_code, error, details
         FROM monitor_checks WHERE monitor_id = $1 AND id < $2 ORDER BY id DESC LIMIT $3",
    )
    .bind(monitor_id)
    .bind(before)
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

/// Monitors whose check is due; their next check time is advanced in the
/// same statement so concurrent dispatchers never pick the same one.
/// Form checks keep their time of day (the next check is a whole number of
/// intervals after the one that was due); others run an interval after now.
pub async fn claim_due(
    conn: &mut PgConnection,
    limit: i64,
) -> DbResult<Vec<(Uuid, Uuid, DateTime<Utc>)>> {
    Ok(sqlx::query_as(
        "WITH due AS (
             SELECT id FROM monitors WHERE enabled AND next_check_at <= now()
             ORDER BY next_check_at LIMIT $1 FOR UPDATE SKIP LOCKED
         )
         UPDATE monitors m SET next_check_at = CASE
             WHEN m.kind IN ('form', 'submit') THEN m.next_check_at + make_interval(secs => (m.interval_seconds
                 * (floor(extract(epoch FROM now() - m.next_check_at) / m.interval_seconds) + 1))::float8)
             ELSE now() + make_interval(secs => m.interval_seconds) END
         FROM due WHERE m.id = due.id
         RETURNING m.id, m.organization_id, m.next_check_at",
    )
    .bind(limit)
    .fetch_all(conn)
    .await?)
}

pub struct CheckResult {
    pub outcome: &'static str,
    pub latency_ms: Option<i32>,
    pub status_code: Option<i32>,
    pub error: Option<String>,
    pub details: Value,
    /// Content fingerprint (DNS answers, robots.txt), for change detection.
    pub fingerprint: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Transition {
    pub previous: String,
    pub current: String,
    /// The fingerprint differs from the previous non-empty one.
    pub content_changed: bool,
    pub previous_fingerprint: Option<String>,
}

/// Stores a check and updates the monitor state:
/// - `up` resets the failure counter;
/// - `degraded` takes effect immediately;
/// - `down` takes effect after `failure_threshold` consecutive failures
///   (until then the previous state is kept), which suppresses flapping.
pub async fn record_check(
    conn: &mut PgConnection,
    monitor_id: Uuid,
    r: &CheckResult,
) -> DbResult<Transition> {
    let mut tx = sqlx::Connection::begin(&mut *conn).await?;
    let (org, state, failures, threshold, last_fp): (Uuid, String, i32, i32, Option<String>) = sqlx::query_as(
        "SELECT organization_id, state, consecutive_failures, failure_threshold, last_fingerprint
         FROM monitors WHERE id = $1 FOR UPDATE",
    )
    .bind(monitor_id)
    .fetch_one(&mut *tx)
    .await?;
    let failures = if r.outcome == "down" { failures + 1 } else { 0 };
    let new_state = match r.outcome {
        "down" if failures >= threshold => "down".to_string(),
        "down" => state.clone(),
        other => other.to_string(),
    };
    let content_changed = matches!((&last_fp, &r.fingerprint), (Some(a), Some(b)) if a != b);
    sqlx::query(
        "INSERT INTO monitor_checks (id, organization_id, monitor_id, outcome, latency_ms, status_code, error, details)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(monitor_id)
    .bind(r.outcome)
    .bind(r.latency_ms)
    .bind(r.status_code)
    .bind(&r.error)
    .bind(&r.details)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE monitors SET state = $2, consecutive_failures = $3, last_checked_at = now(),
                last_fingerprint = COALESCE($4, last_fingerprint),
                last_state_change_at = CASE WHEN state <> $2 THEN now() ELSE last_state_change_at END
         WHERE id = $1",
    )
    .bind(monitor_id)
    .bind(&new_state)
    .bind(failures)
    .bind(&r.fingerprint)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(Transition {
        previous: state,
        current: new_state,
        content_changed,
        previous_fingerprint: last_fp,
    })
}
