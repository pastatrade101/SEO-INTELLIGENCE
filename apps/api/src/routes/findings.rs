//! Findings, the prioritized action plan, the website report and internal
//! link suggestions: the parts a site owner uses to decide what to fix.

use axum::extract::{Path, Query, State};
use axum::Json;
use seo_auth::Permission;
use seo_core::Page;
use seo_db::audit::Actor;
use seo_db::crawls::{self as crawls, Crawl};
use seo_db::findings::{
    self as store, ActionItem, Finding, FindingEvent, FindingFilter, LinkOpportunity, SeverityCount,
};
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
        .routes(routes!(list_findings))
        .routes(routes!(get_finding, update_finding))
        .routes(routes!(action_plan))
        .routes(routes!(website_report))
        .routes(routes!(full_report))
        .routes(routes!(list_opportunities))
        .routes(routes!(update_opportunity))
}

const STATUSES: &[&str] = &["open", "resolved", "ignored"];
const SEVERITIES: &[&str] = &["critical", "high", "medium", "low", "info"];

fn one_of(field: &str, v: &Option<String>, allowed: &[&str]) -> ApiResult<()> {
    match v {
        Some(x) if !allowed.contains(&x.as_str()) => Err(ApiError::BadRequest(format!(
            "{field} must be one of {}",
            allowed.join(", ")
        ))),
        _ => Ok(()),
    }
}

#[derive(Deserialize, IntoParams)]
pub struct FindingQuery {
    /// open, resolved or ignored.
    pub status: Option<String>,
    /// critical, high, medium, low or info.
    pub severity: Option<String>,
    pub category: Option<String>,
    pub rule_id: Option<String>,
    pub page_id: Option<Uuid>,
}

/// Findings of a website. Each one carries evidence, a plain-language
/// recommendation, effort and expected impact, and is classified as a
/// confirmed error, best practice, heuristic or experimental opportunity.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/findings", tag = "findings",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), FindingQuery, PageQuery),
    responses((status = 200, body = Paged<Finding>)))]
async fn list_findings(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    Query(f): Query<FindingQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<Finding>>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    one_of("status", &f.status, STATUSES)?;
    one_of("severity", &f.severity, SEVERITIES)?;
    if [&f.category, &f.rule_id]
        .iter()
        .any(|v| v.as_ref().is_some_and(|s| s.len() > 100))
    {
        return Err(ApiError::BadRequest("filter value is too long".into()));
    }
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let filter = FindingFilter {
        status: f.status,
        severity: f.severity,
        category: f.category,
        rule_id: f.rule_id,
        page_id: f.page_id,
    };
    let rows = store::list_findings(&mut tx, website_id, &filter, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |x| x.id).into()))
}

#[derive(Serialize, ToSchema)]
pub struct FindingDetail {
    #[serde(flatten)]
    pub finding: Finding,
    /// Lifecycle: opened, resolved (verified by a crawl), regressed,
    /// ignored, reopened.
    pub history: Vec<FindingEvent>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/findings/{finding_id}", tag = "findings",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("finding_id" = Uuid, Path)),
    responses((status = 200, body = FindingDetail), (status = 404)))]
async fn get_finding(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<FindingDetail>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let finding = store::get_finding(&mut tx, id).await?;
    let history = store::finding_events(&mut tx, id).await?;
    Ok(Json(FindingDetail { finding, history }))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateFinding {
    /// `ignored` (accepted risk / not applicable) or `open`. A finding is
    /// only marked resolved by a crawl that confirms the fix.
    pub status: String,
    /// Why, for the record (max 1000 characters).
    pub note: Option<String>,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/findings/{finding_id}", tag = "findings",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("finding_id" = Uuid, Path)),
    request_body = UpdateFinding, responses((status = 200, body = Finding), (status = 404), (status = 422)))]
async fn update_finding(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateFinding>,
) -> ApiResult<Json<Finding>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    if !matches!(req.status.as_str(), "ignored" | "open") {
        return Err(ApiError::Unprocessable(
            "status must be ignored or open; resolution is confirmed by the next crawl".into(),
        ));
    }
    let note = req.note.as_deref().map(str::trim).filter(|n| !n.is_empty());
    if note.is_some_and(|n| n.chars().count() > 1000) {
        return Err(ApiError::BadRequest(
            "note must be at most 1000 characters".into(),
        ));
    }
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let finding = store::set_status(&mut tx, id, &req.status, note, a.user_id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "finding.set_status",
        Some("finding"),
        Some(id),
        json!({"status": req.status}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(finding))
}

#[derive(Deserialize, IntoParams)]
pub struct PlanQuery {
    /// Number of actions, 1-100 (default 20).
    pub limit: Option<u32>,
}

