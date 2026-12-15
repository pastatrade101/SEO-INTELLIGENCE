//! Uptime/SSL/DNS/robots/sitemap/form monitors, incidents, notification channels
//! and maintenance windows.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use seo_auth::Permission;
use seo_core::{validate, Page};
use seo_db::audit::Actor;
use seo_db::incidents::{
    self as inc, Channel, Incident, IncidentEvent, IncidentFilter, MaintenanceWindow, NewChannel,
    Notification,
};
use seo_db::monitoring::{self as mon, Monitor, MonitorCheck, MonitorUpdate, NewMonitor};
use seo_db::TenantTx;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use utoipa::{IntoParams, ToSchema};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;
use uuid::Uuid;

use crate::error::{ApiError, ApiResult, Validator};
use crate::extract::{Org, PageParams, PageQuery, ReqId};
use crate::routes::{audit, Paged};
use crate::AppState;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(create_monitor, list_monitors))
        .routes(routes!(get_monitor, update_monitor, delete_monitor))
        .routes(routes!(list_checks))
        .routes(routes!(list_incidents))
        .routes(routes!(get_incident))
        .routes(routes!(acknowledge_incident))
        .routes(routes!(resolve_incident))
        .routes(routes!(create_channel, list_channels))
        .routes(routes!(update_channel, delete_channel))
        .routes(routes!(create_window, list_windows))
        .routes(routes!(delete_window))
}

const KINDS: &[&str] = &["http", "ssl", "dns", "robots", "sitemap", "form", "submit"];

/// Longest interval: a day, or a week for test messages.
fn max_interval(kind: &str) -> i32 {
    if kind == "submit" {
        604_800
    } else {
        86_400
    }
}
const ALERT_SEVERITIES: &[&str] = &["info", "warning", "critical"];

// ------------------------------------------------------------------ monitors

/// Checks the config for the monitor kind; returns the normalized config.
fn monitor_config(v: &mut Validator, kind: &str, config: Option<Value>) -> Value {
    let config = config.unwrap_or_else(|| json!({}));
    if !config.is_object() {
        v.fail("config", "must be an object");
        return json!({});
    }
    let check = match kind {
        "http" => serde_json::from_value::<HttpCfg>(config.clone())
            .map_err(|e| e.to_string())
            .and_then(|c| c.check()),
        "ssl" => serde_json::from_value::<SslCfg>(config.clone())
            .map_err(|e| e.to_string())
            .and_then(|c| c.check()),
        "dns" => serde_json::from_value::<DnsCfg>(config.clone())
            .map_err(|e| e.to_string())
            .and_then(|c| c.check()),
        "form" => serde_json::from_value::<FormCfg>(config.clone())
            .map_err(|e| e.to_string())
            .and_then(|c| c.check()),
        "submit" => serde_json::from_value::<SubmitCfg>(config.clone())
            .map_err(|e| e.to_string())
            .and_then(|c| c.check()),
        _ => {
            if config.as_object().is_some_and(|o| !o.is_empty()) {
                Err(format!("{kind} monitors take no options"))
            } else {
                Ok(())
            }
        }
    };
    if let Err(e) = check {
        v.fail("config", e);
    }
    config
}

/// Options of an `http` monitor.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct HttpCfg {
    /// Accepted status codes (default: any 2xx).
    #[serde(default)]
    expected_status: Vec<u16>,
    /// Text that must appear in the first 1 MiB of the body.
    #[serde(default)]
    must_contain: Option<String>,
    /// Slower responses count as degraded (default 5000).
    #[serde(default)]
    slow_ms: Option<u32>,
}

impl HttpCfg {
    fn check(self) -> Result<(), String> {
        if self.expected_status.len() > 20
            || self
                .expected_status
                .iter()
                .any(|s| !(100..=599).contains(s))
        {
            return Err("expected_status: at most 20 codes between 100 and 599".into());
        }
        if self
            .must_contain
            .as_ref()
            .is_some_and(|m| m.is_empty() || m.len() > 500)
        {
            return Err("must_contain: 1-500 characters".into());
        }
        if self.slow_ms.is_some_and(|ms| !(100..=60_000).contains(&ms)) {
            return Err("slow_ms: 100-60000".into());
        }
        Ok(())
    }
}

