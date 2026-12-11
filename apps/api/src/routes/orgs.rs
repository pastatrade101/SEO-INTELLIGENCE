use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::Json;
use seo_auth::{Permission, OWNER_RANK};
use seo_core::{validate, Page, Secret};
use seo_db::audit::Actor;
use seo_db::orgs::{Member, Organization, OrganizationWithRole};
use seo_db::users::User;
use seo_db::TenantTx;
use serde::Deserialize;
use serde_json::json;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult, Validator};
use crate::extract::{AuthUser, Org, PageParams, ReqId};
use crate::routes::auth::{check_password, normalized_email};
use crate::routes::{audit, Paged};
use crate::AppState;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(list_orgs, create_org))
        .routes(routes!(get_org, update_org))
        .routes(routes!(list_members, upsert_member))
        .routes(routes!(remove_member))
        .routes(routes!(create_user))
        .routes(routes!(set_emergency_stop))
}

/// Organizations the caller belongs to.
#[utoipa::path(get, path = "/api/v1/orgs", tag = "organizations", security(("session" = [])),
    params(crate::extract::PageQuery),
    responses((status = 200, body = Paged<OrganizationWithRole>)))]
async fn list_orgs(
    State(state): State<AppState>,
    user: AuthUser,
    q: PageParams,
) -> ApiResult<Json<Paged<OrganizationWithRole>>> {
    let page = q.page()?;
    let rows = seo_db::orgs::list_for_user(&state.pool, user.user_id, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |o| o.id).into()))
}

#[derive(Deserialize, ToSchema)]
pub struct CreateOrg {
    pub name: String,
    /// 2-63 chars of a-z, 0-9 and '-'.
    pub slug: String,
}

/// Create an organization (platform administrators only). The creator becomes its owner.
#[utoipa::path(post, path = "/api/v1/orgs", tag = "organizations", security(("session" = [])),
    request_body = CreateOrg,
    responses((status = 201, body = Organization), (status = 403), (status = 409), (status = 422)))]
async fn create_org(
    State(state): State<AppState>,
    user: AuthUser,
    ReqId(rid): ReqId,
    Json(req): Json<CreateOrg>,
) -> ApiResult<(StatusCode, Json<Organization>)> {
    if !user.is_platform_admin {
        return Err(ApiError::Forbidden(
            "only platform administrators can create organizations".into(),
        ));
    }
    let mut v = Validator::default();
    let name = v.check(validate::name("name", &req.name, 200));
    let slug = v.check(validate::slug("slug", &req.slug));
    v.finish()?;
    let (name, slug) = (name.unwrap_or_default(), slug.unwrap_or_default());

    let mut tx = state.pool.begin().await.map_err(ApiError::internal)?;
    let org = seo_db::orgs::create_organization(&mut tx, &name, &slug).await?;
    seo_db::orgs::upsert_membership(&mut tx, org.id, user.user_id, "owner").await?;
    let mut ttx = TenantTx::from_tx(tx, org.id).await?;
    audit(
        ttx.conn(),
        Some(org.id),
        Actor::User(user.user_id),
        "organization.created",
        Some("organization"),
        Some(org.id),
        json!({ "slug": slug }),
        &rid,
    )
    .await?;
    ttx.commit().await?;
    Ok((StatusCode::CREATED, Json(org)))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}", tag = "organizations", security(("session" = [])),
    params(("org_id" = Uuid, Path)),
    responses((status = 200, body = Organization), (status = 404)))]
async fn get_org(State(state): State<AppState>, Org(access): Org) -> ApiResult<Json<Organization>> {
    access.require(Permission::OrgRead)?;
    seo_db::orgs::get_organization(&state.pool, access.org_id)
        .await?
        .map(Json)
        .ok_or(ApiError::NotFound)
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateOrg {
    pub name: Option<String>,
    /// Opt in to anonymised cross-project learning (off by default).
    pub shared_learning_enabled: Option<bool>,
    /// Organization-wide emergency stop: agents must not execute changes while set.
    pub emergency_stop: Option<bool>,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}", tag = "organizations", security(("session" = [])),
    params(("org_id" = Uuid, Path)), request_body = UpdateOrg,
    responses((status = 200, body = Organization), (status = 403), (status = 404)))]