/// "Fix these first": open findings grouped by rule and ranked by severity,
/// confidence and how many pages are affected, relative to the effort.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/action-plan", tag = "findings",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), PlanQuery),
    responses((status = 200, body = Vec<ActionItem>)))]
async fn action_plan(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    Query(q): Query<PlanQuery>,
) -> ApiResult<Json<Vec<ActionItem>>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    let limit = i64::from(q.limit.unwrap_or(20).clamp(1, 100));
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let mut plan = store::action_plan(&mut tx, website_id, limit).await?;
    seo_report::name_actions(&mut plan);
    Ok(Json(plan))
}

/// One-page overview of a website's health for its owner.
#[derive(Serialize, ToSchema)]
pub struct WebsiteReport {
    /// The most recent crawl, if any. Its `analysis` summarizes what changed.
    pub latest_crawl: Option<Crawl>,
    /// The most recent crawl that completed analysis; findings reflect it.
    pub last_analysed_crawl: Option<Crawl>,
    /// Open findings per severity.
    pub open_by_severity: Vec<SeverityCount>,
    /// The ten most valuable fixes.
    pub top_actions: Vec<ActionItem>,
    /// Plain statement of what the numbers are based on.
    pub basis: String,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/report", tag = "findings",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    responses((status = 200, body = WebsiteReport), (status = 404)))]
async fn website_report(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<WebsiteReport>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    // 404 for a website outside this organization (RLS hides it).
    seo_db::hierarchy::get_website(&mut tx, website_id).await?;
    let latest_crawl = crawls::latest_crawl(tx.conn(), website_id).await?;
    let last_analysed_crawl = crawls::latest_analysed_crawl(tx.conn(), website_id).await?;
    let open_by_severity = store::open_counts(&mut tx, website_id).await?;
    let mut top_actions = store::action_plan(&mut tx, website_id, 10).await?;
    seo_report::name_actions(&mut top_actions);
    let basis = match &last_analysed_crawl {
        Some(c) => format!(
            "Findings come from the crawl of {} ({} pages fetched){}. They are checks of what the crawler \
             observed, not ranking or traffic data.",
            c.finished_at.unwrap_or(c.created_at).format("%Y-%m-%d %H:%M UTC"),
            c.pages_crawled,
            match c.stop_reason.as_deref() {
                Some("page_budget") => ", which stopped at the page budget, so some pages were not checked",
                Some("time_budget") => ", which stopped at its time limit, so some pages were not checked",
                Some(_) => ", which did not cover the whole site",
                None => "",
            }
        ),
        None => "No crawl has been analysed yet; start a crawl to get findings.".into(),
    };
    Ok(Json(WebsiteReport {
        latest_crawl,
        last_analysed_crawl,
        open_by_severity,
        top_actions,
        basis,
    }))
}

#[derive(Deserialize, IntoParams)]
pub struct OpportunityQuery {
    /// open, accepted or dismissed.
    pub status: Option<String>,
}

/// Suggested internal links: a page that mentions another page's topic but
/// does not link to it. Suggestions only; nothing is changed on the website.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/link-opportunities", tag = "findings",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), OpportunityQuery, PageQuery),
    responses((status = 200, body = Paged<LinkOpportunity>)))]
async fn list_opportunities(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    Query(f): Query<OpportunityQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<LinkOpportunity>>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    one_of("status", &f.status, &["open", "accepted", "dismissed"])?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = store::list_opportunities(&mut tx, website_id, f.status.as_deref(), &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |x| x.id).into()))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateOpportunity {
    /// `accepted` (you will add the link), `dismissed` or `open`.
    pub status: String,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/link-opportunities/{opportunity_id}", tag = "findings",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("opportunity_id" = Uuid, Path)),
    request_body = UpdateOpportunity, responses((status = 200, body = LinkOpportunity), (status = 404)))]
async fn update_opportunity(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateOpportunity>,
) -> ApiResult<Json<LinkOpportunity>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    one_of(
        "status",
        &Some(req.status.clone()),
        &["open", "accepted", "dismissed"],
    )?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let o = store::set_opportunity_status(&mut tx, id, &req.status).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "link_opportunity.set_status",
        Some("link_opportunity"),
        Some(id),
        json!({"status": req.status}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(o))
}

#[derive(Deserialize, IntoParams)]
pub struct FullReportQuery {
    /// `json` (default), `html` (self-contained, printable), `markdown` or
    /// `pdf` (A4, always sent as a file download).
    pub format: Option<String>,
    /// html/markdown: send as a file download.
    #[serde(default)]
    pub download: bool,
    /// UTC offset used to print times, such as `+03:00` or `-05:30`.
    /// Defaults to UTC. Stored data stays in UTC.
    pub tz: Option<String>,
    /// pdf: name printed in the header (default "SEO Check").
    pub brand_name: Option<String>,
    /// pdf: http(s) link printed in the footer.
    pub brand_url: Option<String>,
    /// pdf: accent colour as `#rrggbb`.
    pub brand_accent: Option<String>,
    /// html/markdown/pdf: http(s) link to the full findings online, printed
    /// next to the issue list. Anything that is not http(s) is ignored.
    pub details_url: Option<String>,
}

