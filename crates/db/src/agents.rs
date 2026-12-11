//! Connected agents, enrollment tokens, credentials and replay nonces.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection, PgPool};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};
use seo_core::PageRequest;

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Agent {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub website_id: Uuid,
    pub name: String,
    pub agent_version: String,
    pub runtime: String,
    pub protocol_version: String,
    pub status: String,
    pub health: String,
    /// `connected`, `disconnected` (no heartbeat within 3 intervals) or `never_seen`.
    pub connection: String,
    pub last_seen_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct AgentCapabilityRow {
    pub name: String,
    pub version: String,
    pub risk: String,
    pub declared_at: DateTime<Utc>,
}

fn agent_select(disconnect_after_secs: i64) -> String {
    format!(
        "SELECT id, organization_id, website_id, name, agent_version, runtime, protocol_version,
                status, health,
                CASE WHEN last_seen_at IS NULL THEN 'never_seen'
                     WHEN last_seen_at > now() - interval '{disconnect_after_secs} seconds' THEN 'connected'
                     ELSE 'disconnected' END AS connection,
                last_seen_at, created_at
         FROM agents"
    )
}

/// Agents are shown as disconnected after three missed heartbeats.
pub const DISCONNECT_AFTER_SECS: i64 = 3 * 60;

// ------------------------------------------------------------ enrollment

pub async fn create_enrollment_token(
    tx: &mut TenantTx,
    website_id: Uuid,
    name: &str,
    token_hash: &[u8],
    expires_at: DateTime<Utc>,
    created_by: Uuid,
) -> DbResult<Uuid> {
    // Verify the website is visible in this tenant first: the token table has
    // no RLS, so this check is what stops cross-tenant website ids.
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM websites WHERE id = $1)")
        .bind(website_id)
        .fetch_one(tx.conn())
        .await?;
    if !exists {
        return Err(DbError::NotFound);
    }
    let id = Uuid::now_v7();
    let org = tx.org_id();
    sqlx::query(
        "INSERT INTO agent_enrollment_tokens (id, organization_id, website_id, name, token_hash, expires_at, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(org)
    .bind(website_id)
    .bind(name)
    .bind(token_hash)
    .bind(expires_at)
    .bind(created_by)
    .execute(tx.conn())
    .await?;
    Ok(id)
}

#[derive(Debug, FromRow)]
pub struct ConsumedEnrollment {
    pub organization_id: Uuid,
    pub website_id: Uuid,
}

/// Atomically mark a token used. Returns None if unknown, used or expired.
pub async fn consume_enrollment_token(
    conn: &mut PgConnection,
    token_hash: &[u8],
) -> DbResult<Option<ConsumedEnrollment>> {
    Ok(sqlx::query_as(
        "UPDATE agent_enrollment_tokens SET used_at = now()
         WHERE token_hash = $1 AND used_at IS NULL AND expires_at > now()
         RETURNING organization_id, website_id",
    )
    .bind(token_hash)
    .fetch_optional(conn)
    .await?)
}

pub struct NewAgent<'a> {
    pub website_id: Uuid,
    pub name: &'a str,
    pub agent_version: &'a str,
    pub runtime: &'a str,
    pub protocol_version: &'a str,
}

pub async fn create_agent(tx: &mut TenantTx, a: &NewAgent<'_>) -> DbResult<Uuid> {
    let id = Uuid::now_v7();
    let org = tx.org_id();
    sqlx::query(
        "INSERT INTO agents (id, organization_id, website_id, name, agent_version, runtime, protocol_version)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(org)
    .bind(a.website_id)
    .bind(a.name)
    .bind(a.agent_version)
    .bind(a.runtime)
    .bind(a.protocol_version)
    .execute(tx.conn())
    .await?;
    Ok(id)
}

// ------------------------------------------------------------ credentials

pub struct NewCredential<'a> {
    pub key_id: &'a str,
    pub agent_id: Uuid,
    pub secret_ciphertext: &'a [u8],
    pub encryption_key_id: &'a str,
}

