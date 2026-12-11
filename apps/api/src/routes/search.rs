//! Google account connections, Search Console properties, search
//! performance and search opportunities.
//!
//! The API never calls Google. It starts an authorization (PKCE), receives
//! the browser redirect, stores the encrypted code, and queues a worker job
//! that exchanges it. Data shown here is what the worker synchronized.

use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use chrono::{Duration as Days, NaiveDate, Utc};
use seo_auth::{OrgAccess, Permission};
use seo_core::Page;
use seo_db::audit::Actor;
use seo_db::search::{
    self as store, GoogleConnection, GroupBy, GscProperty, GscSitemap, OpportunityFilter,
    SearchOpportunity, SyncRun, Totals,
};
use seo_db::TenantTx;
use seo_job_engine::NewJob;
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
        .routes(routes!(authorize))
        .routes(routes!(oauth_callback))
        .routes(routes!(list_connections))
        .routes(routes!(get_connection, delete_connection))
        .routes(routes!(refresh_sites))
        .routes(routes!(link_property, get_search_console, unlink_property))
        .routes(routes!(start_sync))
        .routes(routes!(performance))
        .routes(routes!(list_opportunities))
        .routes(routes!(update_opportunity))
}

/// Minutes an authorization request stays valid.
const STATE_TTL_MINUTES: i64 = 10;

const PAGE_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'; \
                        frame-ancestors 'none'";

// --------------------------------------------------------------- connect

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AuthorizeRequest {
    /// A name for this Google account connection (1-200 characters).
    pub label: String,
}

#[derive(Serialize, ToSchema)]
pub struct AuthorizeResponse {
    /// Send the user's browser here. Google asks them to sign in and allow
    /// read-only Search Console access, then redirects back to the platform.
    pub authorization_url: String,
    pub expires_at: chrono::DateTime<Utc>,
    pub scopes: Vec<String>,
}

/// Start connecting a Google account (read-only Search Console access).
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/google/connections/authorize", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path)), request_body = AuthorizeRequest,
    responses((status = 200, body = AuthorizeResponse), (status = 422, description = "Google integration not configured")))]
async fn authorize(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    Json(req): Json<AuthorizeRequest>,
) -> ApiResult<Json<AuthorizeResponse>> {
    a.require(Permission::OrgManage)?;
    let g = s.google.clone().ok_or_else(|| {
        ApiError::Unprocessable(
            "Google integration is not configured on this server (SEO_GOOGLE_CLIENT_ID, SEO_GOOGLE_CLIENT_SECRET, \
             SEO_GOOGLE_REDIRECT_URI)"
                .into(),
        )
    })?;
    let label = req.label.trim();
    if label.is_empty() || label.chars().count() > 200 {
        return Err(ApiError::BadRequest(
            "label must be 1-200 characters".into(),
        ));
    }
    let state = seo_google::new_state();
    let (verifier, challenge) = seo_google::pkce_pair();
    let hash = seo_security::token_hash(&state);
    let key = &s.keys.current;
    let verifier_ct = seo_security::encrypt(key.key.expose(), verifier.as_bytes(), &hash)
        .map_err(|_| internal("encryption failed"))?;
    let expires_at = Utc::now() + Days::minutes(STATE_TTL_MINUTES);
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    store::insert_oauth_state(
        tx.conn(),
        &store::NewOAuthState {
            state_hash: &hash,
            organization_id: a.org_id,
            user_id: a.user_id,
            label,
            verifier_ciphertext: &verifier_ct,
            encryption_key_id: &key.id,
            expires_at,
        },
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "google.authorize_started",
        None,
        None,
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    let scopes = vec![seo_google::SCOPE_SEARCH_CONSOLE.to_string()];
    Ok(Json(AuthorizeResponse {
        authorization_url: seo_google::authorization_url(
            &g.endpoints,
            &g.client_id,
            &g.redirect_uri,
            &[seo_google::SCOPE_SEARCH_CONSOLE],
            &state,
            &challenge,
        ),
        expires_at,
        scopes,
    }))
}

#[derive(Deserialize, IntoParams)]
pub struct CallbackQuery {
    pub state: Option<String>,
    pub code: Option<String>,
    /// Set by Google when the user declined or an error occurred.
    pub error: Option<String>,
}

fn callback_page(status: StatusCode, title: &str, message: &str) -> Response {
    let esc = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
    };
    let body = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"robots\" content=\"noindex\">\
         <title>{t}</title><style>body{{font:16px/1.5 system-ui,sans-serif;max-width:36rem;margin:4rem auto;padding:0 1rem;color:#1f2933}}</style>\
         </head><body><h1>{t}</h1><p>{m}</p><p>You can close this window and return to the platform.</p></body></html>",
        t = esc(title),
        m = esc(message)
    );
    (
        status,
        [
            (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
            (header::CONTENT_SECURITY_POLICY, PAGE_CSP.to_string()),
            (header::CACHE_CONTROL, "no-store".to_string()),
            (header::REFERRER_POLICY, "no-referrer".to_string()),
        ],
        body,
    )
        .into_response()
}

