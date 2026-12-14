use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use seo_auth::Permission;
use seo_core::{validate, Page};
use seo_db::audit::Actor;
use seo_db::hierarchy::{
    self as h, Client, Environment, Project, Website, WebsiteDomain, Workspace,
};
use seo_db::TenantTx;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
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
        .routes(routes!(list_workspaces, create_workspace))
        .routes(routes!(list_clients, create_client))
        .routes(routes!(list_projects, create_project))
        .routes(routes!(get_project, update_project))
        .routes(routes!(list_websites, create_website))
        .routes(routes!(get_website, update_website, delete_website))
        .routes(routes!(list_domains, add_domain))
        .routes(routes!(remove_domain))
        .routes(routes!(list_environments, create_environment))
        .routes(routes!(delete_environment))
}

// -------------------------------------------------------------- workspaces

#[derive(Deserialize, ToSchema)]
pub struct CreateNamed {
    pub name: String,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/workspaces", tag = "projects", security(("session" = [])),
    params(("org_id" = Uuid, Path), PageQuery), responses((status = 200, body = Paged<Workspace>)))]
async fn list_workspaces(
    State(s): State<AppState>,
    Org(a): Org,
    q: PageParams,
) -> ApiResult<Json<Paged<Workspace>>> {
    a.require(Permission::ProjectsRead)?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = h::list_workspaces(&mut tx, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |r| r.id).into()))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/workspaces", tag = "projects", security(("session" = [])),
    params(("org_id" = Uuid, Path)), request_body = CreateNamed,
    responses((status = 201, body = Workspace), (status = 409), (status = 422)))]
async fn create_workspace(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    Json(req): Json<CreateNamed>,
) -> ApiResult<(StatusCode, Json<Workspace>)> {
    a.require(Permission::ProjectsManage)?;
    let name = validate::name("name", &req.name, 200)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let w = h::create_workspace(&mut tx, &name).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "workspace.created",
        Some("workspace"),
        Some(w.id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(w)))
}

// ----------------------------------------------------------------- clients

#[derive(Deserialize, IntoParams)]
pub struct ClientQuery {
    pub workspace_id: Option<Uuid>,
}

#[derive(Deserialize, ToSchema)]
pub struct CreateClient {
    pub workspace_id: Uuid,
    pub name: String,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/clients", tag = "projects", security(("session" = [])),
    params(("org_id" = Uuid, Path), ClientQuery, PageQuery), responses((status = 200, body = Paged<Client>)))]
async fn list_clients(
    State(s): State<AppState>,
    Org(a): Org,
    Query(f): Query<ClientQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<Client>>> {
    a.require(Permission::ProjectsRead)?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = h::list_clients(&mut tx, f.workspace_id, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |r| r.id).into()))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/clients", tag = "projects", security(("session" = [])),
    params(("org_id" = Uuid, Path)), request_body = CreateClient,
    responses((status = 201, body = Client), (status = 400), (status = 409), (status = 422)))]
async fn create_client(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    Json(req): Json<CreateClient>,
) -> ApiResult<(StatusCode, Json<Client>)> {
    a.require(Permission::ProjectsManage)?;
    let name = validate::name("name", &req.name, 200)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let c = h::create_client(&mut tx, req.workspace_id, &name).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "client.created",
        Some("client"),
        Some(c.id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(c)))
}

// ---------------------------------------------------------------- projects

#[derive(Deserialize, IntoParams)]
pub struct ProjectQuery {
    pub workspace_id: Option<Uuid>,
    #[serde(default)]
    pub include_archived: bool,
}

#[derive(Deserialize, ToSchema)]
pub struct CreateProject {
    pub workspace_id: Uuid,
    pub client_id: Option<Uuid>,
    pub name: String,
    #[serde(default)]
    pub description: String,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/projects", tag = "projects", security(("session" = [])),
    params(("org_id" = Uuid, Path), ProjectQuery, PageQuery), responses((status = 200, body = Paged<Project>)))]