/// Options of an `ssl` monitor.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SslCfg {
    /// Degraded when the certificate expires within this many days (default 14).
    #[serde(default)]
    warn_days: Option<i64>,
    /// Default 443.
    #[serde(default)]
    port: Option<u16>,
}

impl SslCfg {
    fn check(self) -> Result<(), String> {
        if self.warn_days.is_some_and(|d| !(1..=90).contains(&d)) {
            return Err("warn_days: 1-90".into());
        }
        if self.port == Some(0) {
            return Err("port must be 1-65535".into());
        }
        Ok(())
    }
}

/// Options of a `dns` monitor.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct DnsCfg {
    /// Record types to watch (default A, AAAA, CNAME, MX, NS, TXT).
    #[serde(default)]
    record_types: Vec<String>,
}

impl DnsCfg {
    fn check(self) -> Result<(), String> {
        const OK: &[&str] = &["A", "AAAA", "CNAME", "MX", "NS", "TXT"];
        if self.record_types.iter().any(|t| !OK.contains(&t.as_str())) {
            return Err(format!("record_types must be among {}", OK.join(", ")));
        }
        Ok(())
    }
}

/// Options of a `form` monitor (a passive check: nothing is submitted).
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FormCfg {
    /// CSS selector of the form, e.g. `#contact-form` (default: the first
    /// form that has all the fields).
    #[serde(default)]
    selector: Option<String>,
    /// Names of the fields the form must still have (at most 40).
    #[serde(default)]
    fields: Vec<String>,
    /// Part of a booking widget's script address, e.g. `widget.bokun.io`:
    /// the script must be on the page and load.
    #[serde(default)]
    script: Option<String>,
    /// Do not visit the address the form sends to.
    #[serde(default)]
    #[allow(dead_code)] // read by the worker's check
    skip_action: bool,
}

impl FormCfg {
    fn check(self) -> Result<(), String> {
        if let Some(sel) = &self.selector {
            if sel.trim().is_empty() || sel.len() > 300 || scraper::Selector::parse(sel).is_err() {
                return Err("selector: a valid CSS selector of at most 300 characters".into());
            }
        }
        if self.fields.len() > 40
            || self
                .fields
                .iter()
                .any(|f| f.trim().is_empty() || f.len() > 200)
        {
            return Err("fields: at most 40 names of 1-200 characters".into());
        }
        if self
            .script
            .as_ref()
            .is_some_and(|t| t.trim().len() < 3 || t.len() > 500)
        {
            return Err("script: 3-500 characters".into());
        }
        Ok(())
    }
}

/// Options of a `submit` monitor: one clearly labelled test message through
/// the form, sent only with the client's written OK.
#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitCfg {
    /// The page the form is on (sent as Origin and Referer).
    #[serde(default)]
    page: Option<String>,
    /// `json` (default) or `form`.
    #[serde(default)]
    format: Option<String>,
    /// Field name -> value, 1-30 fields. `{ref}` becomes the run's reference,
    /// `{mailbox}` the monitor inbox's address.
    #[schema(value_type = Object)]
    fields: std::collections::BTreeMap<String, String>,
    /// `mailbox` (default: wait for the confirmation e-mail) or `none`.
    #[serde(default)]
    confirm: Option<String>,
    /// Seconds to wait for the confirmation e-mail, 60-1800 (default 600).
    #[serde(default)]
    wait_seconds: Option<u64>,
    /// The client's written OK.
    consent: SubmitConsent,
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SubmitConsent {
    /// Who agreed.
    agreed_by: String,
    /// The day they agreed, YYYY-MM-DD.
    agreed_on: String,
    /// How (e.g. "WhatsApp message").
    #[serde(default)]
    how: Option<String>,
}

