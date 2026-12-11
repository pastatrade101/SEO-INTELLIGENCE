//! Operations Agent Protocol v1 endpoints, called by agents (docs/agent-protocol.md).

use axum::extract::State;
use axum::Json;
use chrono::Utc;
use seo_agent_protocol::{
    self as oap, CapabilitiesRequest, EnrollRequest, EnrollResponse, HeartbeatRequest,
    HeartbeatResponse, RotateResponse,
};
use seo_core::validate;
use seo_db::agents::{CapabilityInput, NewAgent, NewCredential};
use seo_db::audit::Actor;
use seo_db::TenantTx;
use serde::Serialize;
use serde_json::json;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult, Validator};
use crate::extract::{ClientIp, ReqId, SignedAgent};
use crate::routes::audit;
use crate::AppState;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(enroll))
        .routes(routes!(heartbeat))
        .routes(routes!(capabilities))
        .routes(routes!(rotate))
}

/// Overlap during which the previous credential keeps working after rotation.
pub const ROTATION_OVERLAP_SECS: i64 = 86_400;
const MAX_HEARTBEAT_DETAILS_BYTES: usize = 8 * 1024;

fn short_text(v: &mut Validator, field: &'static str, s: &str, max: usize) -> String {
    let t = s.trim();
    if t.is_empty() || t.chars().count() > max || t.chars().any(char::is_control) {
        v.fail(field, format!("must be 1-{max} printable characters"));
    }
    t.to_string()
}

fn check_protocol(version: &str) -> ApiResult<()> {
    if oap::SUPPORTED_VERSIONS.contains(&version) {
        Ok(())
    } else {
        Err(ApiError::UpgradeRequired(format!(
            "protocol version {version:?} is not supported; supported: {}",
            oap::SUPPORTED_VERSIONS.join(", ")
        )))
    }
}

/// Store a new signing secret for an agent, encrypted under the current master key.
async fn issue_credential(
    s: &AppState,
    tx: &mut TenantTx,
    agent_id: Uuid,
) -> ApiResult<(String, String)> {
    let key_id = seo_security::generate_key_id("oap");
    let secret = seo_security::generate_token("oaps");
    let master = &s.keys.current;
    let ciphertext =
        seo_security::encrypt(master.key.expose(), secret.as_bytes(), key_id.as_bytes())
            .map_err(ApiError::internal)?;
    seo_db::agents::insert_credential(
        tx,
        &NewCredential {
            key_id: &key_id,
            agent_id,
            secret_ciphertext: &ciphertext,
            encryption_key_id: &master.id,
        },
    )
    .await?;
    Ok((key_id, secret))
}

/// Exchange a single-use enrollment token for agent credentials.
#[utoipa::path(post, path = "/api/v1/agents/enroll", tag = "agent-protocol", request_body = EnrollRequest,
    responses((status = 200, body = EnrollResponse), (status = 401), (status = 422), (status = 426), (status = 429)))]
async fn enroll(
    State(s): State<AppState>,
    ClientIp(ip): ClientIp,
    ReqId(rid): ReqId,
    Json(req): Json<EnrollRequest>,
) -> ApiResult<Json<EnrollResponse>> {
    if !s.login_limiter.check(&format!("enroll:{ip}")) {
        return Err(ApiError::TooManyRequests);
    }
    check_protocol(&req.protocol_version)?;
    let mut v = Validator::default();
    let name = v.check(validate::name("agent_name", &req.agent_name, 200));
    let version = short_text(&mut v, "agent_version", &req.agent_version, 64);
    if req.runtime.chars().count() > 64 {
        v.fail("runtime", "must be at most 64 characters");
    }
    v.finish()?;
    if !req.enrollment_token.starts_with("enr_") || req.enrollment_token.len() > 128 {
        return Err(ApiError::Unauthorized);
    }

    let mut tx = s.pool.begin().await.map_err(ApiError::internal)?;
    let consumed = seo_db::agents::consume_enrollment_token(
        &mut tx,
        &seo_security::token_hash(&req.enrollment_token),
    )
    .await?
    .ok_or(ApiError::Unauthorized)?;
    let mut tx = TenantTx::from_tx(tx, consumed.organization_id).await?;
    let agent_id = seo_db::agents::create_agent(
        &mut tx,
        &NewAgent {
            website_id: consumed.website_id,
            name: &name.unwrap_or_default(),
            agent_version: &version,
            runtime: req.runtime.trim(),
            protocol_version: &req.protocol_version,
        },
    )
    .await?;
    let (key_id, secret) = issue_credential(&s, &mut tx, agent_id).await?;
    audit(
        tx.conn(),
        Some(consumed.organization_id),
        Actor::Agent(agent_id),
        "agent.enrolled",
        Some("agent"),
        Some(agent_id),
        json!({ "website_id": consumed.website_id, "key_id": key_id, "agent_version": version }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(EnrollResponse {
        agent_id,
        organization_id: consumed.organization_id,
        website_id: consumed.website_id,
        key_id,
        secret,
        protocol_version: oap::PROTOCOL_VERSION.into(),
        heartbeat_interval_secs: oap::DEFAULT_HEARTBEAT_INTERVAL_SECS,
    }))
}

#[utoipa::path(post, path = "/api/v1/agents/heartbeat", tag = "agent-protocol", security(("oap" = [])),
    request_body = HeartbeatRequest, responses((status = 200, body = HeartbeatResponse), (status = 401), (status = 422)))]