/// Google redirects the browser here after the user decides. The `state`
/// value (single use, 10 minutes) identifies the request; the code is
/// stored encrypted and exchanged by a background job.
#[utoipa::path(get, path = "/api/v1/integrations/google/callback", tag = "search", params(CallbackQuery),
    responses((status = 200, description = "HTML page: connection is being verified"),
              (status = 400, description = "HTML page: link invalid, expired or declined")))]
async fn oauth_callback(State(s): State<AppState>, Query(q): Query<CallbackQuery>) -> Response {
    match handle_callback(&s, q).await {
        Ok(page) => page,
        Err(e) => {
            tracing::warn!(error = ?e, "google oauth callback failed");
            callback_page(
                StatusCode::INTERNAL_SERVER_ERROR,
                "Something went wrong",
                "The Google account could not be connected. Please try again.",
            )
        }
    }
}

async fn handle_callback(s: &AppState, q: CallbackQuery) -> Result<Response, ApiError> {
    let invalid = || {
        callback_page(
            StatusCode::BAD_REQUEST,
            "Link expired or already used",
            "This connection link is no longer valid. Start the connection again from the platform.",
        )
    };
    let Some(state) = q.state.filter(|v| !v.is_empty() && v.len() <= 200) else {
        return Ok(invalid());
    };
    let hash = seo_security::token_hash(&state);
    let mut conn = s
        .pool
        .acquire()
        .await
        .map_err(|e| ApiError::Internal(e.into()))?;
    let Some(st) = store::take_oauth_state(&mut conn, &hash).await? else {
        return Ok(invalid());
    };
    drop(conn);
    if q.error.is_some() {
        return Ok(callback_page(
            StatusCode::BAD_REQUEST,
            "Connection cancelled",
            "Google access was not granted, so nothing was connected.",
        ));
    }
    let Some(code) = q.code.filter(|c| !c.is_empty() && c.len() <= 2048) else {
        return Ok(invalid());
    };
    // The person who started must still be allowed to manage the organization.
    let allowed =
        match seo_db::orgs::membership_grant(&s.pool, st.user_id, st.organization_id).await? {
            Some(g) => OrgAccess::from_membership(
                st.organization_id,
                st.user_id,
                g.role_key,
                g.rank,
                &g.permissions,
            )
            .require(Permission::OrgManage)
            .is_ok(),
            None => false,
        };
    if !allowed {
        return Ok(invalid());
    }
    let old_key = s
        .keys
        .get(&st.encryption_key_id)
        .ok_or_else(|| internal("encryption key not available"))?;
    let verifier = seo_security::decrypt(
        old_key.key.expose(),
        &st.verifier_ciphertext,
        &st.state_hash,
    )
    .map_err(|_| internal("encryption failed"))?;
    let id = Uuid::now_v7();
    let key = &s.keys.current;
    let code_ct = seo_security::encrypt(key.key.expose(), code.as_bytes(), id.as_bytes())
        .map_err(|_| internal("encryption failed"))?;
    let verifier_ct = seo_security::encrypt(key.key.expose(), &verifier, id.as_bytes())
        .map_err(|_| internal("encryption failed"))?;

    let mut tx = TenantTx::begin(&s.pool, st.organization_id).await?;
    store::create_connection(
        tx.conn(),
        &store::NewConnection {
            id,
            organization_id: st.organization_id,
            label: &st.label,
            code_ciphertext: &code_ct,
            verifier_ciphertext: &verifier_ct,
            encryption_key_id: &key.id,
            created_by: st.user_id,
        },
    )
    .await?;
    seo_job_engine::queue::enqueue(
        tx.conn(),
        &NewJob::new(
            Some(st.organization_id),
            seo_google::jobs::CONNECT,
            json!({"connection_id": id}),
        )
        .idempotency_key(format!("google-connect:{id}"))
        .max_attempts(3),
    )
    .await?;
    audit(
        tx.conn(),
        Some(st.organization_id),
        Actor::User(st.user_id),
        "google.connection_created",
        Some("google_connection"),
        Some(id),
        json!({}),
        &None,
    )
    .await?;
    tx.commit().await?;
    Ok(callback_page(
        StatusCode::OK,
        "Google account received",
        "The platform is verifying access and listing your Search Console properties. This usually takes a few seconds.",
    ))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/google/connections", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path)),
    responses((status = 200, body = Vec<GoogleConnection>)))]