impl SubmitCfg {
    fn check(self) -> Result<(), String> {
        if let Some(p) = &self.page {
            let ok = p.len() <= 500
                && url::Url::parse(p).is_ok_and(|u| matches!(u.scheme(), "http" | "https"));
            if !ok {
                return Err("page: an http(s) address of at most 500 characters".into());
            }
        }
        if self
            .format
            .as_deref()
            .is_some_and(|f| !matches!(f, "json" | "form"))
        {
            return Err("format: json or form".into());
        }
        if self
            .confirm
            .as_deref()
            .is_some_and(|c| !matches!(c, "mailbox" | "none"))
        {
            return Err("confirm: mailbox or none".into());
        }
        if self.wait_seconds.is_some_and(|w| !(60..=1800).contains(&w)) {
            return Err("wait_seconds: 60-1800".into());
        }
        let bad_name =
            |k: &String| k.trim().is_empty() || k.len() > 100 || k.chars().any(char::is_control);
        if self.fields.is_empty()
            || self.fields.len() > 30
            || self.fields.keys().any(bad_name)
            || self.fields.values().any(|v| v.len() > 2000)
        {
            return Err(
                "fields: 1-30 names of at most 100 characters, values of at most 2000".into(),
            );
        }
        let c = &self.consent;
        if c.agreed_by.trim().is_empty() || c.agreed_by.len() > 200 {
            return Err("consent.agreed_by: who agreed, 1-200 characters".into());
        }
        let today = Utc::now().date_naive();
        match chrono::NaiveDate::parse_from_str(&c.agreed_on, "%Y-%m-%d") {
            Ok(d) if d <= today => {}
            _ => {
                return Err(
                    "consent.agreed_on: the day they agreed, YYYY-MM-DD, not in the future".into(),
                )
            }
        }
        if c.how.as_ref().is_some_and(|h| h.len() > 300) {
            return Err("consent.how: at most 300 characters".into());
        }
        Ok(())
    }
}

/// The monitor's host must belong to the website (its primary domain, a
/// subdomain of it, or an attached domain), so monitors cannot be pointed at
/// unrelated third-party hosts.
async fn host_belongs(tx: &mut TenantTx, website_id: Uuid, host: &str) -> ApiResult<bool> {
    let ok: Option<bool> = sqlx::query_scalar(
        "SELECT $2 = w.primary_domain OR $2 LIKE '%.' || w.primary_domain
                OR EXISTS (SELECT 1 FROM website_domains d WHERE d.website_id = w.id AND d.hostname = $2)
         FROM websites w WHERE w.id = $1",
    )
    .bind(website_id)
    .bind(host)
    .fetch_optional(tx.conn())
    .await
    .map_err(ApiError::internal)?;
    ok.ok_or(ApiError::NotFound)
}