/// Locks the HTML report down: no scripts, no remote loads, no forms, no
/// framing. Crawled text in it is untrusted.
const REPORT_CSP: &str = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; base-uri 'none'; \
                          form-action 'none'; frame-ancestors 'none'; sandbox allow-popups allow-popups-to-escape-sandbox";

/// The complete website report: summary and headline, basis and
/// limitations, ranked action plan and quick wins, changes since the
/// previous crawl, issues by area, worst pages, crawl coverage and response
/// times, internal linking and suggestions, monitoring and incidents, trend.
/// Built from stored data only; generating it fetches nothing.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/report/full", tag = "findings",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path), FullReportQuery),
    responses((status = 200, body = seo_report::SiteReport, description = "JSON, or text/html / text/markdown / application/pdf per `format`"),
              (status = 400, description = "Unknown format or invalid `tz`"),
              (status = 404)))]
async fn full_report(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    Query(q): Query<FullReportQuery>,
) -> ApiResult<axum::response::Response> {
    use axum::http::header;
    use axum::response::IntoResponse;
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    let format = q.format.as_deref().unwrap_or("json");
    if !matches!(format, "json" | "html" | "markdown" | "pdf" | "csv") {
        return Err(ApiError::BadRequest(
            "format must be json, html, markdown, pdf or csv".into(),
        ));
    }
    let zone = match q.tz.as_deref() {
        None | Some("") => seo_report::DisplayZone::default(),
        Some(t) => seo_report::DisplayZone::parse(t)
            .ok_or_else(|| ApiError::BadRequest("tz must be a UTC offset such as +03:00".into()))?,
    };
    let brand = seo_report::pdf::Brand::new(
        q.brand_name.as_deref().unwrap_or("SEO Check"),
        q.brand_url.as_deref(),
        q.brand_accent.as_deref().filter(|x| !x.is_empty()),
    )
    .ok_or_else(|| ApiError::BadRequest("brand_accent must be a colour such as #0f5f58".into()))?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let mut report = seo_report::generate(&mut tx, website_id, chrono::Utc::now()).await?;
    report.timezone = zone;
    report.details_url = q.details_url.as_deref().and_then(seo_report::safe_link);
    let mut all_findings = Vec::new();
    if format == "csv" {
        let mut page = seo_core::PageRequest::first(200);
        loop {
            let mut rows =
                store::list_findings(&mut tx, website_id, &FindingFilter::default(), &page).await?;
            let more = rows.len() > page.limit as usize;
            if more {
                rows.truncate(page.limit as usize);
            }
            if let Some(last) = rows.last() {
                page.after = Some(seo_core::Cursor(last.id));
            }
            all_findings.extend(rows);
            if !more {
                break;
            }
        }
    }
    drop(tx);
    let file = |ext: &str| {
        let domain: String = report
            .website
            .primary_domain
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        format!(
            "attachment; filename=\"seo-report-{domain}-{}.{ext}\"",
            report.generated_at.format("%Y%m%d")
        )
    };
    Ok(match format {
        "csv" => {
            let mut res = (
                [(header::CONTENT_TYPE, "text/csv; charset=utf-8")],
                seo_report::csv::render(&all_findings),
            )
                .into_response();
            if let Ok(v) = file("csv").parse() {
                res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
            }
            res.headers_mut().insert(
                header::CACHE_CONTROL,
                header::HeaderValue::from_static("private, no-store"),
            );
            res
        }
        "html" => {
            let mut res = (
                [
                    (header::CONTENT_TYPE, "text/html; charset=utf-8".to_string()),
                    (header::CONTENT_SECURITY_POLICY, REPORT_CSP.to_string()),
                ],
                seo_report::html::render(&report),
            )
                .into_response();
            if q.download {
                if let Ok(v) = file("html").parse() {
                    res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
                }
            }
            res
        }
        "pdf" => {
            let mut res = (
                [(header::CONTENT_TYPE, "application/pdf")],
                seo_report::pdf::render_branded(&report, &brand),
            )
                .into_response();
            if let Ok(v) = file("pdf").parse() {
                res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
            }
            res
        }
        "markdown" => {
            let mut res = (
                [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
                seo_report::markdown::render(&report),
            )
                .into_response();
            if q.download {
                if let Ok(v) = file("md").parse() {
                    res.headers_mut().insert(header::CONTENT_DISPOSITION, v);
                }
            }
            res
        }
        _ => Json(report).into_response(),
    })
}