async fn list_projects(
    State(s): State<AppState>,
    Org(a): Org,
    Query(f): Query<ProjectQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<Project>>> {
    a.require(Permission::ProjectsRead)?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = h::list_projects(
        &mut tx,
        &h::ProjectFilter {
            workspace_id: f.workspace_id,
            include_archived: f.include_archived,
        },
        &page,
    )
    .await?;
    Ok(Json(Page::from_rows(rows, &page, |r| r.id).into()))
}

fn description(v: &mut Validator, d: &str) -> String {
    if d.chars().count() > 4000 {
        v.fail("description", "must be at most 4000 characters");
    }
    d.trim().to_string()
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/projects", tag = "projects", security(("session" = [])),
    params(("org_id" = Uuid, Path)), request_body = CreateProject,
    responses((status = 201, body = Project), (status = 400), (status = 409), (status = 422)))]
async fn create_project(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    Json(req): Json<CreateProject>,
) -> ApiResult<(StatusCode, Json<Project>)> {
    a.require(Permission::ProjectsManage)?;
    let mut v = Validator::default();
    let name = v.check(validate::name("name", &req.name, 200));
    let desc = description(&mut v, &req.description);
    v.finish()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let p = h::create_project(
        &mut tx,
        req.workspace_id,
        req.client_id,
        &name.unwrap_or_default(),
        &desc,
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "project.created",
        Some("project"),
        Some(p.id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/projects/{project_id}", tag = "projects", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("project_id" = Uuid, Path)), responses((status = 200, body = Project), (status = 404)))]
async fn get_project(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Project>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(h::get_project(&mut tx, id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateProject {
    pub name: Option<String>,
    pub description: Option<String>,
    /// Project emergency stop: agents must not execute changes while set.
    pub emergency_stop: Option<bool>,
    pub archived: Option<bool>,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/projects/{project_id}", tag = "projects", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("project_id" = Uuid, Path)), request_body = UpdateProject,
    responses((status = 200, body = Project), (status = 404), (status = 422)))]
async fn update_project(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateProject>,
) -> ApiResult<Json<Project>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut v = Validator::default();
    let name = req
        .name
        .as_deref()
        .and_then(|n| v.check(validate::name("name", n, 200)));
    let desc = req.description.as_deref().map(|d| description(&mut v, d));
    v.finish()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let p = h::update_project(
        &mut tx,
        id,
        &h::ProjectUpdate {
            name: name.as_deref(),
            description: desc.as_deref(),
            emergency_stop: req.emergency_stop,
            archived: req.archived,
        },
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "project.updated",
        Some("project"),
        Some(id),
        json!({ "emergency_stop": req.emergency_stop, "archived": req.archived }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(p))
}

// ---------------------------------------------------------------- websites

pub const INDUSTRIES: &[&str] = &[
    "tourism",
    "education",
    "government",
    "healthcare",
    "finance",
    "ecommerce",
    "professional_services",
    "corporate",
    "nonprofit",
    "media",
    "other",
];

/// Crawl settings. Robots.txt compliance is always on and is not configurable.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CrawlConfig {
    /// 1-100000 (default 5000).
    #[serde(default = "d_max_pages")]
    pub max_pages: u32,
    /// 1-50 (default 10).
    #[serde(default = "d_max_depth")]
    pub max_depth: u32,
    /// Requests the crawler keeps in flight to the site at once, 1-16
    /// (default 4). The delay below is shared between them.
    #[serde(default = "d_concurrency")]
    pub concurrency_per_host: u32,
    /// Delay between requests to the site, ms, 0-60000 (default 500). With
    /// several parallel requests the gap between two request starts is this
    /// value divided by `concurrency_per_host` (at least 100 ms), and never
    /// shorter than a robots.txt crawl-delay.
    #[serde(default = "d_delay")]
    pub min_delay_ms: u32,
    /// Use the browser-rendering worker (more expensive; default false).
    #[serde(default)]
    pub render_javascript: bool,
    /// Query parameters to keep when normalising URLs; all others are dropped.
    #[serde(default)]
    pub keep_query_params: Vec<String>,
    /// Re-crawl automatically every N hours, 0 = manual only (default 0;
    /// otherwise 6-2160).
    #[serde(default)]
    pub recrawl_interval_hours: u32,
    /// HEAD-check outbound links and images on other hosts (default true).
    #[serde(default = "d_true")]
    pub check_external_links: bool,
    /// Retries for a page that times out or answers 408, 429, 5xx, 0-5
    /// (default 2). A site that keeps failing gets fewer retries.
    #[serde(default = "d_max_retries")]
    pub max_retries: u32,
    /// Base wait before a retry, ms, 100-30000 (default 2000). Doubles on
    /// each retry, with jitter; a Retry-After header is honoured up to 60 s.
    #[serde(default = "d_retry_backoff")]
    pub retry_backoff_ms: u32,
    /// Time limit for one page, ms, 1000-60000 (default 20000).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request_timeout_ms: Option<u32>,
    /// Longest a crawl may run before it stops and reports what it has,
    /// minutes, 1-1440 (default 60).
    #[serde(default = "d_max_minutes")]
    pub max_crawl_minutes: u32,
    /// Failed pages (server errors 500, 502-504, 520-524, timeouts and
    /// connection failures) asked for once more after the page phase, one at
    /// a time, 0-20 (default 5; 0 = off). The crawl's own results are kept;
    /// the recheck result is reported beside them.
    #[serde(default = "d_recheck_sample")]
    pub recheck_failed_sample: u32,
    /// User-agent product tokens that AI Answer Readiness evaluates against
    /// the saved robots.txt (for example `GPTBot`). Empty (default) uses the
    /// built-in list. Up to 40 tokens of letters, `_` and `-`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_user_agents: Vec<String>,
}

fn d_recheck_sample() -> u32 {
    5
}

fn d_max_retries() -> u32 {
    2
}
fn d_retry_backoff() -> u32 {
    2000
}
fn d_max_minutes() -> u32 {
    60
}

fn d_true() -> bool {
    true
}

fn d_max_pages() -> u32 {
    5000
}
fn d_max_depth() -> u32 {
    10
}
fn d_concurrency() -> u32 {
    4
}
fn d_delay() -> u32 {
    500
}

impl Default for CrawlConfig {
    fn default() -> Self {
        Self {
            max_pages: 5000,
            max_depth: 10,
            concurrency_per_host: 4,
            min_delay_ms: 500,
            render_javascript: false,
            keep_query_params: vec![],
            recrawl_interval_hours: 0,
            check_external_links: true,
            max_retries: 2,
            retry_backoff_ms: 2000,
            request_timeout_ms: None,
            max_crawl_minutes: 60,
            recheck_failed_sample: 5,
            ai_user_agents: vec![],
        }
    }
}

impl CrawlConfig {
    fn validate(&self, v: &mut Validator) {
        if !(1..=100_000).contains(&self.max_pages) {
            v.fail("crawl_config.max_pages", "must be 1-100000");
        }
        if !(1..=50).contains(&self.max_depth) {
            v.fail("crawl_config.max_depth", "must be 1-50");
        }
        if !(1..=16).contains(&self.concurrency_per_host) {
            v.fail("crawl_config.concurrency_per_host", "must be 1-16");
        }
        if self.max_retries > 5 {
            v.fail("crawl_config.max_retries", "must be 0-5");
        }
        if !(100..=30_000).contains(&self.retry_backoff_ms) {
            v.fail("crawl_config.retry_backoff_ms", "must be 100-30000");
        }
        if let Some(t) = self.request_timeout_ms {
            if !(1_000..=60_000).contains(&t) {
                v.fail("crawl_config.request_timeout_ms", "must be 1000-60000");
            }
        }
        if !(1..=1440).contains(&self.max_crawl_minutes) {
            v.fail("crawl_config.max_crawl_minutes", "must be 1-1440");
        }
        if self.recheck_failed_sample > 20 {
            v.fail("crawl_config.recheck_failed_sample", "must be 0-20");
        }
        if self.ai_user_agents.len() > 40
            || self.ai_user_agents.iter().any(|a| {
                a.is_empty()
                    || a.len() > 64
                    || !a
                        .chars()
                        .all(|c| c.is_ascii_alphabetic() || c == '_' || c == '-')
            })
        {
            v.fail(
                "crawl_config.ai_user_agents",
                "up to 40 product tokens of 1-64 letters, '_' or '-'",
            );
        }
        if self.min_delay_ms > 60_000 {
            v.fail("crawl_config.min_delay_ms", "must be 0-60000");
        }
        if self.recrawl_interval_hours != 0 && !(6..=2160).contains(&self.recrawl_interval_hours) {
            v.fail("crawl_config.recrawl_interval_hours", "must be 0 or 6-2160");
        }
        if self.keep_query_params.len() > 50
            || self
                .keep_query_params
                .iter()
                .any(|p| p.is_empty() || p.len() > 64)
        {
            v.fail(
                "crawl_config.keep_query_params",
                "at most 50 names of 1-64 characters",
            );
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NotificationPreferences {
    #[serde(default)]
    pub emails: Vec<String>,
    /// `info`, `warning` or `critical` (default `warning`).
    #[serde(default = "d_severity")]
    pub min_severity: String,
}

fn d_severity() -> String {
    "warning".into()
}

impl Default for NotificationPreferences {
    fn default() -> Self {
        Self {
            emails: vec![],
            min_severity: d_severity(),
        }
    }
}

impl NotificationPreferences {
    fn validate(&self, v: &mut Validator) {
        if self.emails.len() > 20 {
            v.fail("notification_preferences.emails", "at most 20 recipients");
        }
        for e in &self.emails {
            if validate::email("notification_preferences.emails", e).is_err() {
                v.fail(
                    "notification_preferences.emails",
                    format!("invalid email: {e}"),
                );
            }
        }
        if !["info", "warning", "critical"].contains(&self.min_severity.as_str()) {
            v.fail(
                "notification_preferences.min_severity",
                "must be info, warning or critical",
            );
        }
    }
}

fn short_list(v: &mut Validator, field: &'static str, items: &[String]) -> Value {
    if items.len() > 20
        || items
            .iter()
            .any(|i| i.trim().is_empty() || i.chars().count() > 300)
    {
        v.fail(field, "at most 20 entries of 1-300 characters");
    }
    json!(items.iter().map(|i| i.trim()).collect::<Vec<_>>())
}

fn locales(
    v: &mut Validator,
    countries: &[String],
    languages: &[String],
) -> (Vec<String>, Vec<String>) {
    if countries.len() > 250 {
        v.fail("target_countries", "too many entries");
    }
    if languages.len() > 100 {
        v.fail("target_languages", "too many entries");
    }
    let c = countries
        .iter()
        .filter_map(|c| v.check(validate::country_code("target_countries", c)))
        .collect();
    let l = languages
        .iter()
        .filter_map(|l| v.check(validate::language_tag("target_languages", l)))
        .collect();
    (c, l)
}

fn industry(v: &mut Validator, i: &str) -> String {
    if !INDUSTRIES.contains(&i) {
        v.fail(
            "industry",
            format!("must be one of: {}", INDUSTRIES.join(", ")),
        );
    }
    i.to_string()
}

#[derive(Deserialize, ToSchema)]
pub struct CreateWebsite {
    pub project_id: Uuid,
    pub name: String,
    /// Public hostname, e.g. `www.example.com`.
    pub primary_domain: String,
    #[serde(default = "d_industry")]
    pub industry: String,
    /// ISO 3166-1 alpha-2 codes.
    #[serde(default)]
    pub target_countries: Vec<String>,
    /// BCP 47 tags.
    #[serde(default)]
    pub target_languages: Vec<String>,
    #[serde(default)]
    pub business_objectives: Vec<String>,
    #[serde(default)]
    pub target_audiences: Vec<String>,
    /// Business events that count as conversions, e.g. "Trip request submitted".
    #[serde(default)]
    pub conversion_objectives: Vec<String>,
    #[serde(default)]
    pub crawl_config: CrawlConfig,
    #[serde(default)]
    pub notification_preferences: NotificationPreferences,
}

fn d_industry() -> String {
    "other".into()
}

#[derive(Deserialize, IntoParams)]
pub struct WebsiteQuery {
    pub project_id: Option<Uuid>,
    pub industry: Option<String>,
    /// Case-insensitive match on name or primary domain.
    pub q: Option<String>,
    #[serde(default)]
    pub include_archived: bool,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), WebsiteQuery, PageQuery), responses((status = 200, body = Paged<Website>)))]
async fn list_websites(
    State(s): State<AppState>,
    Org(a): Org,
    Query(f): Query<WebsiteQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<Website>>> {
    a.require(Permission::ProjectsRead)?;
    let page = q.page()?;
    let search =
        f.q.map(|s| s.trim().chars().take(100).collect::<String>())
            .filter(|s| !s.is_empty());
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = h::list_websites(
        &mut tx,
        &h::WebsiteFilter {
            project_id: f.project_id,
            industry: f.industry,
            search,
            include_archived: f.include_archived,
        },
        &page,
    )
    .await?;
    Ok(Json(Page::from_rows(rows, &page, |r| r.id).into()))
}

/// Register a website. New websites always start in monitor-only mode.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/websites", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path)), request_body = CreateWebsite,
    responses((status = 201, body = Website), (status = 400), (status = 409), (status = 422)))]
async fn create_website(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    Json(req): Json<CreateWebsite>,
) -> ApiResult<(StatusCode, Json<Website>)> {
    a.require(Permission::ProjectsManage)?;
    let mut v = Validator::default();
    let name = v.check(validate::name("name", &req.name, 200));
    let domain = v.check(validate::hostname("primary_domain", &req.primary_domain));
    let industry = industry(&mut v, &req.industry);
    let (countries, languages) = locales(&mut v, &req.target_countries, &req.target_languages);
    let objectives = short_list(&mut v, "business_objectives", &req.business_objectives);
    let audiences = short_list(&mut v, "target_audiences", &req.target_audiences);
    let conversions = short_list(&mut v, "conversion_objectives", &req.conversion_objectives);
    req.crawl_config.validate(&mut v);
    req.notification_preferences.validate(&mut v);
    v.finish()?;
    let new = h::NewWebsite {
        project_id: req.project_id,
        name: name.unwrap_or_default(),
        primary_domain: domain.unwrap_or_default(),
        industry,
        target_countries: countries,
        target_languages: languages,
        business_objectives: objectives,
        target_audiences: audiences,
        conversion_objectives: conversions,
        crawl_config: json!(req.crawl_config),
        notification_preferences: json!(req.notification_preferences),
    };
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let w = h::create_website(&mut tx, &new).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "website.created",
        Some("website"),
        Some(w.id),
        json!({ "primary_domain": w.primary_domain }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(w)))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)), responses((status = 200, body = Website), (status = 404)))]
