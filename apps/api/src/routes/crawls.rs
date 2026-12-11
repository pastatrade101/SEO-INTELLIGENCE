//! Crawls, discovered pages and their snapshot history.

use std::convert::Infallible;
use std::time::Duration;

use axum::extract::{Path, Query, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::Json;
use futures::stream::{self, Stream};
use seo_auth::Permission;
use seo_core::Page;
use seo_crawler::run::{self as crawler, StartError};
use seo_db::audit::Actor;
use seo_db::crawls::{
    self as store, ControlOutcome, Crawl, CrawlPage, CrawlPageFilter, PageSummary, Snapshot,
};
use seo_db::findings::{self, Finding, FindingFilter};
use seo_db::TenantTx;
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
        .routes(routes!(start_crawl, list_crawls))
        .routes(routes!(get_crawl))
        .routes(routes!(crawl_events))
        .routes(routes!(pause_crawl))
        .routes(routes!(resume_crawl))
        .routes(routes!(cancel_crawl))
        .routes(routes!(list_crawl_pages))
        .routes(routes!(list_pages))
        .routes(routes!(page_report))
        .routes(routes!(list_snapshots))
        .routes(routes!(get_snapshot))
}

/// Start a crawl of the website now. The crawl respects robots.txt and the
/// website's crawl settings; it never modifies the website.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/websites/{website_id}/crawls", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    responses((status = 202, body = Crawl), (status = 404), (status = 409, description = "A crawl is already active"),
              (status = 422, description = "The website cannot be crawled with its current settings")))]
async fn start_crawl(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<(axum::http::StatusCode, Json<Crawl>)> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let crawl = match crawler::start_crawl(tx.conn(), website_id, "manual", Some(a.user_id)).await {
        Ok(c) => c,
        Err(StartError::AlreadyRunning) => {
            return Err(ApiError::Conflict(
                "the website already has an active crawl".into(),
            ))
        }
        Err(StartError::NotCrawlable(m)) => return Err(ApiError::Unprocessable(m)),
        Err(StartError::Db(e)) => return Err(e.into()),
    };
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "crawl.start",
        Some("crawl"),
        Some(crawl.id),
        json!({"website_id": website_id}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((axum::http::StatusCode::ACCEPTED, Json(crawl)))
}

/// Crawls of a website, oldest first (keyset pagination by id).
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/crawls", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), PageQuery),
    responses((status = 200, body = Paged<Crawl>)))]
async fn list_crawls(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    q: PageParams,
) -> ApiResult<Json<Paged<Crawl>>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = store::list_crawls(&mut tx, website_id, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |c| c.id).into()))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/crawls/{crawl_id}", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("crawl_id" = Uuid, Path)),
    responses((status = 200, body = Crawl), (status = 404)))]
async fn get_crawl(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Crawl>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(store::get_crawl(&mut tx, id).await?))
}

fn is_terminal(status: &str) -> bool {
    matches!(status, "completed" | "cancelled" | "failed")
}

/// Live progress as server-sent events: a `progress` event with the crawl
/// every 2 seconds while it changes, then `end` once the crawl is finished.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/crawls/{crawl_id}/events", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("crawl_id" = Uuid, Path)),
    responses((status = 200, description = "text/event-stream of `progress` events (Crawl JSON) and a final `end`"), (status = 404)))]
async fn crawl_events(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Sse<impl Stream<Item = Result<Event, Infallible>>>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    // Fail fast with 404 before opening the stream.
    {
        let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
        store::get_crawl(&mut tx, id).await?;
    }
    let org = a.org_id;
    let pool = s.pool.clone();
    // State: (last JSON sent, finished, polls so far). Streams end after an
    // hour so idle connections are not held forever; clients reconnect.
    let stream = stream::unfold((None::<String>, false, 0u32), move |(last, done, n)| {
        let pool = pool.clone();
        async move {
            if done || n > 1800 {
                return None;
            }
            if n > 0 {
                tokio::time::sleep(Duration::from_secs(2)).await;
            }
            let crawl = async {
                let mut tx = TenantTx::begin(&pool, org).await.ok()?;
                store::get_crawl(&mut tx, id).await.ok()
            }
            .await;
            let Some(crawl) = crawl else {
                return Some((
                    Ok(Event::default().event("end").data("unavailable")),
                    (last, true, n + 1),
                ));
            };
            let terminal = is_terminal(&crawl.status);
            let body = serde_json::to_string(&crawl).unwrap_or_default();
            if terminal {
                let ev = Event::default().event("end").data(body);
                return Some((Ok(ev), (None, true, n + 1)));
            }
            if last.as_deref() == Some(body.as_str()) {
                return Some((
                    Ok(Event::default().comment("unchanged")),
                    (last, false, n + 1),
                ));
            }
            let ev = Event::default().event("progress").data(body.clone());
            Some((Ok(ev), (Some(body), false, n + 1)))
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::default()))
}

fn control_result(o: ControlOutcome, action: &str) -> ApiResult<Crawl> {
    match o {
        ControlOutcome::Updated(c) => Ok(*c),
        ControlOutcome::InvalidState(st) => Err(ApiError::Conflict(format!(
            "a {st} crawl cannot be {action}"
        ))),
    }
}

/// Pause a running or queued crawl. A running crawl stops at its next
/// checkpoint and can be resumed later from where it stopped.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/crawls/{crawl_id}/pause", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("crawl_id" = Uuid, Path)),
    responses((status = 200, body = Crawl), (status = 404), (status = 409)))]
