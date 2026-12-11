//! Users and sessions (global tables, see ADR 0003).

use chrono::{DateTime, Utc};
use serde::Serialize;
use sqlx::{FromRow, PgConnection, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::DbResult;

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct User {
    pub id: Uuid,
    pub email: String,
    pub display_name: String,
    pub is_platform_admin: bool,
    pub created_at: DateTime<Utc>,
}

/// Includes the password hash; never serialised.
#[derive(FromRow)]
pub struct UserCredentials {
    pub id: Uuid,
    pub password_hash: String,
    pub disabled: bool,
}

pub async fn create_user(
    conn: &mut PgConnection,
    email: &str,
    display_name: &str,
    password_hash: &str,
    is_platform_admin: bool,
) -> DbResult<User> {
    Ok(sqlx::query_as(
        "INSERT INTO users (id, email, display_name, password_hash, is_platform_admin)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, email::text AS email, display_name, is_platform_admin, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(email)
    .bind(display_name)
    .bind(password_hash)
    .bind(is_platform_admin)
    .fetch_one(conn)
    .await?)
}

pub async fn credentials_by_email(pool: &PgPool, email: &str) -> DbResult<Option<UserCredentials>> {
    Ok(sqlx::query_as(
        "SELECT id, password_hash, disabled_at IS NOT NULL AS disabled FROM users WHERE email = $1",
    )
    .bind(email)
    .fetch_optional(pool)
    .await?)
}

pub async fn get_user(pool: &PgPool, id: Uuid) -> DbResult<Option<User>> {
    Ok(sqlx::query_as(
        "SELECT id, email::text AS email, display_name, is_platform_admin, created_at
         FROM users WHERE id = $1",
    )
    .bind(id)
    .fetch_optional(pool)
    .await?)
}

pub async fn user_id_by_email(pool: &PgPool, email: &str) -> DbResult<Option<Uuid>> {
    Ok(sqlx::query_scalar("SELECT id FROM users WHERE email = $1")
        .bind(email)
        .fetch_optional(pool)
        .await?)
}

pub async fn record_login(pool: &PgPool, user_id: Uuid) -> DbResult<()> {
    sqlx::query("UPDATE users SET last_login_at = now() WHERE id = $1")
        .bind(user_id)
        .execute(pool)
        .await?;
    Ok(())
}

pub async fn create_session(
    pool: &PgPool,
    user_id: Uuid,
    token_hash: &[u8],
    expires_at: DateTime<Utc>,
) -> DbResult<Uuid> {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO user_sessions (id, user_id, token_hash, expires_at) VALUES ($1, $2, $3, $4)",
    )
    .bind(id)
    .bind(user_id)
    .bind(token_hash)
    .bind(expires_at)
    .execute(pool)
    .await?;
    Ok(id)
}

#[derive(Debug, Clone, FromRow)]
pub struct SessionUser {
    pub session_id: Uuid,
    pub user_id: Uuid,
    pub is_platform_admin: bool,
}

/// Resolve a session token hash to its user if the session is unrevoked,
/// unexpired, not idle beyond `idle_secs`, and the user is enabled. Touches
/// `last_used_at` (at most once a minute to limit write load).
pub async fn session_user(
    pool: &PgPool,
    token_hash: &[u8],
    idle_secs: i64,
) -> DbResult<Option<SessionUser>> {
    let row: Option<SessionUser> = sqlx::query_as(
        "SELECT s.id AS session_id, u.id AS user_id, u.is_platform_admin
         FROM user_sessions s JOIN users u ON u.id = s.user_id
         WHERE s.token_hash = $1
           AND s.revoked_at IS NULL
           AND s.expires_at > now()
           AND s.last_used_at > now() - make_interval(secs => $2)
           AND u.disabled_at IS NULL",
    )
    .bind(token_hash)
    .bind(idle_secs as f64)
    .fetch_optional(pool)
    .await?;
    if let Some(s) = &row {
        sqlx::query(
            "UPDATE user_sessions SET last_used_at = now()
             WHERE id = $1 AND last_used_at < now() - interval '60 seconds'",
        )
        .bind(s.session_id)
        .execute(pool)
        .await?;
    }
    Ok(row)
}

pub async fn revoke_session(pool: &PgPool, session_id: Uuid) -> DbResult<()> {
    sqlx::query("UPDATE user_sessions SET revoked_at = now() WHERE id = $1 AND revoked_at IS NULL")
        .bind(session_id)
        .execute(pool)
        .await?;
    Ok(())
}

/// Delete sessions that expired or were revoked more than a day ago.
pub async fn prune_sessions(conn: &mut PgConnection) -> DbResult<u64> {
    Ok(sqlx::query(
        "DELETE FROM user_sessions
         WHERE expires_at < now() - interval '1 day'
            OR revoked_at < now() - interval '1 day'",
    )
    .execute(conn)
    .await?
    .rows_affected())
}
