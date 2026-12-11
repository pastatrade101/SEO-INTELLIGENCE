//! Incidents (grouped, deduplicated alerts), notification channels,
//! deliveries and maintenance windows.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};
use seo_core::PageRequest;

pub fn severity_rank(s: &str) -> i32 {
    match s {
        "critical" => 3,
        "warning" => 2,
        _ => 1,
    }
}

const RANK_SQL: &str = "CASE {} WHEN 'critical' THEN 3 WHEN 'warning' THEN 2 ELSE 1 END";

fn rank(col: &str) -> String {
    RANK_SQL.replace("{}", col)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Incident {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub website_id: Option<Uuid>,
    pub dedup_key: String,
    /// `monitor` or `crawl`.
    pub source: String,
    pub title: String,
    /// `info`, `warning` or `critical`.
    pub severity: String,
    /// `open`, `acknowledged` or `resolved`.
    pub status: String,
    pub opened_at: DateTime<Utc>,
    pub acknowledged_at: Option<DateTime<Utc>>,
    pub acknowledged_by: Option<Uuid>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub resolved_by: Option<Uuid>,
    pub resolution: Option<String>,
    pub last_event_at: DateTime<Utc>,
    pub event_count: i32,
}

const INCIDENT_COLS: &str = "id, organization_id, website_id, dedup_key, source, title, severity, status,
    opened_at, acknowledged_at, acknowledged_by, resolved_at, resolved_by, resolution, last_event_at, event_count";

pub struct Raise<'a> {
    pub org_id: Uuid,
    pub website_id: Option<Uuid>,
    pub dedup_key: &'a str,
    pub source: &'a str,
    pub title: &'a str,
    pub severity: &'a str,
    pub event_kind: &'a str,
    pub message: &'a str,
    pub details: &'a Value,
}

#[derive(Debug, Clone)]
pub struct RaiseOutcome {
    pub incident: Incident,
    pub created: bool,
    /// An existing incident's severity went up.
    pub escalated: bool,
}

/// Opens an incident, or adds the event to the open one with the same key.
pub async fn raise(conn: &mut PgConnection, r: &Raise<'_>) -> DbResult<RaiseOutcome> {
    let mut tx = sqlx::Connection::begin(&mut *conn).await?;
    let existing: Option<Incident> = sqlx::query_as(&format!(
        "SELECT {INCIDENT_COLS} FROM incidents
         WHERE organization_id = $1 AND dedup_key = $2 AND status <> 'resolved' FOR UPDATE"
    ))
    .bind(r.org_id)
    .bind(r.dedup_key)
    .fetch_optional(&mut *tx)
    .await?;
    let (incident, created, escalated) = match existing {
        Some(prev) => {
            let escalated = severity_rank(r.severity) > severity_rank(&prev.severity);
            let inc: Incident = sqlx::query_as(&format!(
                "UPDATE incidents SET last_event_at = now(), event_count = event_count + 1,
                        severity = CASE WHEN {} > {} THEN $2 ELSE severity END
                 WHERE id = $1 RETURNING {INCIDENT_COLS}",
                rank("$2"),
                rank("severity")
            ))
            .bind(prev.id)
            .bind(r.severity)
            .fetch_one(&mut *tx)
            .await?;
            (inc, false, escalated)
        }
        None => {
            let inc: Incident = sqlx::query_as(&format!(
                "INSERT INTO incidents (id, organization_id, website_id, dedup_key, source, title, severity)
                 VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {INCIDENT_COLS}"
            ))
            .bind(Uuid::now_v7())
            .bind(r.org_id)
            .bind(r.website_id)
            .bind(r.dedup_key)
            .bind(r.source)
            .bind(r.title)
            .bind(r.severity)
            .fetch_one(&mut *tx)
            .await?;
            (inc, true, false)
        }
    };
    add_event(
        &mut tx,
        r.org_id,
        incident.id,
        r.event_kind,
        r.message,
        r.details,
    )
    .await?;
    tx.commit().await?;
    Ok(RaiseOutcome {
        incident,
        created,
        escalated,
    })
}