async fn update_org(
    State(state): State<AppState>,
    Org(access): Org,
    ReqId(rid): ReqId,
    Json(req): Json<UpdateOrg>,
) -> ApiResult<Json<Organization>> {
    access.require(Permission::OrgManage)?;
    let mut v = Validator::default();
    let name = match &req.name {
        Some(n) => v.check(validate::name("name", n, 200)),
        None => None,
    };
    v.finish()?;
    let org = seo_db::orgs::update_organization(
        &state.pool,
        access.org_id,
        name.as_deref(),
        req.shared_learning_enabled,
        req.emergency_stop,
    )
    .await?;
    let mut tx = TenantTx::begin(&state.pool, access.org_id).await?;
    audit(
        tx.conn(),
        Some(access.org_id),
        Actor::User(access.user_id),
        "organization.updated",
        Some("organization"),
        Some(access.org_id),
        json!({ "name_changed": name.is_some(), "shared_learning_enabled": req.shared_learning_enabled, "emergency_stop": req.emergency_stop }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(org))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/members", tag = "organizations", security(("session" = [])),
    params(("org_id" = Uuid, Path), crate::extract::PageQuery),
    responses((status = 200, body = Paged<Member>)))]
async fn list_members(
    State(state): State<AppState>,
    Org(access): Org,
    q: PageParams,
) -> ApiResult<Json<Paged<Member>>> {
    access.require(Permission::MembersRead)?;
    let page = q.page()?;
    let rows = seo_db::orgs::list_members(&state.pool, access.org_id, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |m| m.user_id).into()))
}

#[derive(Deserialize, ToSchema)]
pub struct UpsertMember {
    /// Email of an existing user account.
    pub email: String,
    /// `owner`, `admin`, `editor` or `viewer`.
    pub role: String,
}

/// Add a member or change their role. You can only grant roles up to your own,
/// and only owners can change another owner.
#[utoipa::path(put, path = "/api/v1/orgs/{org_id}/members", tag = "organizations", security(("session" = [])),
    params(("org_id" = Uuid, Path)), request_body = UpsertMember,
    responses((status = 204), (status = 403), (status = 404), (status = 422)))]
async fn upsert_member(
    State(state): State<AppState>,
    Org(access): Org,
    ReqId(rid): ReqId,
    Json(req): Json<UpsertMember>,
) -> ApiResult<StatusCode> {
    access.require(Permission::MembersManage)?;
    let mut v = Validator::default();
    let email = normalized_email(&mut v, &req.email);
    let target_rank = seo_db::orgs::role_rank(&state.pool, &req.role).await?;
    if target_rank.is_none() {
        v.fail("role", "must be one of owner, admin, editor, viewer");
    }
    v.finish()?;
    let (email, target_rank) = (email.unwrap_or_default(), target_rank.unwrap_or(i32::MAX));
    if !access.can_assign_rank(target_rank) {
        return Err(ApiError::Forbidden(
            "you cannot grant a role above your own".into(),
        ));
    }
    let user_id = seo_db::users::user_id_by_email(&state.pool, &email)
        .await?
        .ok_or_else(|| {
            ApiError::Validation(vec![crate::error::FieldError {
                field: "email".into(),
                message: "no user with this email".into(),
            }])
        })?;
    if let Some(existing) =
        seo_db::orgs::membership_grant(&state.pool, user_id, access.org_id).await?
    {
        if existing.rank > access.rank {
            return Err(ApiError::Forbidden(
                "you cannot change a member ranked above you".into(),
            ));
        }
        if existing.rank >= OWNER_RANK
            && target_rank < OWNER_RANK
            && seo_db::orgs::count_owners(&state.pool, access.org_id).await? <= 1
        {
            return Err(ApiError::Conflict(
                "an organization must keep at least one owner".into(),
            ));
        }
    }
    let mut tx = TenantTx::begin(&state.pool, access.org_id).await?;
    seo_db::orgs::upsert_membership(tx.conn(), access.org_id, user_id, &req.role).await?;
    audit(
        tx.conn(),
        Some(access.org_id),
        Actor::User(access.user_id),
        "member.upserted",
        Some("user"),
        Some(user_id),
        json!({ "role": req.role }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/members/{user_id}", tag = "organizations", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("user_id" = Uuid, Path)),
    responses((status = 204), (status = 403), (status = 404), (status = 409)))]
async fn remove_member(
    State(state): State<AppState>,
    Org(access): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, user_id)) = path;
    access.require(Permission::MembersManage)?;
    let existing = seo_db::orgs::membership_grant(&state.pool, user_id, access.org_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if existing.rank > access.rank {
        return Err(ApiError::Forbidden(
            "you cannot remove a member ranked above you".into(),
        ));
    }
    if existing.rank >= OWNER_RANK
        && seo_db::orgs::count_owners(&state.pool, access.org_id).await? <= 1
    {
        return Err(ApiError::Conflict(
            "an organization must keep at least one owner".into(),
        ));
    }
    seo_db::orgs::remove_membership(&state.pool, access.org_id, user_id).await?;
    let mut tx = TenantTx::begin(&state.pool, access.org_id).await?;
    audit(
        tx.conn(),
        Some(access.org_id),
        Actor::User(access.user_id),
        "member.removed",
        Some("user"),
        Some(user_id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize, ToSchema)]
pub struct CreateUser {
    pub email: String,
    pub display_name: String,
    /// At least 12 characters.
    pub password: String,
}

/// Create a user account (platform administrators only). Add the user to
/// organizations with the members endpoint.
#[utoipa::path(post, path = "/api/v1/admin/users", tag = "admin", security(("session" = [])),
    request_body = CreateUser,
    responses((status = 201, body = User), (status = 403), (status = 409), (status = 422)))]