/// Validated target: a URL for http/robots/sitemap, a hostname for ssl/dns.
/// Returns (target, host).
fn monitor_target(v: &mut Validator, kind: &str, target: &str) -> Option<(String, String)> {
    match kind {
        "ssl" | "dns" => v
            .check(validate::hostname("target", target))
            .map(|h| (h.clone(), h)),
        _ => {
            let t = v.check(validate::base_url("target", target))?;
            match url::Url::parse(&t)
                .ok()
                .and_then(|u| u.host_str().map(str::to_string))
            {
                Some(h) => Some((t, h.to_ascii_lowercase())),
                None => {
                    v.fail("target", "is not a valid URL");
                    None
                }
            }
        }
    }
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateMonitor {
    /// `http`, `ssl`, `dns`, `robots`, `sitemap`, `form` or `submit` (a
    /// weekly test message, only with the client's written OK in its config).
    pub kind: String,
    pub name: String,
    /// URL for http/robots/sitemap/form monitors (e.g. `https://example.com/robots.txt`);
    /// hostname for ssl/dns monitors. Must belong to the website.
    pub target: String,
    /// Kind-specific options: see HttpCfg, SslCfg, DnsCfg, FormCfg, SubmitCfg.
    #[schema(value_type = Option<Object>)]
    pub config: Option<Value>,
    /// 60-86400 (default 300); up to 604800 for `submit`.
    pub interval_seconds: Option<i32>,
    /// Consecutive failures before the monitor is down, 1-10 (default 2).
    pub failure_threshold: Option<i32>,
    /// When the first check runs, within the next 8 days (default now).
    /// Form checks and test messages keep this time of day (and weekday).
    pub first_check_at: Option<DateTime<Utc>>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/websites/{website_id}/monitors", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    request_body = CreateMonitor, responses((status = 201, body = Monitor), (status = 404), (status = 422)))]
async fn create_monitor(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<CreateMonitor>,
) -> ApiResult<(StatusCode, Json<Monitor>)> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut v = Validator::default();
    if !KINDS.contains(&req.kind.as_str()) {
        v.fail("kind", format!("must be one of {}", KINDS.join(", ")));
    }
    let name = v.check(validate::name("name", &req.name, 200));
    let target = monitor_target(&mut v, &req.kind, &req.target);
    let config = monitor_config(&mut v, &req.kind, req.config);
    let interval = req.interval_seconds.unwrap_or(300);
    if !(60..=max_interval(&req.kind)).contains(&interval) {
        v.fail(
            "interval_seconds",
            format!("must be 60-{}", max_interval(&req.kind)),
        );
    }
    let threshold = req.failure_threshold.unwrap_or(2);
    if !(1..=10).contains(&threshold) {
        v.fail("failure_threshold", "must be 1-10");
    }
    let now = Utc::now();
    if req
        .first_check_at
        .is_some_and(|t| t < now - ChronoDuration::hours(1) || t > now + ChronoDuration::days(8))
    {
        v.fail("first_check_at", "must be within the next 8 days");
    }
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    if let Some((_, host)) = &target {
        if !host_belongs(&mut tx, website_id, host).await? {
            v.fail(
                "target",
                "host must be the website's domain, a subdomain of it, or an attached domain",
            );
        }
    }
    v.finish()?;
    let (name, (target, _)) = (name.unwrap_or_default(), target.unwrap_or_default());
    let m = mon::create_monitor(
        &mut tx,
        &NewMonitor {
            website_id,
            kind: &req.kind,
            name: &name,
            target: &target,
            config: &config,
            interval_seconds: interval,
            failure_threshold: threshold,
            first_check_at: req.first_check_at,
        },
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "monitor.create",
        Some("monitor"),
        Some(m.id),
        json!({"website_id": website_id, "kind": m.kind, "target": m.target}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(m)))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/websites/{website_id}/monitors", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("website_id" = Uuid, Path)),
    responses((status = 200, body = Vec<Monitor>)))]
