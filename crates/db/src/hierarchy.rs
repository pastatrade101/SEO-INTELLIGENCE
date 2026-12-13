//! Tenant hierarchy: workspaces → clients → projects → websites → domains /
//! environments. All functions take a [`TenantTx`], so RLS applies.

use chrono::{DateTime, Utc};
use seo_core::PageRequest;
use serde::Serialize;
use serde_json::Value;
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbError, DbResult, TenantTx};

// ---------------------------------------------------------------- workspaces

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Workspace {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

pub async fn create_workspace(tx: &mut TenantTx, name: &str) -> DbResult<Workspace> {
    let org = tx.org_id();
    Ok(sqlx::query_as(
        "INSERT INTO workspaces (id, organization_id, name) VALUES ($1, $2, $3)
         RETURNING id, organization_id, name, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(name)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn list_workspaces(tx: &mut TenantTx, page: &PageRequest) -> DbResult<Vec<Workspace>> {
    Ok(sqlx::query_as(
        "SELECT id, organization_id, name, created_at FROM workspaces
         WHERE id > $1 ORDER BY id LIMIT $2",
    )
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

// ------------------------------------------------------------------- clients

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Client {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
}

pub async fn create_client(tx: &mut TenantTx, workspace_id: Uuid, name: &str) -> DbResult<Client> {
    let org = tx.org_id();
    Ok(sqlx::query_as(
        "INSERT INTO clients (id, organization_id, workspace_id, name) VALUES ($1, $2, $3, $4)
         RETURNING id, organization_id, workspace_id, name, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(workspace_id)
    .bind(name)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn list_clients(
    tx: &mut TenantTx,
    workspace_id: Option<Uuid>,
    page: &PageRequest,
) -> DbResult<Vec<Client>> {
    Ok(sqlx::query_as(
        "SELECT id, organization_id, workspace_id, name, created_at FROM clients
         WHERE id > $1 AND ($2::uuid IS NULL OR workspace_id = $2)
         ORDER BY id LIMIT $3",
    )
    .bind(page.after_id())
    .bind(workspace_id)
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

// ------------------------------------------------------------------ projects

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Project {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub workspace_id: Uuid,
    pub client_id: Option<Uuid>,
    pub name: String,
    pub description: String,
    pub emergency_stop: bool,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const PROJECT_COLS: &str =
    "id, organization_id, workspace_id, client_id, name, description, emergency_stop, archived_at, created_at, updated_at";

pub async fn create_project(
    tx: &mut TenantTx,
    workspace_id: Uuid,
    client_id: Option<Uuid>,
    name: &str,
    description: &str,
) -> DbResult<Project> {
    let org = tx.org_id();
    Ok(sqlx::query_as(&format!(
        "INSERT INTO projects (id, organization_id, workspace_id, client_id, name, description)
         VALUES ($1, $2, $3, $4, $5, $6) RETURNING {PROJECT_COLS}"
    ))
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(workspace_id)
    .bind(client_id)
    .bind(name)
    .bind(description)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn get_project(tx: &mut TenantTx, id: Uuid) -> DbResult<Project> {
    sqlx::query_as(&format!(
        "SELECT {PROJECT_COLS} FROM projects WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(tx.conn())
    .await?
    .ok_or(DbError::NotFound)
}

pub struct ProjectFilter {
    pub workspace_id: Option<Uuid>,
    pub include_archived: bool,
}

pub async fn list_projects(
    tx: &mut TenantTx,
    f: &ProjectFilter,
    page: &PageRequest,
) -> DbResult<Vec<Project>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {PROJECT_COLS} FROM projects
         WHERE id > $1 AND ($2::uuid IS NULL OR workspace_id = $2) AND ($3 OR archived_at IS NULL)
         ORDER BY id LIMIT $4"
    ))
    .bind(page.after_id())
    .bind(f.workspace_id)
    .bind(f.include_archived)
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Default)]
pub struct ProjectUpdate<'a> {
    pub name: Option<&'a str>,
    pub description: Option<&'a str>,
    pub emergency_stop: Option<bool>,
    pub archived: Option<bool>,
}

pub async fn update_project(
    tx: &mut TenantTx,
    id: Uuid,
    u: &ProjectUpdate<'_>,
) -> DbResult<Project> {
    sqlx::query_as(&format!(
        "UPDATE projects SET
            name = coalesce($2, name),
            description = coalesce($3, description),
            emergency_stop = coalesce($4, emergency_stop),
            archived_at = CASE WHEN $5::boolean IS NULL THEN archived_at
                               WHEN $5 THEN coalesce(archived_at, now()) ELSE NULL END
         WHERE id = $1 RETURNING {PROJECT_COLS}"
    ))
    .bind(id)
    .bind(u.name)
    .bind(u.description)
    .bind(u.emergency_stop)
    .bind(u.archived)
    .fetch_optional(tx.conn())
    .await?
    .ok_or(DbError::NotFound)
}

// ------------------------------------------------------------------ websites

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Website {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub project_id: Uuid,
    pub name: String,
    pub primary_domain: String,
    pub industry: String,
    pub target_countries: Vec<String>,
    pub target_languages: Vec<String>,
    #[schema(value_type = Object)]
    pub business_objectives: Value,
    #[schema(value_type = Object)]
    pub target_audiences: Value,
    #[schema(value_type = Object)]
    pub conversion_objectives: Value,
    #[schema(value_type = Object)]
    pub crawl_config: Value,
    #[schema(value_type = Object)]
    pub notification_preferences: Value,
    pub optimization_level: String,
    pub archived_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

const WEBSITE_COLS: &str =
    "id, organization_id, project_id, name, primary_domain, industry, target_countries,
    target_languages, business_objectives, target_audiences, conversion_objectives, crawl_config,
    notification_preferences, optimization_level, archived_at, created_at, updated_at";

pub struct NewWebsite {
    pub project_id: Uuid,
    pub name: String,
    pub primary_domain: String,
    pub industry: String,
    pub target_countries: Vec<String>,
    pub target_languages: Vec<String>,
    pub business_objectives: Value,
    pub target_audiences: Value,
    pub conversion_objectives: Value,
    pub crawl_config: Value,
    pub notification_preferences: Value,
}

/// Creates the website and its primary domain row. `optimization_level` is
/// not accepted here: new websites are always monitor-only (section 18).
pub async fn create_website(tx: &mut TenantTx, w: &NewWebsite) -> DbResult<Website> {
    let org = tx.org_id();
    let site: Website = sqlx::query_as(&format!(
        "INSERT INTO websites (id, organization_id, project_id, name, primary_domain, industry,
            target_countries, target_languages, business_objectives, target_audiences,
            conversion_objectives, crawl_config, notification_preferences)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
         RETURNING {WEBSITE_COLS}"
    ))
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(w.project_id)
    .bind(&w.name)
    .bind(&w.primary_domain)
    .bind(&w.industry)
    .bind(&w.target_countries)
    .bind(&w.target_languages)
    .bind(&w.business_objectives)
    .bind(&w.target_audiences)
    .bind(&w.conversion_objectives)
    .bind(&w.crawl_config)
    .bind(&w.notification_preferences)
    .fetch_one(tx.conn())
    .await?;
    add_domain(tx, site.id, &site.primary_domain, "primary").await?;
    Ok(site)
}

pub async fn get_website(tx: &mut TenantTx, id: Uuid) -> DbResult<Website> {
    sqlx::query_as(&format!(
        "SELECT {WEBSITE_COLS} FROM websites WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(tx.conn())
    .await?
    .ok_or(DbError::NotFound)
}

/// Deletes a website and everything stored for it (crawls, pages, snapshots,
/// findings, monitors, Search Console data) through the cascading foreign
/// keys. Refused with [`DbError::Conflict`] while a crawl is queued, running,
/// paused or still being analysed (fetching done in the last hour, analysis
/// not stored yet), so a worker never writes into a deleted website. The row
/// lock makes a crawl that starts at the same moment wait, then fail.
pub async fn delete_website(tx: &mut TenantTx, id: Uuid) -> DbResult<()> {
    sqlx::query("SELECT id FROM websites WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(tx.conn())
        .await?
        .ok_or(DbError::NotFound)?;
    let active: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM crawls WHERE website_id = $1 AND (
             status IN ('queued', 'running', 'paused')
             OR (status = 'completed' AND analysis IS NULL AND finished_at > now() - interval '1 hour')))",
    )
    .bind(id)
    .fetch_one(tx.conn())
    .await?;
    if active {
        return Err(DbError::Conflict("website_has_active_crawl".into()));
    }
    sqlx::query("DELETE FROM websites WHERE id = $1")
        .bind(id)
        .execute(tx.conn())
        .await?;
    Ok(())
}

pub struct WebsiteFilter {
    pub project_id: Option<Uuid>,
    pub industry: Option<String>,
    /// Case-insensitive substring match on name or primary domain.
    pub search: Option<String>,
    pub include_archived: bool,
}

pub(crate) fn like_pattern(s: &str) -> String {
    let escaped = s
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_");
    format!("%{escaped}%")
}

pub async fn list_websites(
    tx: &mut TenantTx,
    f: &WebsiteFilter,
    page: &PageRequest,
) -> DbResult<Vec<Website>> {
    let pattern = f.search.as_deref().map(like_pattern);
    Ok(sqlx::query_as(&format!(
        "SELECT {WEBSITE_COLS} FROM websites
         WHERE id > $1
           AND ($2::uuid IS NULL OR project_id = $2)
           AND ($3::text IS NULL OR industry = $3)
           AND ($4::text IS NULL OR name ILIKE $4 OR primary_domain ILIKE $4)
           AND ($5 OR archived_at IS NULL)
         ORDER BY id LIMIT $6"
    ))
    .bind(page.after_id())
    .bind(f.project_id)
    .bind(&f.industry)
    .bind(pattern)
    .bind(f.include_archived)
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Default)]
pub struct WebsiteUpdate {
    pub name: Option<String>,
    pub industry: Option<String>,
    pub target_countries: Option<Vec<String>>,
    pub target_languages: Option<Vec<String>>,
    pub business_objectives: Option<Value>,
    pub target_audiences: Option<Value>,
    pub conversion_objectives: Option<Value>,
    pub crawl_config: Option<Value>,
    pub notification_preferences: Option<Value>,
    pub optimization_level: Option<String>,
    pub archived: Option<bool>,
}

pub async fn update_website(tx: &mut TenantTx, id: Uuid, u: &WebsiteUpdate) -> DbResult<Website> {
    sqlx::query_as(&format!(
        "UPDATE websites SET
            name = coalesce($2, name),
            industry = coalesce($3, industry),
            target_countries = coalesce($4, target_countries),
            target_languages = coalesce($5, target_languages),
            business_objectives = coalesce($6, business_objectives),
            target_audiences = coalesce($7, target_audiences),
            conversion_objectives = coalesce($8, conversion_objectives),
            crawl_config = coalesce($9, crawl_config),
            notification_preferences = coalesce($10, notification_preferences),
            optimization_level = coalesce($11, optimization_level),
            archived_at = CASE WHEN $12::boolean IS NULL THEN archived_at
                               WHEN $12 THEN coalesce(archived_at, now()) ELSE NULL END
         WHERE id = $1 RETURNING {WEBSITE_COLS}"
    ))
    .bind(id)
    .bind(&u.name)
    .bind(&u.industry)
    .bind(&u.target_countries)
    .bind(&u.target_languages)
    .bind(&u.business_objectives)
    .bind(&u.target_audiences)
    .bind(&u.conversion_objectives)
    .bind(&u.crawl_config)
    .bind(&u.notification_preferences)
    .bind(&u.optimization_level)
    .bind(u.archived)
    .fetch_optional(tx.conn())
    .await?
    .ok_or(DbError::NotFound)
}

// ------------------------------------------------------------------- domains

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct WebsiteDomain {
    pub id: Uuid,
    pub website_id: Uuid,
    pub hostname: String,
    pub kind: String,
    pub created_at: DateTime<Utc>,
}

pub async fn add_domain(
    tx: &mut TenantTx,
    website_id: Uuid,
    hostname: &str,
    kind: &str,
) -> DbResult<WebsiteDomain> {
    let org = tx.org_id();
    Ok(sqlx::query_as(
        "INSERT INTO website_domains (id, organization_id, website_id, hostname, kind)
         VALUES ($1, $2, $3, $4, $5)
         RETURNING id, website_id, hostname, kind, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(website_id)
    .bind(hostname)
    .bind(kind)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn list_domains(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Vec<WebsiteDomain>> {
    Ok(sqlx::query_as(
        "SELECT id, website_id, hostname, kind, created_at FROM website_domains
         WHERE website_id = $1 ORDER BY id",
    )
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?)
}

/// The primary domain cannot be removed (it would orphan the website's identity).
pub async fn remove_domain(tx: &mut TenantTx, website_id: Uuid, domain_id: Uuid) -> DbResult<()> {
    let n = sqlx::query(
        "DELETE FROM website_domains WHERE id = $1 AND website_id = $2 AND kind <> 'primary'",
    )
    .bind(domain_id)
    .bind(website_id)
    .execute(tx.conn())
    .await?
    .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

// -------------------------------------------------------------- environments

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Environment {
    pub id: Uuid,
    pub website_id: Uuid,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    pub created_at: DateTime<Utc>,
}

pub async fn create_environment(
    tx: &mut TenantTx,
    website_id: Uuid,
    name: &str,
    kind: &str,
    base_url: &str,
) -> DbResult<Environment> {
    let org = tx.org_id();
    Ok(sqlx::query_as(
        "INSERT INTO environments (id, organization_id, website_id, name, kind, base_url)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id, website_id, name, kind, base_url, created_at",
    )
    .bind(Uuid::now_v7())
    .bind(org)
    .bind(website_id)
    .bind(name)
    .bind(kind)
    .bind(base_url)
    .fetch_one(tx.conn())
    .await?)
}

pub async fn list_environments(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Vec<Environment>> {
    Ok(sqlx::query_as(
        "SELECT id, website_id, name, kind, base_url, created_at FROM environments
         WHERE website_id = $1 ORDER BY id",
    )
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn delete_environment(tx: &mut TenantTx, website_id: Uuid, env_id: Uuid) -> DbResult<()> {
    let n = sqlx::query("DELETE FROM environments WHERE id = $1 AND website_id = $2")
        .bind(env_id)
        .bind(website_id)
        .execute(tx.conn())
        .await?
        .rows_affected();
    if n == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}