async fn create_user(
    State(state): State<AppState>,
    user: AuthUser,
    ReqId(rid): ReqId,
    Json(req): Json<CreateUser>,
) -> ApiResult<(StatusCode, Json<User>)> {
    if !user.is_platform_admin {
        return Err(ApiError::Forbidden(
            "only platform administrators can create users".into(),
        ));
    }
    let mut v = Validator::default();
    let email = normalized_email(&mut v, &req.email);
    let display_name = v.check(validate::name("display_name", &req.display_name, 200));
    check_password(&mut v, &req.password);
    v.finish()?;
    let password = Secret::new(req.password);
    let hash = tokio::task::spawn_blocking(move || seo_security::hash_password(&password))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    let mut conn = state.pool.acquire().await.map_err(ApiError::internal)?;
    let created = seo_db::users::create_user(
        &mut conn,
        &email.unwrap_or_default(),
        &display_name.unwrap_or_default(),
        &hash,
        false,
    )
    .await?;
    audit(
        &mut conn,
        None,
        Actor::User(user.user_id),
        "user.created",
        Some("user"),
        Some(created.id),
        json!({}),
        &rid,
    )
    .await?;
    Ok((StatusCode::CREATED, Json(created)))
}

#[derive(Deserialize, ToSchema)]
pub struct EmergencyStop {
    pub active: bool,
}

/// Global emergency stop across every organization (platform administrators only).
#[utoipa::path(put, path = "/api/v1/admin/emergency-stop", tag = "admin", security(("session" = [])),
    request_body = EmergencyStop, responses((status = 204), (status = 403)))]
async fn set_emergency_stop(
    State(state): State<AppState>,
    user: AuthUser,
    ReqId(rid): ReqId,
    Json(req): Json<EmergencyStop>,
) -> ApiResult<StatusCode> {
    if !user.is_platform_admin {
        return Err(ApiError::Forbidden(
            "only platform administrators can change the global emergency stop".into(),
        ));
    }
    seo_db::orgs::set_global_emergency_stop(&state.pool, req.active).await?;
    let mut conn = state.pool.acquire().await.map_err(ApiError::internal)?;
    audit(
        &mut conn,
        None,
        Actor::User(user.user_id),
        "system.emergency_stop",
        None,
        None,
        json!({ "active": req.active }),
        &rid,
    )
    .await?;
    tracing::warn!(active = req.active, "global emergency stop changed");
    Ok(StatusCode::NO_CONTENT)
}
