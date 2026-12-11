use axum::extract::{Query, State};
use axum::Json;
use chrono::{DateTime, Utc};
use seo_auth::Permission;
use seo_core::Page;
use seo_db::audit::{AuditFilter, AuditLog};
use seo_db::TenantTx;
use serde::Deserialize;
use utoipa::IntoParams;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::error::ApiResult;
use crate::extract::{Org, PageParams, PageQuery};
use crate::routes::Paged;
use crate::AppState;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new().routes(routes!(list_audit_logs))
}

#[derive(Deserialize, IntoParams)]
pub struct AuditQuery {
    /// Prefix match on action, e.g. `agent.` or `website.created`.
    pub action: Option<String>,
    /// Inclusive lower bound (RFC 3339).
    pub since: Option<DateTime<Utc>>,
    /// Exclusive upper bound (RFC 3339).
    pub until: Option<DateTime<Utc>>,
}

/// Audit events for this organization, newest first.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/audit-logs", tag = "audit", security(("session" = [])),
    params(("org_id" = Uuid, Path), AuditQuery, PageQuery), responses((status = 200, body = Paged<AuditLog>)))]
async fn list_audit_logs(
    State(s): State<AppState>,
    Org(a): Org,
    Query(f): Query<AuditQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<AuditLog>>> {
    a.require(Permission::AuditRead)?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let filter = AuditFilter {
        action_prefix: f.action.map(|a| a.chars().take(100).collect()),
        since: f.since,
        until: f.until,
    };
    let rows = seo_db::audit::list(&mut tx, &filter, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |r| r.id).into()))
}