async fn list_connections(
    State(s): State<AppState>,
    Org(a): Org,
) -> ApiResult<Json<Vec<GoogleConnection>>> {
    a.require(Permission::OrgRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(store::list_connections(&mut tx).await?))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/google/connections/{connection_id}", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("connection_id" = Uuid, Path)),
    responses((status = 200, body = GoogleConnection), (status = 404)))]
async fn get_connection(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<GoogleConnection>> {
    let Path((_, id)) = path;
    a.require(Permission::OrgRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(store::get_connection(tx.conn(), id).await?))
}

/// Removes the connection, its stored refresh token, the properties linked
/// through it and their synchronized data. To also revoke the platform's
/// access at Google, remove it in the Google account's security settings.
#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/google/connections/{connection_id}", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("connection_id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
async fn delete_connection(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, id)) = path;
    a.require(Permission::OrgManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    store::delete_connection(&mut tx, id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "google.connection_deleted",
        Some("google_connection"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Serialize, ToSchema)]
pub struct QueuedJob {
    pub job_id: Uuid,
}

/// Re-list the Search Console properties the Google account can read.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/google/connections/{connection_id}/refresh-sites", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("connection_id" = Uuid, Path)),
    responses((status = 202, body = QueuedJob), (status = 404), (status = 409)))]
