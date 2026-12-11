use axum::extract::{Path, Query, State};
use axum::Json;
use seo_auth::Permission;
use seo_core::Page;
use seo_db::audit::Actor;
use seo_db::TenantTx;
use seo_job_engine::queue::{self, CancelOutcome, JobFilter};
use seo_job_engine::{Job, JobAttempt};
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult};
use crate::extract::{Org, PageParams, PageQuery, ReqId};
use crate::routes::{audit, Paged};
use crate::AppState;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_jobs))
        .routes(routes!(get_job))
        .routes(routes!(cancel_job))
}

const STATUSES: &[&str] = &[
    "queued",
    "running",
    "succeeded",
    "failed",
    "dead",
    "cancelled",
];

#[derive(Deserialize, IntoParams)]
pub struct JobQuery {
    /// queued, running, succeeded, failed, dead or cancelled.
    pub status: Option<String>,
    pub kind: Option<String>,
}

/// Jobs for this organization, newest first.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/jobs", tag = "jobs", security(("session" = [])),
    params(("org_id" = Uuid, Path), JobQuery, PageQuery), responses((status = 200, body = Paged<Job>)))]
async fn list_jobs(
    State(s): State<AppState>,
    Org(a): Org,
    Query(f): Query<JobQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<Job>>> {
    a.require(Permission::JobsRead)?;
    if let Some(st) = &f.status {
        if !STATUSES.contains(&st.as_str()) {
            return Err(ApiError::BadRequest(format!(
                "status must be one of {}",
                STATUSES.join(", ")
            )));
        }
    }
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = queue::list_jobs(
        &mut tx,
        &JobFilter {
            status: f.status,
            kind: f.kind,
        },
        &page,
    )
    .await?;
    Ok(Json(Page::from_rows(rows, &page, |j| j.id).into()))
}

#[derive(Serialize, ToSchema)]
pub struct JobDetail {
    #[serde(flatten)]
    pub job: Job,
    pub attempt_history: Vec<JobAttempt>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/jobs/{job_id}", tag = "jobs", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("job_id" = Uuid, Path)), responses((status = 200, body = JobDetail), (status = 404)))]
async fn get_job(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<JobDetail>> {
    let Path((_, id)) = path;
    a.require(Permission::JobsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let (job, attempt_history) = queue::get_job(&mut tx, id).await?;
    Ok(Json(JobDetail {
        job,
        attempt_history,
    }))
}

#[derive(Serialize, ToSchema)]
pub struct CancelResult {
    pub outcome: CancelOutcome,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/jobs/{job_id}/cancel", tag = "jobs", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("job_id" = Uuid, Path)), responses((status = 200, body = CancelResult), (status = 404)))]
async fn cancel_job(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<CancelResult>> {
    let Path((_, id)) = path;
    a.require(Permission::JobsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let outcome = queue::cancel(&mut tx, id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "job.cancel",
        Some("job"),
        Some(id),
        json!({ "outcome": outcome }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(CancelResult { outcome }))
}