async fn list_monitors(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Vec<Monitor>>> {
    let Path((_, website_id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(mon::list_monitors(&mut tx, website_id).await?))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/monitors/{monitor_id}", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("monitor_id" = Uuid, Path)),
    responses((status = 200, body = Monitor), (status = 404)))]
async fn get_monitor(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Monitor>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(mon::get_monitor(&mut tx, id).await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateMonitor {
    pub name: Option<String>,
    pub enabled: Option<bool>,
    pub interval_seconds: Option<i32>,
    pub failure_threshold: Option<i32>,
    #[schema(value_type = Option<Object>)]
    pub config: Option<Value>,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/monitors/{monitor_id}", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("monitor_id" = Uuid, Path)),
    request_body = UpdateMonitor, responses((status = 200, body = Monitor), (status = 404), (status = 422)))]
async fn update_monitor(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateMonitor>,
) -> ApiResult<Json<Monitor>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let current = mon::get_monitor(&mut tx, id).await?;
    let mut v = Validator::default();
    let name = req
        .name
        .as_deref()
        .and_then(|n| v.check(validate::name("name", n, 200)));
    let max = max_interval(&current.kind);
    if req
        .interval_seconds
        .is_some_and(|i| !(60..=max).contains(&i))
    {
        v.fail("interval_seconds", format!("must be 60-{max}"));
    }
    if req
        .failure_threshold
        .is_some_and(|t| !(1..=10).contains(&t))
    {
        v.fail("failure_threshold", "must be 1-10");
    }
    let config = req
        .config
        .map(|c| monitor_config(&mut v, &current.kind, Some(c)));
    v.finish()?;
    let m = mon::update_monitor(
        &mut tx,
        id,
        &MonitorUpdate {
            name,
            enabled: req.enabled,
            interval_seconds: req.interval_seconds,
            failure_threshold: req.failure_threshold,
            config,
        },
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "monitor.update",
        Some("monitor"),
        Some(id),
        json!({"enabled": m.enabled}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(m))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/monitors/{monitor_id}", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("monitor_id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
async fn delete_monitor(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    mon::delete_monitor(&mut tx, id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "monitor.delete",
        Some("monitor"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Check history of a monitor, newest first.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/monitors/{monitor_id}/checks", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("monitor_id" = Uuid, Path), PageQuery),
    responses((status = 200, body = Paged<MonitorCheck>)))]
async fn list_checks(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
    q: PageParams,
) -> ApiResult<Json<Paged<MonitorCheck>>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = mon::list_checks(&mut tx, id, &page).await?;
    Ok(Json(Page::from_rows(rows, &page, |c| c.id).into()))
}

// ----------------------------------------------------------------- incidents

#[derive(Deserialize, IntoParams)]
pub struct IncidentQuery {
    /// open, acknowledged or resolved.
    pub status: Option<String>,
    pub website_id: Option<Uuid>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/incidents", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), IncidentQuery, PageQuery),
    responses((status = 200, body = Paged<Incident>)))]
async fn list_incidents(
    State(s): State<AppState>,
    Org(a): Org,
    Query(f): Query<IncidentQuery>,
    q: PageParams,
) -> ApiResult<Json<Paged<Incident>>> {
    a.require(Permission::ProjectsRead)?;
    if f.status
        .as_deref()
        .is_some_and(|st| !["open", "acknowledged", "resolved"].contains(&st))
    {
        return Err(ApiError::BadRequest(
            "status must be one of open, acknowledged, resolved".into(),
        ));
    }
    let page = q.page()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let rows = inc::list_incidents(
        &mut tx,
        &IncidentFilter {
            status: f.status,
            website_id: f.website_id,
        },
        &page,
    )
    .await?;
    Ok(Json(Page::from_rows(rows, &page, |i| i.id).into()))
}

#[derive(Serialize, ToSchema)]
pub struct IncidentDetail {
    #[serde(flatten)]
    pub incident: Incident,
    pub events: Vec<IncidentEvent>,
    /// Every delivery attempt, including suppressed and failed ones.
    pub notifications: Vec<Notification>,
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/incidents/{incident_id}", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("incident_id" = Uuid, Path)),
    responses((status = 200, body = IncidentDetail), (status = 404)))]
async fn get_incident(
    State(s): State<AppState>,
    Org(a): Org,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<IncidentDetail>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let incident = inc::get_incident(&mut tx, id).await?;
    let events = inc::incident_events(&mut tx, id).await?;
    let notifications = inc::incident_notifications(&mut tx, id).await?;
    Ok(Json(IncidentDetail {
        incident,
        events,
        notifications,
    }))
}

/// Acknowledge: someone is on it. Stops reminders; recovery still notifies.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/incidents/{incident_id}/acknowledge", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("incident_id" = Uuid, Path)),
    responses((status = 200, body = Incident), (status = 404), (status = 409)))]
async fn acknowledge_incident(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<Json<Incident>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let i = inc::acknowledge(&mut tx, id, a.user_id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "incident.acknowledge",
        Some("incident"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(i))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ResolveIncident {
    /// What was done (1-1000 characters).
    pub note: String,
}

/// Close an incident by hand. If the problem persists, the next failing
/// check opens a new incident.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/incidents/{incident_id}/resolve", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("incident_id" = Uuid, Path)),
    request_body = ResolveIncident, responses((status = 200, body = Incident), (status = 404), (status = 409)))]
async fn resolve_incident(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<ResolveIncident>,
) -> ApiResult<Json<Incident>> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let note = req.note.trim();
    if note.is_empty() || note.chars().count() > 1000 {
        return Err(ApiError::BadRequest(
            "note must be 1-1000 characters".into(),
        ));
    }
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let i = inc::resolve_manually(&mut tx, id, a.user_id, note).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "incident.resolve",
        Some("incident"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(i))
}