async fn refresh_sites(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<(StatusCode, Json<QueuedJob>)> {
    let Path((_, id)) = path;
    a.require(Permission::OrgManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let c = store::get_connection(tx.conn(), id).await?;
    if c.status != "active" {
        return Err(ApiError::Conflict(format!(
            "the connection is {}; connect the account again",
            c.status
        )));
    }
    let job = seo_job_engine::queue::enqueue(
        tx.conn(),
        &NewJob::new(
            Some(a.org_id),
            seo_google::jobs::REFRESH_SITES,
            json!({"connection_id": id}),
        )
        .idempotency_key(format!(
            "google-sites:{id}:{}",
            Utc::now().format("%Y%m%d%H%M")
        ))
        .max_attempts(3),
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::ACCEPTED, Json(QueuedJob { job_id: job.id })))
}

// -------------------------------------------------------------- property

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct LinkProperty {
    pub connection_id: Uuid,
    /// The property as Search Console names it, from the connection's
    /// `available_sites` (`sc-domain:example.com` or `https://www.example.com/`).
    pub site_url: String,
    /// Days of history to import on the first sync, 7-480 (default 90).
    pub history_days: Option<i32>,
    /// Daily automatic sync (default true).
    pub sync_enabled: Option<bool>,
}

/// Link a website to a Search Console property and start the first sync.
#[utoipa::path(put, path = "/api/v1/orgs/{org_id}/websites/{website_id}/search-console", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    request_body = LinkProperty, responses((status = 200, body = GscProperty), (status = 404), (status = 422)))]
async fn link_property(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<LinkProperty>,
) -> ApiResult<Json<GscProperty>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsManage)?;
    let history = req.history_days.unwrap_or(90);
    if !(7..=480).contains(&history) {
        return Err(ApiError::BadRequest("history_days must be 7-480".into()));
    }
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let website = seo_db::hierarchy::get_website(&mut tx, website_id).await?;
    let connection = store::get_connection(tx.conn(), req.connection_id)
        .await
        .map_err(|_| {
            ApiError::Unprocessable("connection_id does not name a Google connection".into())
        })?;
    if connection.status != "active" {
        return Err(ApiError::Unprocessable(format!(
            "the Google connection is {}; it must be active",
            connection.status
        )));
    }
    let site = connection
        .available_sites
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| v["site_url"].as_str() == Some(req.site_url.as_str()))
        .ok_or_else(|| {
            ApiError::Unprocessable(
                "this Google account cannot read that Search Console property (refresh the property list if it was just added)"
                    .into(),
            )
        })?;
    if site["permission_level"].as_str() == Some("siteUnverifiedUser") {
        return Err(ApiError::Unprocessable(
            "the Google account is not a verified user of that property".into(),
        ));
    }
    let mut hosts = vec![website.primary_domain.clone()];
    hosts.extend(
        seo_db::hierarchy::list_domains(&mut tx, website_id)
            .await?
            .into_iter()
            .map(|d| d.hostname),
    );
    if !hosts
        .iter()
        .any(|h| seo_google::property_covers_host(&req.site_url, h))
    {
        return Err(ApiError::Unprocessable(format!(
            "the property {} does not cover {}",
            req.site_url, website.primary_domain
        )));
    }
    let prop = store::upsert_property(
        &mut tx,
        website_id,
        connection.id,
        &req.site_url,
        history,
        req.sync_enabled.unwrap_or(true),
    )
    .await?;
    seo_job_engine::queue::enqueue(tx.conn(), &sync_job(a.org_id, prop.id, "linked")).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "search_console.linked",
        Some("website"),
        Some(website_id),
        json!({"site_url": req.site_url}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(prop))
}

/// Requested syncs are not deduplicated by key (a finished job must not be
/// returned for a new request); overlap is prevented by the running-sync
/// check here and in the job.
fn sync_job(org: Uuid, property_id: Uuid, reason: &str) -> NewJob {
    NewJob::new(
        Some(org),
        seo_google::jobs::SYNC,
        json!({"property_id": property_id, "reason": reason}),
    )
    .max_attempts(4)
}