async fn add_event(
    conn: &mut PgConnection,
    org: Uuid,
    incident_id: Uuid,
    kind: &str,
    message: &str,
    details: &Value,
) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO incident_events (id, organization_id, incident_id, kind, message, details)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(incident_id)
    .bind(kind)
    .bind(message)
    .bind(details)
    .execute(conn)
    .await?;
    Ok(())
}

/// Automatic recovery: resolves the open incident with this key, if any.
pub async fn resolve_by_key(
    conn: &mut PgConnection,
    org_id: Uuid,
    dedup_key: &str,
    message: &str,
    details: &Value,
) -> DbResult<Option<Incident>> {
    let mut tx = sqlx::Connection::begin(&mut *conn).await?;
    let inc: Option<Incident> = sqlx::query_as(&format!(
        "UPDATE incidents SET status = 'resolved', resolved_at = now(), resolution = 'recovered',
                last_event_at = now()
         WHERE organization_id = $1 AND dedup_key = $2 AND status <> 'resolved'
         RETURNING {INCIDENT_COLS}"
    ))
    .bind(org_id)
    .bind(dedup_key)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some(i) = &inc {
        add_event(&mut tx, org_id, i.id, "recovered", message, details).await?;
    }
    tx.commit().await?;
    Ok(inc)
}

#[derive(Debug, Clone, Default)]
pub struct IncidentFilter {
    pub status: Option<String>,
    pub website_id: Option<Uuid>,
}

