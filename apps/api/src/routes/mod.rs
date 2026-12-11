pub mod agent_protocol;
pub mod agents;
pub mod audit;
pub mod auth;
pub mod crawls;
pub mod findings;
pub mod health;
pub mod hierarchy;
pub mod jobs;
pub mod monitoring;
pub mod orgs;
pub mod search;

use seo_core::Page;
use seo_db::audit::{Actor, AuditEntry};
use serde::Serialize;
use serde_json::Value;
use sqlx::PgConnection;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::ApiResult;

/// Record an audit event on the given connection (normally the same
/// transaction as the change, so the change and its record commit together).
#[allow(clippy::too_many_arguments)]
pub async fn audit(
    conn: &mut PgConnection,
    org: Option<Uuid>,
    actor: Actor,
    action: &str,
    target_type: Option<&str>,
    target_id: Option<Uuid>,
    metadata: Value,
    request_id: &Option<String>,
) -> ApiResult<()> {
    seo_db::audit::record(
        conn,
        &AuditEntry {
            organization_id: org,
            actor,
            action,
            target_type,
            target_id,
            metadata,
            request_id: request_id.as_deref(),
        },
    )
    .await?;
    Ok(())
}

/// JSON page envelope (documented generically in OpenAPI).
#[derive(Debug, Serialize, ToSchema)]
pub struct Paged<T> {
    pub items: Vec<T>,
    /// Pass as `cursor` to fetch the next page; absent on the last page.
    pub next_cursor: Option<String>,
}

impl<T> From<Page<T>> for Paged<T> {
    fn from(p: Page<T>) -> Self {
        Self {
            items: p.items,
            next_cursor: p.next_cursor,
        }
    }
}
