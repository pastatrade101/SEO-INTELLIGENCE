//! Agent administration by organization members.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use seo_auth::Permission;
use seo_core::{validate, Page};
use seo_db::agents::{Agent, AgentCapabilityRow};
use seo_db::audit::Actor;
use seo_db::TenantTx;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::error::{ApiResult, Validator};
use crate::extract::{Org, PageParams, PageQuery, ReqId};
use crate::routes::{audit, Paged};
use crate::AppState;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_enrollment_token))
        .routes(routes!(list_agents))
        .routes(routes!(get_agent))
        .routes(routes!(revoke_agent))
}

pub const MAX_ENROLLMENT_TTL_SECS: i64 = 86_400;

#[derive(Deserialize, ToSchema)]
pub struct CreateEnrollmentToken {
    pub website_id: Uuid,
    pub name: String,
    /// 60-86400 seconds (default 3600).
    pub expires_in_seconds: Option<i64>,
}

#[derive(Serialize, ToSchema)]
pub struct EnrollmentToken {
    pub id: Uuid,
    /// Single use. Shown once; give it to the agent's operator over a secure channel.
    pub enrollment_token: String,
    pub expires_at: DateTime<Utc>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/agents/enrollment-tokens", tag = "agents", security(("session" = [])),
    params(("org_id" = Uuid, Path)), request_body = CreateEnrollmentToken,
    responses((status = 201, body = EnrollmentToken), (status = 404), (status = 422)))]
async fn create_enrollment_token(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    Json(req): Json<CreateEnrollmentToken>,
) -> ApiResult<(StatusCode, Json<EnrollmentToken>)> {
    a.require(Permission::AgentsManage)?;
    let mut v = Validator::default();
    let name = v.check(validate::name("name", &req.name, 200));
    let ttl = req.expires_in_seconds.unwrap_or(3600);
    if !(60..=MAX_ENROLLMENT_TTL_SECS).contains(&ttl) {
        v.fail("expires_in_seconds", "must be 60-86400");
    }
    v.finish()?;
    let token = seo_security::generate_token("enr");
    let expires_at = Utc::now() + chrono::Duration::seconds(ttl);
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let id = seo_db::agents::create_enrollment_token(
        &mut tx,
        req.website_id,
        &name.unwrap_or_default(),
        &seo_security::token_hash(&token),
        expires_at,
        a.user_id,
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "agent.enrollment_token_created",
        Some("website"),
        Some(req.website_id),
        json!({ "token_id": id, "expires_at": expires_at }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(EnrollmentToken {
            id,
            enrollment_token: token,
            expires_at,
        }),
    ))
}

#[derive(Deserialize, IntoParams)]
pub struct AgentQuery {
    pub website_id: Option<Uuid>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/agents", tag = "agents", security(("session" = [])),
    params(("org_id" = Uuid, Path), AgentQuery, PageQuery), responses((status = 200, body = Paged<Agent>)))]
async fn list_agents(
    State(s): State<AppState>,
    Org(a): Org,
    Query(f): Query<AgentQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<Agent>>> {
    a.require(Permission::AgentsRead)?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = seo_db::agents::list_agents(&mut tx, f.website_id, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |r| r.id).into()))
}

#[derive(Serialize, ToSchema)]
pub struct AgentDetail {
    #[serde(flatten)]
    pub agent: Agent,
    pub capabilities: Vec<AgentCapabilityRow>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/agents/{agent_id}", tag = "agents", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("agent_id" = Uuid, Path)), responses((status = 200, body = AgentDetail), (status = 404)))]
async fn get_agent(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<AgentDetail>> {
    let Path((_, id)) = path;
    a.require(Permission::AgentsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let agent = seo_db::agents::get_agent(&mut tx, id).await?;
    let capabilities = seo_db::agents::list_capabilities(&mut tx, id).await?;
    Ok(Json(AgentDetail {
        agent,
        capabilities,
    }))
}

#[derive(Serialize, ToSchema)]
pub struct RevokeResult {
    pub credentials_revoked: u64,
}

/// Immediately revoke every credential of the agent and disable it.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/agents/{agent_id}/revoke", tag = "agents", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("agent_id" = Uuid, Path)), responses((status = 200, body = RevokeResult), (status = 404)))]
async fn revoke_agent(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<RevokeResult>> {
    let Path((_, id)) = path;
    a.require(Permission::AgentsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    seo_db::agents::set_agent_status(&mut tx, id, "disabled").await?;
    let n = seo_db::agents::revoke_agent_credentials(&mut tx, id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "agent.revoked",
        Some("agent"),
        Some(id),
        json!({ "credentials_revoked": n }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(RevokeResult {
        credentials_revoked: n,
    }))
}