async fn heartbeat(
    State(s): State<AppState>,
    signed: SignedAgent<HeartbeatRequest>,
) -> ApiResult<Json<HeartbeatResponse>> {
    let SignedAgent { agent, body } = signed;
    let mut v = Validator::default();
    let version = short_text(&mut v, "agent_version", &body.agent_version, 64);
    if let Some(d) = &body.details {
        if serde_json::to_vec(d).map(|b| b.len()).unwrap_or(usize::MAX)
            > MAX_HEARTBEAT_DETAILS_BYTES
        {
            v.fail("details", "must be at most 8 KiB when serialized");
        }
    }
    v.finish()?;
    let mut tx = TenantTx::begin(&s.pool, agent.org_id).await?;
    seo_db::agents::record_heartbeat(
        &mut tx,
        agent.agent_id,
        &version,
        body.status.as_str(),
        body.details.as_ref(),
    )
    .await?;
    let emergency_stop =
        seo_db::orgs::emergency_stop_active(tx.conn(), agent.org_id, Some(agent.project_id))
            .await?;
    tx.commit().await?;
    Ok(Json(HeartbeatResponse {
        server_time: Utc::now().timestamp(),
        heartbeat_interval_secs: oap::DEFAULT_HEARTBEAT_INTERVAL_SECS,
        emergency_stop,
    }))
}

#[derive(Serialize, ToSchema)]
pub struct CapabilitiesAccepted {
    pub accepted: usize,
}

/// Replace the agent's declared capabilities. Declaring a capability does not
/// authorize its use: project optimization policy decides that.
#[utoipa::path(post, path = "/api/v1/agents/capabilities", tag = "agent-protocol", security(("oap" = [])),
    request_body = CapabilitiesRequest, responses((status = 200, body = CapabilitiesAccepted), (status = 401), (status = 422)))]
async fn capabilities(
    State(s): State<AppState>,
    ReqId(rid): ReqId,
    signed: SignedAgent<CapabilitiesRequest>,
) -> ApiResult<Json<CapabilitiesAccepted>> {
    let SignedAgent { agent, body } = signed;
    let mut v = Validator::default();
    if body.capabilities.len() > oap::MAX_CAPABILITIES {
        v.fail(
            "capabilities",
            format!("at most {} capabilities", oap::MAX_CAPABILITIES),
        );
    }
    let mut seen = std::collections::HashSet::new();
    for c in &body.capabilities {
        if !oap::valid_capability_name(&c.name) {
            v.fail(
                "capabilities.name",
                format!("invalid capability name {:?}", c.name),
            );
        }
        if !seen.insert(c.name.as_str()) {
            v.fail(
                "capabilities.name",
                format!("duplicate capability {:?}", c.name),
            );
        }
        if c.version.is_empty() || c.version.len() > 32 {
            v.fail("capabilities.version", "must be 1-32 characters");
        }
    }
    v.finish()?;
    let caps: Vec<CapabilityInput> = body
        .capabilities
        .iter()
        .map(|c| CapabilityInput {
            name: &c.name,
            version: &c.version,
            risk: c.risk.as_str(),
        })
        .collect();
    let mut tx = TenantTx::begin(&s.pool, agent.org_id).await?;
    seo_db::agents::replace_capabilities(&mut tx, agent.agent_id, &caps).await?;
    audit(
        tx.conn(),
        Some(agent.org_id),
        Actor::Agent(agent.agent_id),
        "agent.capabilities_declared",
        Some("agent"),
        Some(agent.agent_id),
        json!({ "capabilities": body.capabilities.iter().map(|c| &c.name).collect::<Vec<_>>() }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(CapabilitiesAccepted {
        accepted: caps.len(),
    }))
}

/// Issue a new credential. The credential that signed this request keeps
/// working for 24 hours so a deployed agent can switch without downtime.
#[utoipa::path(post, path = "/api/v1/agents/credentials/rotate", tag = "agent-protocol", security(("oap" = [])),
    request_body = Object, responses((status = 200, body = RotateResponse), (status = 401)))]
async fn rotate(
    State(s): State<AppState>,
    ReqId(rid): ReqId,
    signed: SignedAgent<serde_json::Value>,
) -> ApiResult<Json<RotateResponse>> {
    let agent = signed.agent;
    let mut tx = TenantTx::begin(&s.pool, agent.org_id).await?;
    let (key_id, secret) = issue_credential(&s, &mut tx, agent.agent_id).await?;
    let expires = seo_db::agents::expire_credential(
        &mut tx,
        agent.credential_id,
        Utc::now() + chrono::Duration::seconds(ROTATION_OVERLAP_SECS),
    )
    .await?;
    audit(
        tx.conn(),
        Some(agent.org_id),
        Actor::Agent(agent.agent_id),
        "agent.credential_rotated",
        Some("agent"),
        Some(agent.agent_id),
        json!({ "new_key_id": key_id, "previous_key_id": agent.key_id }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(RotateResponse {
        key_id,
        secret,
        previous_key_expires_at: expires,
    }))
}