async fn get_website(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Website>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(h::get_website(&mut tx, id).await?))
}

#[derive(Deserialize, ToSchema)]
pub struct UpdateWebsite {
    pub name: Option<String>,
    pub industry: Option<String>,
    pub target_countries: Option<Vec<String>>,
    pub target_languages: Option<Vec<String>>,
    pub business_objectives: Option<Vec<String>>,
    pub target_audiences: Option<Vec<String>>,
    pub conversion_objectives: Option<Vec<String>>,
    pub crawl_config: Option<CrawlConfig>,
    pub notification_preferences: Option<NotificationPreferences>,
    /// `monitor`, `recommend` or `approval_required`. `autopilot` is refused
    /// until the controlled-autopilot safeguards ship (roadmap phase 6).
    pub optimization_level: Option<String>,
    pub archived: Option<bool>,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/websites/{website_id}", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)), request_body = UpdateWebsite,
    responses((status = 200, body = Website), (status = 404), (status = 422)))]
async fn update_website(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateWebsite>,
) -> ApiResult<Json<Website>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut v = Validator::default();
    let mut u = h::WebsiteUpdate {
        name: req
            .name
            .as_deref()
            .and_then(|n| v.check(validate::name("name", n, 200))),
        industry: req.industry.as_deref().map(|i| industry(&mut v, i)),
        archived: req.archived,
        ..Default::default()
    };
    if req.target_countries.is_some() || req.target_languages.is_some() {
        let (c, l) = locales(
            &mut v,
            req.target_countries.as_deref().unwrap_or(&[]),
            req.target_languages.as_deref().unwrap_or(&[]),
        );
        u.target_countries = req.target_countries.as_ref().map(|_| c);
        u.target_languages = req.target_languages.as_ref().map(|_| l);
    }
    u.business_objectives = req
        .business_objectives
        .as_deref()
        .map(|x| short_list(&mut v, "business_objectives", x));
    u.target_audiences = req
        .target_audiences
        .as_deref()
        .map(|x| short_list(&mut v, "target_audiences", x));
    u.conversion_objectives = req
        .conversion_objectives
        .as_deref()
        .map(|x| short_list(&mut v, "conversion_objectives", x));
    if let Some(c) = &req.crawl_config {
        c.validate(&mut v);
        u.crawl_config = Some(json!(c));
    }
    if let Some(n) = &req.notification_preferences {
        n.validate(&mut v);
        u.notification_preferences = Some(json!(n));
    }
    if let Some(level) = &req.optimization_level {
        match level.as_str() {
            "monitor" | "recommend" | "approval_required" => {
                u.optimization_level = Some(level.clone())
            }
            "autopilot" => v.fail(
                "optimization_level",
                "controlled autopilot is not available yet; use approval_required",
            ),
            _ => v.fail(
                "optimization_level",
                "must be monitor, recommend or approval_required",
            ),
        }
    }
    v.finish()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let w = h::update_website(&mut tx, id, &u).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "website.updated",
        Some("website"),
        Some(id),
        json!({ "optimization_level": req.optimization_level, "archived": req.archived }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(w))
}