// ------------------------------------------------------------------ channels

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateChannel {
    pub name: String,
    /// `email` or `webhook`.
    pub kind: String,
    /// email: recipient addresses (1-20).
    #[serde(default)]
    pub recipients: Vec<String>,
    /// webhook: an https URL that receives signed JSON POSTs.
    pub url: Option<String>,
    /// `info`, `warning` or `critical` (default `warning`).
    pub min_severity: Option<String>,
    /// Re-notify every N minutes while an incident stays unacknowledged, 5-10080.
    pub remind_after_minutes: Option<i32>,
}

#[derive(Serialize, ToSchema)]
pub struct CreatedChannel {
    #[serde(flatten)]
    pub channel: Channel,
    /// webhook only: the signing secret. Shown once; store it now. Verify
    /// `X-SEO-Signature: v1=<hex HMAC-SHA256(secret, "<X-SEO-Timestamp>.<body>")>`.
    pub signing_secret: Option<String>,
}

#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/notification-channels", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path)),
    request_body = CreateChannel, responses((status = 201, body = CreatedChannel), (status = 422)))]
async fn create_channel(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    Json(req): Json<CreateChannel>,
) -> ApiResult<(StatusCode, Json<CreatedChannel>)> {
    a.require(Permission::OrgManage)?;
    let mut v = Validator::default();
    let name = v
        .check(validate::name("name", &req.name, 200))
        .unwrap_or_default();
    let min_severity = req.min_severity.clone().unwrap_or_else(|| "warning".into());
    if !ALERT_SEVERITIES.contains(&min_severity.as_str()) {
        v.fail("min_severity", "must be info, warning or critical");
    }
    if req
        .remind_after_minutes
        .is_some_and(|m| !(5..=10_080).contains(&m))
    {
        v.fail("remind_after_minutes", "must be 5-10080");
    }
    let config = match req.kind.as_str() {
        "email" => {
            if !s.email_enabled {
                return Err(ApiError::Unprocessable(
                    "e-mail delivery is not configured on this server (SEO_SMTP_URL / SEO_SMTP_FROM)".into(),
                ));
            }
            if req.url.is_some() {
                v.fail("url", "only for webhook channels");
            }
            if req.recipients.is_empty() || req.recipients.len() > 20 {
                v.fail("recipients", "1-20 addresses");
            }
            let list: Vec<String> = req
                .recipients
                .iter()
                .filter_map(|r| v.check(validate::email("recipients", r)))
                .collect();
            json!({"recipients": list})
        }
        "webhook" => {
            if !req.recipients.is_empty() {
                v.fail("recipients", "only for email channels");
            }
            match req.url.as_deref() {
                Some(u) if u.trim().starts_with("https://") => {
                    let u = v.check(validate::base_url("url", u)).unwrap_or_default();
                    json!({"url": u})
                }
                _ => {
                    v.fail("url", "an https:// URL is required");
                    json!({})
                }
            }
        }
        _ => {
            v.fail("kind", "must be email or webhook");
            json!({})
        }
    };
    v.finish()?;
    let id = Uuid::now_v7();
    let (secret, ciphertext) = if req.kind == "webhook" {
        let secret = seo_security::generate_token("whsec");
        let ct = seo_security::encrypt(
            s.keys.current.key.expose(),
            secret.as_bytes(),
            id.as_bytes(),
        )
        .map_err(ApiError::internal)?;
        (Some(secret), Some(ct))
    } else {
        (None, None)
    };
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let channel = inc::create_channel(
        &mut tx,
        &NewChannel {
            id,
            name: &name,
            kind: &req.kind,
            config: &config,
            secret_ciphertext: ciphertext.as_deref(),
            encryption_key_id: ciphertext.as_ref().map(|_| s.keys.current.id.as_str()),
            min_severity: &min_severity,
            remind_after_minutes: req.remind_after_minutes,
        },
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "notification_channel.create",
        Some("notification_channel"),
        Some(id),
        json!({"kind": req.kind}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((
        StatusCode::CREATED,
        Json(CreatedChannel {
            channel,
            signing_secret: secret,
        }),
    ))
}

#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/notification-channels", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<Channel>)))]
async fn list_channels(State(s): State<AppState>, Org(a): Org) -> ApiResult<Json<Vec<Channel>>> {
    a.require(Permission::OrgRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(inc::list_channels(&mut tx).await?))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct UpdateChannel {
    pub enabled: bool,
}

#[utoipa::path(patch, path = "/api/v1/orgs/{org_id}/notification-channels/{channel_id}", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("channel_id" = Uuid, Path)),
    request_body = UpdateChannel, responses((status = 200, body = Channel), (status = 404)))]
async fn update_channel(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
    Json(req): Json<UpdateChannel>,
) -> ApiResult<Json<Channel>> {
    let Path((_, id)) = path;
    a.require(Permission::OrgManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    let c = inc::set_channel_enabled(&mut tx, id, req.enabled).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "notification_channel.update",
        Some("notification_channel"),
        Some(id),
        json!({"enabled": req.enabled}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(c))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/notification-channels/{channel_id}", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("channel_id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
async fn delete_channel(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, id)) = path;
    a.require(Permission::OrgManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    inc::delete_channel(&mut tx, id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "notification_channel.delete",
        Some("notification_channel"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ------------------------------------------------------- maintenance windows

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateWindow {
    /// Limit to one website; omit for the whole organization.
    pub website_id: Option<Uuid>,
    pub starts_at: DateTime<Utc>,
    /// After `starts_at`, at most 7 days later.
    pub ends_at: DateTime<Utc>,
    pub reason: String,
}

/// During a maintenance window incidents are still recorded, but their
/// notifications are suppressed.
#[utoipa::path(post, path = "/api/v1/orgs/{org_id}/maintenance-windows", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path)),
    request_body = CreateWindow, responses((status = 201, body = MaintenanceWindow), (status = 422)))]
async fn create_window(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    Json(req): Json<CreateWindow>,
) -> ApiResult<(StatusCode, Json<MaintenanceWindow>)> {
    a.require(Permission::ProjectsManage)?;
    let mut v = Validator::default();
    if req.ends_at <= req.starts_at {
        v.fail("ends_at", "must be after starts_at");
    } else if req.ends_at - req.starts_at > ChronoDuration::days(7) {
        v.fail("ends_at", "a window can last at most 7 days");
    }
    if req.ends_at <= Utc::now() {
        v.fail("ends_at", "must be in the future");
    }
    let reason = v
        .check(validate::name("reason", &req.reason, 500))
        .unwrap_or_default();
    v.finish()?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    if let Some(w) = req.website_id {
        seo_db::hierarchy::get_website(&mut tx, w).await?;
    }
    let w = inc::create_window(
        &mut tx,
        req.website_id,
        req.starts_at,
        req.ends_at,
        &reason,
        a.user_id,
    )
    .await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "maintenance_window.create",
        Some("maintenance_window"),
        Some(w.id),
        json!({"website_id": req.website_id, "starts_at": w.starts_at, "ends_at": w.ends_at}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(w)))
}

/// Current and upcoming windows.
#[utoipa::path(get, path = "/api/v1/orgs/{org_id}/maintenance-windows", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path)), responses((status = 200, body = Vec<MaintenanceWindow>)))]
async fn list_windows(
    State(s): State<AppState>,
    Org(a): Org,
) -> ApiResult<Json<Vec<MaintenanceWindow>>> {
    a.require(Permission::ProjectsRead)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    Ok(Json(inc::list_windows(&mut tx).await?))
}

#[utoipa::path(delete, path = "/api/v1/orgs/{org_id}/maintenance-windows/{window_id}", tag = "monitoring",
    security(("session" = [])), params(("org_id" = Uuid, Path), ("window_id" = Uuid, Path)),
    responses((status = 204), (status = 404)))]
async fn delete_window(
    State(s): State<AppState>,
    Org(a): Org,
    ReqId(rid): ReqId,
    path: Path<(Uuid, Uuid)>,
) -> ApiResult<StatusCode> {
    let Path((_, id)) = path;
    a.require(Permission::ProjectsManage)?;
    let mut tx = TenantTx::begin(&s.pool, a.org_id).await?;
    inc::delete_window(&mut tx, id).await?;
    audit(
        tx.conn(),
        Some(a.org_id),
        Actor::User(a.user_id),
        "maintenance_window.delete",
        Some("maintenance_window"),
        Some(id),
        json!({}),
        &rid,
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
