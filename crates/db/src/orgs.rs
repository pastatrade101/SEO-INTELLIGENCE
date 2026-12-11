//! Organizations, memberships and roles.

use chrono::{DateTime, Utc};
use seo_core::PageRequest;
use serde::Serialize;
use sqlx::{FromRow, PgConnection, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbError, DbResult};

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Organization {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub shared_learning_enabled: bool,
    pub emergency_stop: bool,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct OrganizationWithRole {
    pub id: Uuid,
    pub name: String,
    pub slug: String,
    pub role: String,
    pub created_at: DateTime<Utc>,
}

const ORG_COLS: &str = "id, name, slug, shared_learning_enabled, emergency_stop, created_at";

pub async fn create_organization(
    conn: &mut PgConnection,
    name: &str,
    slug: &str,
) -> DbResult<Organization> {
    Ok(sqlx::query_as(&format!(
        "INSERT INTO organizations (id, name, slug) VALUES ($1, $2, $3) RETURNING {ORG_COLS}"
    ))
    .bind(Uuid::now_v7())
    .bind(name)
    .bind(slug)
    .fetch_one(conn)
    .await?)
}

pub async fn get_organization(pool: &PgPool, id: Uuid) -> DbResult<Option<Organization>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {ORG_COLS} FROM organizations WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn update_organization(
    pool: &PgPool,
    id: Uuid,
    name: Option<&str>,
    shared_learning_enabled: Option<bool>,
    emergency_stop: Option<bool>,
) -> DbResult<Organization> {
    sqlx::query_as(&format!(
        "UPDATE organizations SET
            name = coalesce($2, name),
            shared_learning_enabled = coalesce($3, shared_learning_enabled),
            emergency_stop = coalesce($4, emergency_stop)
         WHERE id = $1 RETURNING {ORG_COLS}"
    ))
    .bind(id)
    .bind(name)
    .bind(shared_learning_enabled)
    .bind(emergency_stop)
    .fetch_optional(pool)
    .await?
    .ok_or(DbError::NotFound)
}

pub async fn list_for_user(
    pool: &PgPool,
    user_id: Uuid,
    page: &PageRequest,
) -> DbResult<Vec<OrganizationWithRole>> {
    Ok(sqlx::query_as(
        "SELECT o.id, o.name, o.slug, r.key AS role, o.created_at
         FROM memberships m
         JOIN organizations o ON o.id = m.organization_id
         JOIN roles r ON r.id = m.role_id
         WHERE m.user_id = $1 AND o.id > $2
         ORDER BY o.id LIMIT $3",
    )
    .bind(user_id)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(pool)
    .await?)
}

/// The caller's role in an organization, if any.
#[derive(Debug, Clone, FromRow)]
pub struct MembershipGrant {
    pub role_key: String,
    pub rank: i32,
    pub permissions: Vec<String>,
}

pub async fn membership_grant(
    pool: &PgPool,
    user_id: Uuid,
    org_id: Uuid,
) -> DbResult<Option<MembershipGrant>> {
    Ok(sqlx::query_as(
        "SELECT r.key AS role_key, r.rank,
                coalesce(array_agg(rp.permission) FILTER (WHERE rp.permission IS NOT NULL), '{}') AS permissions
         FROM memberships m
         JOIN roles r ON r.id = m.role_id
         LEFT JOIN role_permissions rp ON rp.role_id = r.id
         WHERE m.user_id = $1 AND m.organization_id = $2
         GROUP BY r.key, r.rank",
    )
    .bind(user_id)
    .bind(org_id)
    .fetch_optional(pool)
    .await?)
}

pub async fn role_rank(pool: &PgPool, role_key: &str) -> DbResult<Option<i32>> {
    Ok(sqlx::query_scalar("SELECT rank FROM roles WHERE key = $1")
        .bind(role_key)
        .fetch_optional(pool)
        .await?)
}

/// Insert or change a membership. Returns `InvalidReference` for an unknown role.
pub async fn upsert_membership(
    conn: &mut PgConnection,
    org_id: Uuid,
    user_id: Uuid,
    role_key: &str,
) -> DbResult<()> {
    let n = sqlx::query(
        "INSERT INTO memberships (user_id, organization_id, role_id)
         SELECT $1, $2, id FROM roles WHERE key = $3
         ON CONFLICT (user_id, organization_id) DO UPDATE SET role_id = EXCLUDED.role_id",
    )
    .bind(user_id)
    .bind(org_id)
    .bind(role_key)
    .execute(conn)
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::InvalidReference("role".into()));
    }
    Ok(())
}

pub async fn remove_membership(pool: &PgPool, org_id: Uuid, user_id: Uuid) -> DbResult<bool> {
    Ok(
        sqlx::query("DELETE FROM memberships WHERE organization_id = $1 AND user_id = $2")
            .bind(org_id)
            .bind(user_id)
            .execute(pool)
            .await?
            .rows_affected()
            > 0,
    )
}

pub async fn count_owners(pool: &PgPool, org_id: Uuid) -> DbResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM memberships m JOIN roles r ON r.id = m.role_id
         WHERE m.organization_id = $1 AND r.key = 'owner'",
    )
    .bind(org_id)
    .fetch_one(pool)
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Member {
    pub user_id: Uuid,
    pub email: String,
    pub display_name: String,
    pub role: String,
    pub joined_at: DateTime<Utc>,
}

pub async fn list_members(
    pool: &PgPool,
    org_id: Uuid,
    page: &PageRequest,
) -> DbResult<Vec<Member>> {
    Ok(sqlx::query_as(
        "SELECT u.id AS user_id, u.email::text AS email, u.display_name, r.key AS role, m.created_at AS joined_at
         FROM memberships m JOIN users u ON u.id = m.user_id JOIN roles r ON r.id = m.role_id
         WHERE m.organization_id = $1 AND u.id > $2
         ORDER BY u.id LIMIT $3",
    )
    .bind(org_id)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(pool)
    .await?)
}

/// True when the global switch, the organization's switch, or (if given) the
/// project's switch is engaged. Agents must not execute changes while true.
pub async fn emergency_stop_active(
    conn: &mut PgConnection,
    org_id: Uuid,
    project_id: Option<Uuid>,
) -> DbResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce((SELECT value = 'true'::jsonb FROM system_settings WHERE key = 'emergency_stop'), false)
             OR coalesce((SELECT emergency_stop FROM organizations WHERE id = $1), false)
             OR coalesce((SELECT emergency_stop FROM projects WHERE id = $2), false)",
    )
    .bind(org_id)
    .bind(project_id)
    .fetch_one(conn)
    .await?)
}

pub async fn set_global_emergency_stop(pool: &PgPool, active: bool) -> DbResult<()> {
    sqlx::query("UPDATE system_settings SET value = to_jsonb($1::boolean), updated_at = now() WHERE key = 'emergency_stop'")
        .bind(active)
        .execute(pool)
        .await?;
    Ok(())
}