pub async fn insert_credential(tx: &mut TenantTx, c: &NewCredential<'_>) -> DbResult<()> {
    let org = tx.org_id();
    sqlx::query(
        "INSERT INTO agent_credentials (id, key_id, agent_id, organization_id, secret_ciphertext, encryption_key_id)
         VALUES ($1, $2, $3, $4, $5, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(c.key_id)
    .bind(c.agent_id)
    .bind(org)
    .bind(c.secret_ciphertext)
    .bind(c.encryption_key_id)
    .execute(tx.conn())
    .await?;
    Ok(())
}

#[derive(Debug, FromRow)]
pub struct ActiveCredential {
    pub id: Uuid,
    pub key_id: String,
    pub agent_id: Uuid,
    pub organization_id: Uuid,
    pub secret_ciphertext: Vec<u8>,
    pub encryption_key_id: String,
}

/// Look up an unrevoked, unexpired credential by its public key id.
pub async fn active_credential(pool: &PgPool, key_id: &str) -> DbResult<Option<ActiveCredential>> {
    Ok(sqlx::query_as(
        "SELECT id, key_id, agent_id, organization_id, secret_ciphertext, encryption_key_id
         FROM agent_credentials
         WHERE key_id = $1 AND revoked_at IS NULL AND (expires_at IS NULL OR expires_at > now())",
    )
    .bind(key_id)
    .fetch_optional(pool)
    .await?)
}

/// Give a credential a deadline (used for the rotation overlap window).
/// An earlier existing deadline is kept.
pub async fn expire_credential(
    tx: &mut TenantTx,
    credential_id: Uuid,
    at: DateTime<Utc>,
) -> DbResult<DateTime<Utc>> {
    let org = tx.org_id();
    Ok(sqlx::query_scalar(
        "UPDATE agent_credentials SET expires_at = least(coalesce(expires_at, $3), $3)
         WHERE id = $1 AND organization_id = $2 RETURNING expires_at",
    )
    .bind(credential_id)
    .bind(org)
    .bind(at)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn revoke_agent_credentials(tx: &mut TenantTx, agent_id: Uuid) -> DbResult<u64> {
    let org = tx.org_id();
    Ok(sqlx::query(
        "UPDATE agent_credentials SET revoked_at = now()
         WHERE agent_id = $1 AND organization_id = $2 AND revoked_at IS NULL",
    )
    .bind(agent_id)
    .bind(org)
    .execute(tx.conn())
    .await?
    .rows_affected())
}

/// Record a nonce. Returns false if it was already used (replay).
pub async fn record_nonce(pool: &PgPool, key_id: &str, nonce: &str) -> DbResult<bool> {
    Ok(sqlx::query(
        "INSERT INTO agent_nonces (key_id, nonce) VALUES ($1, $2) ON CONFLICT DO NOTHING",
    )
    .bind(key_id)
    .bind(nonce)
    .execute(pool)
    .await?
    .rows_affected()
        == 1)
}

pub async fn prune_nonces(conn: &mut PgConnection, older_than_secs: i64) -> DbResult<u64> {
    Ok(
        sqlx::query("DELETE FROM agent_nonces WHERE seen_at < now() - make_interval(secs => $1)")
            .bind(older_than_secs as f64)
            .execute(conn)
            .await?
            .rows_affected(),
    )
}

// ----------------------------------------------------------- agent records

/// Active agent context for an authenticated request.
#[derive(Debug, Clone, FromRow)]
pub struct AgentIdentity {
    pub id: Uuid,
    pub website_id: Uuid,
    pub project_id: Uuid,
    pub status: String,
}

pub async fn agent_identity(tx: &mut TenantTx, agent_id: Uuid) -> DbResult<Option<AgentIdentity>> {
    Ok(sqlx::query_as(
        "SELECT a.id, a.website_id, w.project_id, a.status
         FROM agents a JOIN websites w ON w.id = a.website_id
         WHERE a.id = $1",
    )
    .bind(agent_id)
    .fetch_optional(tx.conn())
    .await?)
}

pub async fn record_heartbeat(
    tx: &mut TenantTx,
    agent_id: Uuid,
    agent_version: &str,
    health: &str,
    details: Option<&Value>,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE agents SET last_seen_at = now(), agent_version = $2, health = $3, last_heartbeat = $4
         WHERE id = $1",
    )
    .bind(agent_id)
    .bind(agent_version)
    .bind(health)
    .bind(details)
    .execute(tx.conn())
    .await?;
    Ok(())
}

pub struct CapabilityInput<'a> {
    pub name: &'a str,
    pub version: &'a str,
    pub risk: &'a str,
}

/// Replace the agent's declared capability set.
pub async fn replace_capabilities(
    tx: &mut TenantTx,
    agent_id: Uuid,
    caps: &[CapabilityInput<'_>],
) -> DbResult<()> {
    let org = tx.org_id();
    sqlx::query("DELETE FROM agent_capabilities WHERE agent_id = $1")
        .bind(agent_id)
        .execute(tx.conn())
        .await?;
    let names: Vec<&str> = caps.iter().map(|c| c.name).collect();
    let versions: Vec<&str> = caps.iter().map(|c| c.version).collect();
    let risks: Vec<&str> = caps.iter().map(|c| c.risk).collect();
    sqlx::query(
        "INSERT INTO agent_capabilities (agent_id, organization_id, name, version, risk)
         SELECT $1, $2, * FROM unnest($3::text[], $4::text[], $5::text[])",
    )
    .bind(agent_id)
    .bind(org)
    .bind(&names)
    .bind(&versions)
    .bind(&risks)
    .execute(tx.conn())
    .await?;
    sqlx::query("UPDATE agents SET last_seen_at = now() WHERE id = $1")
        .bind(agent_id)
        .execute(tx.conn())
        .await?;
    Ok(())
}

pub async fn list_agents(
    tx: &mut TenantTx,
    website_id: Option<Uuid>,
    page: &PageRequest,
) -> DbResult<Vec<Agent>> {
    Ok(sqlx::query_as(&format!(
        "{} WHERE id > $1 AND ($2::uuid IS NULL OR website_id = $2) ORDER BY id LIMIT $3",
        agent_select(DISCONNECT_AFTER_SECS)
    ))
    .bind(page.after_id())
    .bind(website_id)
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get_agent(tx: &mut TenantTx, id: Uuid) -> DbResult<Agent> {
    sqlx::query_as(&format!(
        "{} WHERE id = $1",
        agent_select(DISCONNECT_AFTER_SECS)
    ))
    .bind(id)
    .fetch_optional(tx.conn())
    .await?
    .ok_or(DbError::NotFound)
}

pub async fn list_capabilities(
    tx: &mut TenantTx,
    agent_id: Uuid,
) -> DbResult<Vec<AgentCapabilityRow>> {
    Ok(sqlx::query_as(
        "SELECT name, version, risk, declared_at FROM agent_capabilities WHERE agent_id = $1 ORDER BY name",
    )
    .bind(agent_id)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_agent_status(tx: &mut TenantTx, agent_id: Uuid, status: &str) -> DbResult<()> {
    let n = sqlx::query("UPDATE agents SET status = $2 WHERE id = $1")
        .bind(agent_id)
        .bind(status)
        .execute(tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}