pub async fn list_incidents(
    tx: &mut TenantTx,
    f: &IncidentFilter,
    page: &PageRequest,
) -> DbResult<Vec<Incident>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {INCIDENT_COLS} FROM incidents
         WHERE ($1::text IS NULL OR status = $1) AND ($2::uuid IS NULL OR website_id = $2) AND id > $3
         ORDER BY id LIMIT $4"
    ))
    .bind(&f.status)
    .bind(f.website_id)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get_incident(tx: &mut TenantTx, id: Uuid) -> DbResult<Incident> {
    Ok(sqlx::query_as(&format!(
        "SELECT {INCIDENT_COLS} FROM incidents WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn load_incident(conn: &mut PgConnection, id: Uuid) -> DbResult<Incident> {
    Ok(sqlx::query_as(&format!(
        "SELECT {INCIDENT_COLS} FROM incidents WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(conn)
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct IncidentEvent {
    pub id: Uuid,
    pub kind: String,
    pub message: String,
    #[schema(value_type = Object)]
    pub details: Value,
    pub created_at: DateTime<Utc>,
}

pub async fn incident_events(tx: &mut TenantTx, id: Uuid) -> DbResult<Vec<IncidentEvent>> {
    Ok(sqlx::query_as(
        "SELECT id, kind, message, details, created_at FROM incident_events
         WHERE incident_id = $1 ORDER BY created_at, id LIMIT 500",
    )
    .bind(id)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn acknowledge(tx: &mut TenantTx, id: Uuid, user: Uuid) -> DbResult<Incident> {
    let inc: Incident = sqlx::query_as(&format!(
        "UPDATE incidents SET status = 'acknowledged', acknowledged_at = now(), acknowledged_by = $2
         WHERE id = $1 AND status = 'open' RETURNING {INCIDENT_COLS}"
    ))
    .bind(id)
    .bind(user)
    .fetch_optional(tx.conn())
    .await?
    .ok_or_else(|| DbError::Conflict("incident is not open".into()))?;
    let org = tx.org_id();
    add_event(
        tx.conn(),
        org,
        id,
        "acknowledged",
        "Acknowledged",
        &Value::Null,
    )
    .await?;
    Ok(inc)
}

pub async fn resolve_manually(
    tx: &mut TenantTx,
    id: Uuid,
    user: Uuid,
    note: &str,
) -> DbResult<Incident> {
    let inc: Incident = sqlx::query_as(&format!(
        "UPDATE incidents SET status = 'resolved', resolved_at = now(), resolved_by = $2, resolution = $3
         WHERE id = $1 AND status <> 'resolved' RETURNING {INCIDENT_COLS}"
    ))
    .bind(id)
    .bind(user)
    .bind(note)
    .fetch_optional(tx.conn())
    .await?
    .ok_or_else(|| DbError::Conflict("incident is already resolved".into()))?;
    let org = tx.org_id();
    add_event(tx.conn(), org, id, "resolved", note, &Value::Null).await?;
    Ok(inc)
}

// ---------------------------------------------------------------- channels

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Channel {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub name: String,
    /// `email` or `webhook`.
    pub kind: String,
    #[schema(value_type = Object)]
    pub config: Value,
    pub min_severity: String,
    pub remind_after_minutes: Option<i32>,
    pub enabled: bool,
    pub created_at: DateTime<Utc>,
}

const CHANNEL_COLS: &str =
    "id, organization_id, name, kind, config, min_severity, remind_after_minutes, enabled, created_at";

pub struct NewChannel<'a> {
    pub id: Uuid,
    pub name: &'a str,
    pub kind: &'a str,
    pub config: &'a Value,
    pub secret_ciphertext: Option<&'a [u8]>,
    pub encryption_key_id: Option<&'a str>,
    pub min_severity: &'a str,
    pub remind_after_minutes: Option<i32>,
}

pub async fn create_channel(tx: &mut TenantTx, c: &NewChannel<'_>) -> DbResult<Channel> {
    let org = tx.org_id();
    Ok(sqlx::query_as(&format!(
        "INSERT INTO notification_channels (id, organization_id, name, kind, config, secret_ciphertext,
                                            encryption_key_id, min_severity, remind_after_minutes)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9) RETURNING {CHANNEL_COLS}"
    ))
    .bind(c.id)
    .bind(org)
    .bind(c.name)
    .bind(c.kind)
    .bind(c.config)
    .bind(c.secret_ciphertext)
    .bind(c.encryption_key_id)
    .bind(c.min_severity)
    .bind(c.remind_after_minutes)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn list_channels(tx: &mut TenantTx) -> DbResult<Vec<Channel>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {CHANNEL_COLS} FROM notification_channels ORDER BY id LIMIT 200"
    ))
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_channel_enabled(tx: &mut TenantTx, id: Uuid, enabled: bool) -> DbResult<Channel> {
    Ok(sqlx::query_as(&format!(
        "UPDATE notification_channels SET enabled = $2 WHERE id = $1 RETURNING {CHANNEL_COLS}"
    ))
    .bind(id)
    .bind(enabled)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn delete_channel(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query("DELETE FROM notification_channels WHERE id = $1")
        .bind(id)
        .execute(tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

// ----------------------------------------------------------- deliveries

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Notification {
    pub id: Uuid,
    pub incident_id: Uuid,
    pub channel_id: Option<Uuid>,
    pub channel_kind: String,
    /// `opened`, `escalated`, `reminder` or `resolved`.
    pub event: String,
    /// `pending`, `sent`, `failed` or `suppressed`.
    pub status: String,
    pub suppressed_reason: Option<String>,
    pub recipients: Vec<String>,
    pub attempts: i32,
    pub last_error: Option<String>,
    pub created_at: DateTime<Utc>,
    pub sent_at: Option<DateTime<Utc>>,
}

const NOTIFICATION_COLS: &str =
    "id, incident_id, channel_id, channel_kind, event, status, suppressed_reason,
    recipients, attempts, last_error, created_at, sent_at";

pub async fn incident_notifications(
    tx: &mut TenantTx,
    incident_id: Uuid,
) -> DbResult<Vec<Notification>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {NOTIFICATION_COLS} FROM notifications WHERE incident_id = $1 ORDER BY created_at, id LIMIT 500"
    ))
    .bind(incident_id)
    .fetch_all(tx.conn())
    .await?)
}

/// Creates the deliveries for an incident event and returns the ids that
/// must be sent (pending). Routing: enabled organization channels whose
/// minimum severity is met, plus the website's own notification e-mails.
/// During an active maintenance window deliveries are recorded as
/// `suppressed` instead. `email_available` is false when the server has no
/// SMTP configuration; e-mail deliveries are then recorded as `failed`.
pub async fn plan_notifications(
    conn: &mut PgConnection,
    incident: &Incident,
    event: &str,
    email_available: bool,
) -> DbResult<Vec<Uuid>> {
    let mut tx = sqlx::Connection::begin(&mut *conn).await?;
    let in_maintenance: Option<String> = sqlx::query_scalar(
        "SELECT reason FROM maintenance_windows
         WHERE organization_id = $1 AND starts_at <= now() AND ends_at > now()
           AND (website_id IS NULL OR website_id = $2)
         ORDER BY ends_at DESC LIMIT 1",
    )
    .bind(incident.organization_id)
    .bind(incident.website_id)
    .fetch_optional(&mut *tx)
    .await?;

    let mut targets: Vec<(Option<Uuid>, String, Vec<String>)> = Vec::new();
    let channels: Vec<(Uuid, String, Value)> = sqlx::query_as(&format!(
        "SELECT id, kind, config FROM notification_channels
         WHERE organization_id = $1 AND enabled AND {} <= {}",
        rank("min_severity"),
        rank("$2")
    ))
    .bind(incident.organization_id)
    .bind(&incident.severity)
    .fetch_all(&mut *tx)
    .await?;
    for (id, kind, config) in channels {
        let recipients = if kind == "email" {
            string_list(&config, "recipients")
        } else {
            vec![]
        };
        targets.push((Some(id), kind, recipients));
    }
    if let Some(website_id) = incident.website_id {
        let prefs: Option<Value> =
            sqlx::query_scalar("SELECT notification_preferences FROM websites WHERE id = $1")
                .bind(website_id)
                .fetch_optional(&mut *tx)
                .await?;
        if let Some(p) = prefs {
            let emails = string_list(&p, "emails");
            let min = p
                .get("min_severity")
                .and_then(Value::as_str)
                .unwrap_or("warning");
            if !emails.is_empty() && severity_rank(&incident.severity) >= severity_rank(min) {
                targets.push((None, "email".into(), emails));
            }
        }
    }

    let mut pending = Vec::new();
    for (channel_id, kind, recipients) in targets {
        let (status, reason, error): (&str, Option<&str>, Option<&str>) =
            if in_maintenance.is_some() {
                ("suppressed", Some("maintenance_window"), None)
            } else if kind == "email" && !email_available {
                (
                    "failed",
                    None,
                    Some("e-mail delivery is not configured on this server (SEO_SMTP_URL)"),
                )
            } else {
                ("pending", None, None)
            };
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO notifications (id, organization_id, incident_id, channel_id, channel_kind, event,
                                        status, suppressed_reason, recipients, last_error)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(id)
        .bind(incident.organization_id)
        .bind(incident.id)
        .bind(channel_id)
        .bind(&kind)
        .bind(event)
        .bind(status)
        .bind(reason)
        .bind(&recipients)
        .bind(error)
        .execute(&mut *tx)
        .await?;
        if status == "pending" {
            pending.push(id);
        }
    }
    tx.commit().await?;
    Ok(pending)
}

fn string_list(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

/// What the delivery job needs.
#[derive(Debug, Clone, FromRow)]
pub struct Delivery {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub incident_id: Uuid,
    pub channel_id: Option<Uuid>,
    pub channel_kind: String,
    pub event: String,
    pub status: String,
    pub recipients: Vec<String>,
    pub channel_config: Option<Value>,
    pub secret_ciphertext: Option<Vec<u8>>,
    pub encryption_key_id: Option<String>,
}

pub async fn load_delivery(conn: &mut PgConnection, id: Uuid) -> DbResult<Delivery> {
    Ok(sqlx::query_as(
        "SELECT n.id, n.organization_id, n.incident_id, n.channel_id, n.channel_kind, n.event, n.status,
                n.recipients, c.config AS channel_config, c.secret_ciphertext, c.encryption_key_id
         FROM notifications n LEFT JOIN notification_channels c ON c.id = n.channel_id
         WHERE n.id = $1",
    )
    .bind(id)
    .fetch_one(conn)
    .await?)
}

/// `ok`: sent. Otherwise the attempt is counted and the error kept; the job
/// engine retries, and `final_failure` marks the delivery as failed.
pub async fn mark_delivery(
    conn: &mut PgConnection,
    id: Uuid,
    ok: bool,
    error: Option<&str>,
    final_failure: bool,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE notifications SET attempts = attempts + 1,
                status = CASE WHEN $2 THEN 'sent' WHEN $4 THEN 'failed' ELSE status END,
                sent_at = CASE WHEN $2 THEN now() ELSE sent_at END,
                last_error = CASE WHEN $2 THEN NULL ELSE $3 END
         WHERE id = $1",
    )
    .bind(id)
    .bind(ok)
    .bind(error)
    .bind(final_failure)
    .execute(conn)
    .await?;
    Ok(())
}

/// Critical incidents still open (not acknowledged) longer than a channel's
/// `remind_after_minutes`, not yet reminded. Marks them reminded.
pub async fn claim_reminders(conn: &mut PgConnection) -> DbResult<Vec<Incident>> {
    Ok(sqlx::query_as(&format!(
        "UPDATE incidents i SET reminded_at = now()
         WHERE i.status = 'open' AND i.severity = 'critical' AND i.reminded_at IS NULL
           AND EXISTS (SELECT 1 FROM notification_channels c
                       WHERE c.organization_id = i.organization_id AND c.enabled
                         AND c.remind_after_minutes IS NOT NULL
                         AND i.opened_at < now() - make_interval(mins => c.remind_after_minutes))
         RETURNING {}",
        INCIDENT_COLS
            .split(',')
            .map(|c| format!("i.{}", c.trim()))
            .collect::<Vec<_>>()
            .join(", ")
    ))
    .fetch_all(conn)
    .await?)
}

// ------------------------------------------------------ maintenance windows

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct MaintenanceWindow {
    pub id: Uuid,
    pub website_id: Option<Uuid>,
    pub starts_at: DateTime<Utc>,
    pub ends_at: DateTime<Utc>,
    pub reason: String,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

pub async fn create_window(
    tx: &mut TenantTx,
    website_id: Option<Uuid>,
    starts_at: DateTime<Utc>,
    ends_at: DateTime<Utc>,
    reason: &str,
    user: Uuid,
) -> DbResult<MaintenanceWindow> {
    let org = tx.org_id();
    Ok(sqlx::query_as(
        "INSERT INTO maintenance_windows (id, organization_id, website_id, starts_at, ends_at, reason, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         RETURNING id, website_id, starts_at, ends_at, reason, created_by, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(website_id)
    .bind(starts_at)
    .bind(ends_at)
    .bind(reason)
    .bind(user)
    .fetch_one(tx.conn())
    .await?)
}

/// Windows that have not ended yet.
pub async fn list_windows(tx: &mut TenantTx) -> DbResult<Vec<MaintenanceWindow>> {
    Ok(sqlx::query_as(
        "SELECT id, website_id, starts_at, ends_at, reason, created_by, created_at
         FROM maintenance_windows WHERE ends_at > now() ORDER BY starts_at LIMIT 200",
    )
    .fetch_all(tx.conn())
    .await?)
}

pub async fn delete_window(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    let n = sqlx::query("DELETE FROM maintenance_windows WHERE id = $1")
        .bind(id)
        .execute(tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}