#[derive(Serialize, ToSchema)]
pub struct SearchConsoleStatus {
    pub property: GscProperty,
    pub connection_status: String,
    /// Most recent syncs, newest first.
    pub recent_syncs: Vec<SyncRun>,
    /// Sitemaps as Search Console reports them.
    pub sitemaps: Vec<GscSitemap>,
    /// Last date with stored data.
    pub latest_data_date: Option<NaiveDate>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/search-console", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    responses((status = 200, body = SearchConsoleStatus), (status = 404, description = "No property linked")))]
async fn get_search_console(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<SearchConsoleStatus>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let property = store::property_for_website(tx.conn(), website_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let connection_status = store::get_connection(tx.conn(), property.connection_id)
        .await?
        .status;
    let recent_syncs = store::list_runs(&mut tx, property.id, 10).await?;
    let sitemaps = store::list_sitemaps(&mut tx, property.id).await?;
    let latest_data_date = store::latest_data_date(tx.conn(), property.id).await?;
    Ok(Json(SearchConsoleStatus {
        property,
        connection_status,
        recent_syncs,
        sitemaps,
        latest_data_date,
    }))
}

/// Unlink the property and delete its synchronized data. Search
/// opportunities already detected are kept with their status.
#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/websites/{website_id}/search-console", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
async fn unlink_property(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    store::delete_property(&mut tx, website_id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "search_console.unlinked",
        Some("website"),
        Some(website_id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sync now (normally daily). Fetches final data for new days and
/// re-checks the last three.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/websites/{website_id}/search-console/sync", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    responses((status = 202, body = QueuedJob), (status = 404), (status = 409)))]
async fn start_sync(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<(StatusCode, Json<QueuedJob>)> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let prop = store::property_for_website(tx.conn(), website_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    if store::has_running_sync(tx.conn(), prop.id).await? {
        return Err(ApiError::Conflict("a sync is already running".into()));
    }
    let status = store::get_connection(tx.conn(), prop.connection_id)
        .await?
        .status;
    if status != "active" {
        return Err(ApiError::Conflict(format!(
            "the Google connection is {status}; connect the account again"
        )));
    }
    let job =
        seo_job_engine::queue::enqueue(tx.conn(), &sync_job(a.org_id, prop.id, "manual")).await?;
    tx.commit().await?;
    Ok((StatusCode::ACCEPTED, Json(QueuedJob { job_id: job.id })))
}

// ----------------------------------------------------------- performance

#[derive(Serialize, ToSchema, Clone, Copy)]
pub struct SearchMetrics {
    pub clicks: i64,
    pub impressions: i64,
    /// clicks ÷ impressions; absent without impressions.
    pub ctr: Option<f64>,
    /// Impression-weighted average position (1 = top); absent without impressions.
    pub position: Option<f64>,
}

impl From<Totals> for SearchMetrics {
    fn from(t: Totals) -> Self {
        Self {
            clicks: t.clicks,
            impressions: t.impressions,
            ctr: t.ctr().map(r4),
            position: t.position().map(r2),
        }
    }
}

fn internal(what: &str) -> ApiError {
    ApiError::Internal(anyhow::anyhow!("{what}"))
}

fn r2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}
fn r4(v: f64) -> f64 {
    (v * 10_000.0).round() / 10_000.0
}

fn tot(c: i64, i: i64, p: f64) -> Totals {
    Totals {
        clicks: c,
        impressions: i,
        position_sum: p,
    }
}

#[derive(Serialize, ToSchema)]
pub struct SearchChange {
    /// Percentage change in clicks; absent when the previous period had none.
    pub clicks_pct: Option<f64>,
    pub impressions_pct: Option<f64>,
    /// Difference in click-through rate, in percentage points.
    pub ctr_points: Option<f64>,
    /// Difference in average position (negative = better).
    pub position_delta: Option<f64>,
}

fn change(cur: &SearchMetrics, prev: &SearchMetrics) -> SearchChange {
    let pct = |c: i64, p: i64| (p > 0).then(|| r2((c - p) as f64 / p as f64 * 100.0));
    SearchChange {
        clicks_pct: pct(cur.clicks, prev.clicks),
        impressions_pct: pct(cur.impressions, prev.impressions),
        ctr_points: cur.ctr.zip(prev.ctr).map(|(a, b)| r2((a - b) * 100.0)),
        position_delta: cur.position.zip(prev.position).map(|(a, b)| r2(a - b)),
    }
}

#[derive(Serialize, ToSchema)]
pub struct SearchDay {
    pub date: NaiveDate,
    #[serde(flatten)]
    pub metrics: SearchMetrics,
}

#[derive(Serialize, ToSchema)]
pub struct SearchBreakdownRow {
    /// The page URL, query, country code, device or search appearance.
    pub key: String,
    pub current: SearchMetrics,
    pub previous: SearchMetrics,
    pub change: SearchChange,
}

#[derive(Serialize, ToSchema)]
pub struct SearchPeriod {
    pub start: NaiveDate,
    pub end: NaiveDate,
}

#[derive(Serialize, ToSchema)]
pub struct SearchPerformance {
    pub site_url: String,
    /// The current period ends at the last day with final data.
    pub period: SearchPeriod,
    /// The same number of days immediately before.
    pub previous_period: SearchPeriod,
    pub totals: SearchMetrics,
    pub previous_totals: SearchMetrics,
    pub change: SearchChange,
    pub daily: Vec<SearchDay>,
    pub top_pages: Vec<SearchBreakdownRow>,
    pub top_queries: Vec<SearchBreakdownRow>,
    pub countries: Vec<SearchBreakdownRow>,
    pub devices: Vec<SearchBreakdownRow>,
    pub search_appearance: Vec<SearchBreakdownRow>,
    /// How to read these numbers (data delay, anonymized queries, sampling).
    pub notes: Vec<String>,
}

#[derive(Deserialize, IntoParams)]
pub struct PerformanceQuery {
    /// SearchPeriod length in days, 7-180 (default 28).
    pub days: Option<i64>,
    /// Rows per breakdown, 1-100 (default 25).
    pub limit: Option<i64>,
}

/// Observed Google Search performance from Search Console (clicks,
/// impressions, click-through rate, position), compared with the previous
/// period of the same length.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/search/performance", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), PerformanceQuery),
    responses((status = 200, body = SearchPerformance), (status = 404, description = "No property linked or no data yet")))]
async fn performance(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    Query(q): Query<PerformanceQuery>,
) -> ApiResult<Json<SearchPerformance>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    let days = q.days.unwrap_or(28);
    if !(7..=180).contains(&days) {
        return Err(ApiError::BadRequest("days must be 7-180".into()));
    }
    let limit = q.limit.unwrap_or(25).clamp(1, 100);
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let prop = store::property_for_website(tx.conn(), website_id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let end = store::latest_data_date(tx.conn(), prop.id)
        .await?
        .ok_or(ApiError::NotFound)?;
    let start = end - Days::days(days - 1);
    let pend = start - Days::days(1);
    let pstart = pend - Days::days(days - 1);

    let totals: SearchMetrics = store::totals(tx.conn(), prop.id, start, end).await?.into();
    let previous_totals: SearchMetrics = store::totals(tx.conn(), prop.id, pstart, pend)
        .await?
        .into();
    let daily = store::daily_series(tx.conn(), prop.id, start, end)
        .await?
        .into_iter()
        .map(|d| SearchDay {
            date: d.date,
            metrics: tot(d.clicks, d.impressions, d.position_sum).into(),
        })
        .collect();
    let mut breakdown = Vec::new();
    for g in [
        GroupBy::Page,
        GroupBy::Query,
        GroupBy::Dimension("country"),
        GroupBy::Dimension("device"),
        GroupBy::Dimension("searchAppearance"),
    ] {
        let rows =
            store::compare_by(tx.conn(), prop.id, g, start, end, pstart, pend, limit).await?;
        breakdown.push(
            rows.into_iter()
                .map(|r| {
                    let current: SearchMetrics =
                        tot(r.clicks, r.impressions, r.position_sum).into();
                    let previous: SearchMetrics =
                        tot(r.prev_clicks, r.prev_impressions, r.prev_position_sum).into();
                    SearchBreakdownRow {
                        key: r.key,
                        change: change(&current, &previous),
                        current,
                        previous,
                    }
                })
                .collect::<Vec<_>>(),
        );
    }
    let mut it = breakdown.into_iter();
    let mut next = || it.next().unwrap_or_default();
    let (top_pages, top_queries, countries, devices, search_appearance) =
        (next(), next(), next(), next(), next());

    let mut notes = vec![
        format!(
            "Observed Google Search data from Search Console for {}. Final data is available up to {end}; \
             Google usually publishes it with a delay of two to three days.",
            prop.site_url
        ),
        "Query rows exclude anonymized queries, and Google limits the number of rows it returns, so query and page \
         totals can be lower than the site totals."
            .into(),
        "Position is Google's impression-weighted average of the site's highest position in each result; it is not \
         a rank for a single search."
            .into(),
        "Countries are ISO 3166-1 alpha-3 codes as reported by Google.".into(),
    ];
    if prop.synced_through.is_some_and(|d| d < start) || previous_totals.impressions == 0 {
        notes.push(
            "The previous period has little or no stored data, so changes may not be meaningful."
                .into(),
        );
    }
    Ok(Json(SearchPerformance {
        site_url: prop.site_url,
        period: SearchPeriod { start, end },
        previous_period: SearchPeriod {
            start: pstart,
            end: pend,
        },
        change: change(&totals, &previous_totals),
        totals,
        previous_totals,
        daily,
        top_pages,
        top_queries,
        countries,
        devices,
        search_appearance,
        notes,
    }))
}

// --------------------------------------------------------- opportunities

#[derive(Deserialize, IntoParams)]
pub struct OpportunityQuery {
    /// `open`, `dismissed`, `done` or `expired`.
    pub status: Option<String>,
    /// e.g. `low_ctr`, `near_first_page`, `declining_page`.
    pub kind: Option<String>,
    /// `score` (default: highest estimated impact first, open only, up to
    /// `limit`) or `detected` (cursor-paginated in detection order).
    pub order: Option<String>,
}

/// Search opportunities found in Search Console data. Each states the
/// numbers it is based on and the comparison baseline (always this site's
/// own data). They are heuristics: where to look, not guaranteed results.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/search/opportunities", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), OpportunityQuery, PageQuery),
    responses((status = 200, body = Paged<SearchOpportunity>)))]
async fn list_opportunities(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    Query(f): Query<OpportunityQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<SearchOpportunity>>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    match f.order.as_deref().unwrap_or("score") {
        "score" => {
            let mut rows =
                store::top_search_opportunities(tx.conn(), website_id, i64::from(page.limit))
                    .await?;
            rows.retain(|r| f.kind.as_deref().is_none_or(|k| r.kind == k));
            Ok(Json(Paged {
                items: rows,
                next_cursor: None,
            }))
        }
        "detected" => {
            let filter = OpportunityFilter {
                status: f.status,
                kind: f.kind,
            };
            let rows =
                store::list_search_opportunities(&mut tx, website_id, &filter, &page).await?;
            Ok(Json(Page::from_rows(rows, &page, |x| x.id).into()))
        }
        _ => Err(ApiError::BadRequest(
            "order must be score or detected".into(),
        )),
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateSearchOpportunity {
    /// `open`, `dismissed` (not relevant) or `done` (acted on).
    pub status: String,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/search-opportunities/{opportunity_id}", tag = "search",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("opportunity_id" = Uuid, Path)),
    request_body = UpdateSearchOpportunity, responses((status = 200, body = SearchOpportunity), (status = 404), (status = 422)))]
async fn update_opportunity(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateSearchOpportunity>,
) -> ApiResult<Json<SearchOpportunity>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    if !matches!(req.status.as_str(), "open" | "dismissed" | "done") {
        return Err(ApiError::Unprocessable(
            "status must be open, dismissed or done".into(),
        ));
    }
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    store::get_search_opportunity(&mut tx, id).await?;
    let o = store::set_search_opportunity_status(&mut tx, id, &req.status).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "search_opportunity.set_status",
        Some("search_opportunity"),
        Some(id),
        json!({"status": req.status}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(o))
}
