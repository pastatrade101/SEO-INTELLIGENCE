//! Append-only audit log. Metadata must never contain secrets or tokens.

use chrono::{DateTime, Utc};
use seo_core::PageRequest;
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

#[derive(Debug, Clone, Copy)]
pub enum Actor {
    User(Uuid),
    Agent(Uuid),
    System,
}

impl Actor {
    fn parts(self) -> (&'static str, Option<Uuid>) {
        match self {
            Actor::User(id) => ("user", Some(id)),
            Actor::Agent(id) => ("agent", Some(id)),
            Actor::System => ("system", None),
        }
    }
}

pub struct AuditEntry<'a> {
    pub organization_id: Option<Uuid>,
    pub actor: Actor,
    pub action: &'a str,
    pub target_type: Option<&'a str>,
    pub target_id: Option<Uuid>,
    pub metadata: Value,
    pub request_id: Option<&'a str>,
}

pub async fn record(conn: &mut PgConnection, e: &AuditEntry<'_>) -> DbResult<()> {
    let (actor_type, actor_id) = e.actor.parts();
    sqlx::query(
        "INSERT INTO audit_logs (id, organization_id, actor_type, actor_id, action, target_type, target_id, metadata, request_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(Uuid::now_v7())
    .bind(e.organization_id)
    .bind(actor_type)
    .bind(actor_id)
    .bind(e.action)
    .bind(e.target_type)
    .bind(e.target_id)
    .bind(&e.metadata)
    .bind(e.request_id)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct AuditLog {
    pub id: Uuid,
    pub actor_type: String,
    pub actor_id: Option<Uuid>,
    pub action: String,
    pub target_type: Option<String>,
    pub target_id: Option<Uuid>,
    #[schema(value_type = Object)]
    pub metadata: Value,
    pub request_id: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub struct AuditFilter {
    pub action_prefix: Option<String>,
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
}

/// Newest first. The cursor is the last id seen; ids are time ordered.
pub async fn list(
    tx: &mut TenantTx,
    f: &AuditFilter,
    page: &PageRequest,
) -> DbResult<Vec<AuditLog>> {
    let before = page.after.map(|c| c.0);
    let prefix = f.action_prefix.as_deref().map(|p| {
        format!(
            "{}%",
            p.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        )
    });
    Ok(sqlx::query_as(
        "SELECT id, actor_type, actor_id, action, target_type, target_id, metadata, request_id, created_at
         FROM audit_logs
         WHERE ($1::uuid IS NULL OR id < $1)
           AND ($2::text IS NULL OR action LIKE $2)
           AND ($3::timestamptz IS NULL OR created_at >= $3)
           AND ($4::timestamptz IS NULL OR created_at < $4)
         ORDER BY id DESC LIMIT $5",
    )
    .bind(before)
    .bind(prefix)
    .bind(f.since)
    .bind(f.until)
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}