/// Deletes the website with everything stored for it: crawls, pages, page
/// snapshots, findings, link suggestions, monitors and Search Console data.
/// Used by the public SEO Check app to keep nothing a day after a check.
#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/websites/{website_id}", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    responses((status = 204, description = "Deleted with everything stored for it"), (status = 404),
        (status = 409, description = "A crawl is queued, running or paused; stop it first")))]
async fn delete_website(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    h::delete_website(&mut tx, id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "website.deleted",
        Some("website"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----------------------------------------------------------------- domains

#[derive(Deserialize, ToSchema)]
pub struct AddDomain {
    pub hostname: String,
    /// `alias` or `redirect`.
    pub kind: String,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/domains", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)), responses((status = 200, body = Vec<WebsiteDomain>)))]
async fn list_domains(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Vec<WebsiteDomain>>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    h::get_website(&mut tx, id).await?;
    Ok(Json(h::list_domains(&mut tx, id).await?))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/websites/{website_id}/domains", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)), request_body = AddDomain,
    responses((status = 201, body = WebsiteDomain), (status = 404), (status = 409), (status = 422)))]
async fn add_domain(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<AddDomain>,
) -> ApiResult<(StatusCode, Json<WebsiteDomain>)> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut v = Validator::default();
    let host = v.check(validate::hostname("hostname", &req.hostname));
    if !["alias", "redirect"].contains(&req.kind.as_str()) {
        v.fail("kind", "must be alias or redirect");
    }
    v.finish()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    h::get_website(&mut tx, id).await?;
    let d = h::add_domain(&mut tx, id, &host.unwrap_or_default(), &req.kind).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "website.domain_added",
        Some("website"),
        Some(id),
        json!({ "hostname": d.hostname }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(d)))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/websites/{website_id}/domains/{domain_id}", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), ("domain_id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
async fn remove_domain(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, id, domain_id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    h::remove_domain(&mut tx, id, domain_id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "website.domain_removed",
        Some("website"),
        Some(id),
        json!({ "domain_id": domain_id }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------------ environments

#[derive(Deserialize, ToSchema)]
pub struct CreateEnvironment {
    pub name: String,
    /// `production`, `staging` or `development`.
    pub kind: String,
    pub base_url: String,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/environments", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)), responses((status = 200, body = Vec<Environment>)))]
async fn list_environments(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Vec<Environment>>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    h::get_website(&mut tx, id).await?;
    Ok(Json(h::list_environments(&mut tx, id).await?))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/websites/{website_id}/environments", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)), request_body = CreateEnvironment,
    responses((status = 201, body = Environment), (status = 404), (status = 409), (status = 422)))]
async fn create_environment(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<CreateEnvironment>,
) -> ApiResult<(StatusCode, Json<Environment>)> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut v = Validator::default();
    let name = v.check(validate::name("name", &req.name, 100));
    let url = v.check(validate::base_url("base_url", &req.base_url));
    if !["production", "staging", "development"].contains(&req.kind.as_str()) {
        v.fail("kind", "must be production, staging or development");
    }
    v.finish()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    h::get_website(&mut tx, id).await?;
    let e = h::create_environment(
        &mut tx,
        id,
        &name.unwrap_or_default(),
        &req.kind,
        &url.unwrap_or_default(),
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "website.environment_created",
        Some("environment"),
        Some(e.id),
        json!({ "kind": e.kind }),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(e)))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/websites/{website_id}/environments/{environment_id}", tag = "websites", security(("session" = [])),
    params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), ("environment_id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
async fn delete_environment(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, id, env_id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    h::delete_environment(&mut tx, id, env_id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "website.environment_deleted",
        Some("environment"),
        Some(env_id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