async fn pause_crawl(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Crawl>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let crawl = control_result(store::request_pause(&mut tx, id).await?, "paused")?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "crawl.pause",
        Some("crawl"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(crawl))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/crawls/{crawl_id}/resume", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("crawl_id" = Uuid, Path)),
    responses((status = 200, body = Crawl), (status = 404), (status = 409)))]
async fn resume_crawl(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Crawl>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let crawl = control_result(store::resume(&mut tx, id).await?, "resumed")?;
    crawler::enqueue_run(tx.conn(), &crawl, "resume").await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "crawl.resume",
        Some("crawl"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(crawl))
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/crawls/{crawl_id}/cancel", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("crawl_id" = Uuid, Path)),
    responses((status = 200, body = Crawl), (status = 404), (status = 409)))]
async fn cancel_crawl(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Crawl>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let crawl = control_result(store::request_cancel(&mut tx, id).await?, "cancelled")?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "crawl.cancel",
        Some("crawl"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(crawl))
}

const CRAWL_PAGE_STATES: &[&str] = &["queued", "fetching", "done", "failed", "skipped"];

#[derive(Deserialize, IntoParams)]
pub struct CrawlPageQuery {
    /// queued, fetching, done, failed or skipped.
    pub state: Option<String>,
}

/// URLs visited (or queued) by one crawl, with status, depth and link metrics.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/crawls/{crawl_id}/pages", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("crawl_id" = Uuid, Path), CrawlPageQuery, PageQuery),
    responses((status = 200, body = Paged<CrawlPage>)))]
async fn list_crawl_pages(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    Query(f): Query<CrawlPageQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<CrawlPage>>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    if let Some(st) = &f.state {
        if !CRAWL_PAGE_STATES.contains(&st.as_str()) {
            return Err(ApiError::BadRequest(format!(
                "state must be one of {}",
                CRAWL_PAGE_STATES.join(", ")
            )));
        }
    }
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = store::list_crawl_pages(
        &mut tx,
        id,
        &CrawlPageFilter {
            state: f.state.as_deref(),
        },
        &page,
    )
    .await?;
    Ok(Json(Page::from_rows(rows, &page, |p| p.id).into()))
}

#[derive(Deserialize, IntoParams)]
pub struct PagesQuery {
    /// Case-insensitive substring of the URL.
    pub url_contains: Option<String>,
}

/// Every URL of the website the crawler has seen.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/pages", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), PagesQuery, PageQuery),
    responses((status = 200, body = Paged<PageSummary>)))]
async fn list_pages(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    Query(f): Query<PagesQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<PageSummary>>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    if f.url_contains.as_ref().is_some_and(|u| u.len() > 500) {
        return Err(ApiError::BadRequest("url_contains is too long".into()));
    }
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = store::list_pages(&mut tx, website_id, f.url_contains.as_deref(), &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |p| p.id).into()))
}

/// Everything known about one page, for the person fixing it: its latest
/// snapshot and its open findings, most severe first, each with a
/// recommendation.
#[derive(Serialize, ToSchema)]
pub struct PageReport {
    pub page: PageSummary,
    pub latest_snapshot: Option<Snapshot>,
    pub open_findings: Vec<Finding>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/pages/{page_id}", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("page_id" = Uuid, Path)),
    responses((status = 200, body = PageReport), (status = 404)))]
async fn page_report(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<PageReport>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let page = store::get_page(&mut tx, id).await?;
    let latest_snapshot = match page.latest_snapshot_id {
        Some(sid) => Some(store::get_snapshot(&mut tx, sid).await?),
        None => None,
    };
    let filter = FindingFilter {
        status: Some("open".into()),
        page_id: Some(id),
        ..Default::default()
    };
    let mut open_findings = findings::list_findings(
        &mut tx,
        page.website_id,
        &filter,
        &seo_core::PageRequest::new(Some(200), None)
            .ok_or_else(|| ApiError::internal(anyhow::anyhow!("page size")))?,
    )
    .await?;
    open_findings.truncate(200);
    open_findings
        .sort_by_key(|f| std::cmp::Reverse(seo_db::findings::severity_weight(&f.severity)));
    Ok(Json(PageReport {
        page,
        latest_snapshot,
        open_findings,
    }))
}

/// Snapshot history of a page, newest first (at most 100).
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/pages/{page_id}/snapshots", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("page_id" = Uuid, Path)),
    responses((status = 200, body = Vec<Snapshot>)))]
async fn list_snapshots(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Vec<Snapshot>>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(store::list_snapshots(&mut tx, id).await?))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/snapshots/{snapshot_id}", tag = "crawls",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("snapshot_id" = Uuid, Path)),
    responses((status = 200, body = Snapshot), (status = 404)))]
async fn get_snapshot(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Snapshot>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(store::get_snapshot(&mut tx, id).await?))
}
