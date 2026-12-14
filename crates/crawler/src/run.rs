//! The crawl runner: executes one crawl from the database frontier.
//!
//! The frontier lives in `crawl_pages`, so a crawl survives worker crashes
//! (URLs left `fetching` are re-queued on restart), can be paused and
//! resumed, and its progress is visible to the API while it runs.
//!
//! Order of work: robots.txt → sitemaps and HTTPS check (first run only) →
//! pages in priority order → status checks for images and external links.
//! Analysis of the result is done by the caller (see `seo-audit`).

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::StreamExt;
use seo_db::crawls::{
    self as store, Crawl, Discovered, FetchRecord, FrontierItem, LinkRow, SnapshotData,
};
use seo_fetch::{FetchError, Fetcher, RequestOptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use tokio::sync::{Mutex, Semaphore};
use tokio_util::sync::CancellationToken;
use url::Url;
use uuid::Uuid;

use crate::html::{self, PageData};
use crate::robots::{RobotsOutcome, RobotsPolicy};
use crate::sitemap::{self, Sitemap};
use crate::urls::{self, Scope, UrlRules};

/// Crawl settings captured when the crawl is created (`crawls.config`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CrawlSettings {
    pub start_url: String,
    pub scope_hosts: Vec<String>,
    pub max_pages: u32,
    pub max_depth: u32,
    pub concurrency_per_host: u32,
    pub min_delay_ms: u32,
    /// Render a bounded sample in an isolated browser after fetching raw HTML.
    #[serde(default)]
    pub render_javascript: bool,
    pub keep_query_params: Vec<String>,
    #[serde(default = "yes")]
    pub check_external_links: bool,
    #[serde(default = "d_resource_checks")]
    pub max_resource_checks: u32,
    /// Extra attempts for a page that answers 429 or a 5xx, or fails with a
    /// transient network error (timeout, connection reset). 0 disables
    /// retries. Every attempt is kept as an observation.
    #[serde(default = "d_max_retries")]
    pub max_retries: u32,
    /// Wait before the first retry; it doubles on each further retry. A
    /// longer `Retry-After` from the server wins (capped at 30 s).
    #[serde(default = "d_retry_backoff")]
    pub retry_backoff_ms: u32,
    /// Per-request timeout. None uses [`DEFAULT_PAGE_TIMEOUT`] (20 s).
    #[serde(default)]
    pub request_timeout_ms: Option<u32>,
    /// Wall-clock limit for fetching pages in one run, in minutes. When it
    /// is reached no new page is started, pages in flight finish, and the
    /// crawl ends as partial (`stop_reason = "time_budget"`).
    #[serde(default = "d_max_minutes")]
    pub max_crawl_minutes: u32,
    /// Failed pages asked for once more after the page phase, one at a time
    /// (see [`Run::recheck_failed`]). 0 turns the recheck off; at most
    /// [`MAX_RECHECK_SAMPLE`].
    #[serde(default = "d_recheck_sample")]
    pub recheck_failed_sample: u32,
    /// Product tokens AI Answer Readiness evaluates against robots.txt.
    /// Empty uses the built-in list. Not used by the crawler itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ai_user_agents: Vec<String>,
}

fn yes() -> bool {
    true
}
fn d_resource_checks() -> u32 {
    1000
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
fn d_recheck_sample() -> u32 {
    5
}

/// Shared by every crawl in a worker process.
#[derive(Clone)]
pub struct CrawlerDeps {
    pub fetcher: Fetcher,
    /// Upper bound on concurrent requests across all crawls in the process.
    pub global: Arc<Semaphore>,
    /// One browser at a time across crawls in this worker.
    pub render_global: Arc<Semaphore>,
}

impl CrawlerDeps {
    pub fn new(fetcher: Fetcher, global_concurrency: usize) -> Self {
        Self {
            fetcher,
            global: Arc::new(Semaphore::new(global_concurrency.max(1))),
            render_global: Arc::new(Semaphore::new(1)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum RunOutcome {
    /// Every discovered URL (within budget) was processed.
    Completed,
    /// Stopped early but resumable: pause request, emergency stop or an
    /// interrupted job. The reason is stored in `stop_reason`.
    Paused(String),
    Cancelled,
    /// The crawl was not in a runnable state (already finished/paused).
    NotRunnable,
}

#[derive(Debug, thiserror::Error)]
pub enum CrawlError {
    #[error("database: {0}")]
    Db(#[from] seo_db::DbError),
    #[error("invalid crawl configuration: {0}")]
    Config(String),
}

/// Upper bound on configured retries per URL.
const MAX_RETRIES: u32 = 5;
/// Most requests one crawl keeps in flight to a site.
pub const MAX_PARALLEL: u32 = 16;
/// Closest spacing between request starts to one host, however many
/// requests run in parallel (unless the crawl sets no delay at all).
const MIN_SPACING: Duration = Duration::from_millis(100);
/// Page timeout when the crawl sets none.
const DEFAULT_PAGE_TIMEOUT: Duration = Duration::from_secs(20);
/// Most extra spacing the crawler adds by itself after throttling or a run
/// of server errors. A robots.txt crawl-delay can still ask for more.
const MAX_PENALTY: Duration = Duration::from_secs(5);
/// Server errors or network failures in a row, across URLs, after which a
/// host is treated as overloaded and requests to it are spaced out.
const OVERLOAD_STREAK: u32 = 8;
/// Retried URLs in a row that never recovered, after which retries to that
/// host are cut to one short retry: the errors are not temporary, and long
/// waits would only make the crawl slow.
const FRUITLESS_LIMIT: u32 = 5;
/// Time the image and link checks may use after the page phase when the
/// crawl's own time budget is already spent.
const RESOURCE_GRACE: Duration = Duration::from_secs(10 * 60);
/// Longest wait before a retry, whatever `Retry-After` asks for.
const MAX_RETRY_WAIT: Duration = Duration::from_secs(30);
const MAX_CRAWL_DELAY: Duration = Duration::from_secs(30);
const MAX_SITEMAP_FILES: usize = 50;
const SITEMAP_FETCH_BYTES: usize = 20 * 1024 * 1024;
/// Status checks of images and external links in flight at once. They go to
/// many different hosts, and the per-host gate still spaces requests to each.
const RESOURCE_CONCURRENCY: usize = 16;
/// Resources read from the database per round of status checks.
const RESOURCE_PAGE: i64 = 500;
/// Spacing between status checks to one host outside the crawl scope (image
/// CDNs, linked sites). HEAD requests carry no body, so this is lighter than
/// the page delay; it is never longer than the page delay.
const RESOURCE_DELAY: Duration = Duration::from_millis(100);
/// How often a running crawl reads its pause/cancel flags.
const CONTROL_INTERVAL: Duration = Duration::from_secs(1);
/// Most failed pages one crawl rechecks, whatever the configuration says.
pub const MAX_RECHECK_SAMPLE: u32 = 20;
/// Shortest quiet time before each recheck request (the crawl's own page
/// spacing and a robots.txt crawl-delay apply when they are longer).
const RECHECK_MIN_GAP: Duration = Duration::from_secs(2);
/// A page whose last answer asked for a longer `Retry-After` is not
/// rechecked: the crawl does not wait that long, and asking sooner would
/// ignore the server's request.
const RECHECK_MAX_RETRY_AFTER: Duration = Duration::from_secs(60);

/// How the outbound link and image checks ended.
enum ResourceEnd {
    /// Every check ran (or the worker is shutting down).
    Done,
    /// The time budget ran out first.
    TimeBudget,
    /// A person pressed Stop.
    Cancelled,
}
/// How the sequential recheck of failed pages ended.
#[derive(Debug, PartialEq, Eq)]
enum RecheckEnd {
    /// It ran, was off, had nothing to do, or stopped early (the reason is
    /// in the crawl's stats).
    Done,
    /// A person pressed Stop.
    Cancelled,
}

/// How often a running crawl saves its stats for the progress view.
const STATS_INTERVAL: Duration = Duration::from_secs(2);

/// Why the page pipeline stopped before the frontier was empty.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Interrupted,
    Cancelled,
    PauseRequested,
    Emergency,
}

impl Stop {
    /// Crawl status and stop reason stored for this stop.
    fn status_and_reason(self) -> (&'static str, &'static str) {
        match self {
            Stop::Interrupted => ("paused", "interrupted"),
            Stop::Cancelled => ("cancelled", "cancelled"),
            Stop::PauseRequested => ("paused", "pause_requested"),
            Stop::Emergency => ("paused", "emergency_stop"),
        }
    }
}

struct Run {
    deps: CrawlerDeps,
    pool: PgPool,
    crawl: Crawl,
    settings: CrawlSettings,
    scope: Scope,
    rules: UrlRules,
    robots: RobotsPolicy,
    delay: Duration,
    /// Next allowed request time per host.
    gates: Mutex<HashMap<String, Instant>>,
    dropped_params: std::sync::Mutex<HashMap<String, u64>>,
    trap_skips: AtomicU64,
    budget_hit: AtomicBool,
    /// Extra spacing per host after throttling or a run of server errors.
    penalties: std::sync::Mutex<HashMap<String, Duration>>,
    /// Error streaks and retry results per host.
    health: std::sync::Mutex<HashMap<String, HostHealth>>,
    /// robots.txt crawl-delay, kept in full whatever the parallelism.
    robots_delay: Duration,
    /// Hosts whose retries were cut to one (see FRUITLESS_LIMIT).
    retries_reduced: AtomicU64,
    /// The site's retries were already counted as cut in this crawl.
    reduced_counted: AtomicBool,
    time_hit: AtomicBool,
    retries: AtomicU64,
    throttled: AtomicU64,
    recovered: AtomicU64,
    render_attempted: AtomicU64,
    render_success: AtomicU64,
    render_failed: AtomicU64,
    render_blocked: AtomicU64,
}

pub async fn run_crawl(
    deps: &CrawlerDeps,
    pool: &PgPool,
    crawl_id: Uuid,
    cancel: &CancellationToken,
) -> Result<RunOutcome, CrawlError> {
    let mut conn = pool.acquire().await.map_err(seo_db::DbError::from)?;
    let crawl = store::load_crawl(&mut conn, crawl_id).await?;
    if !store::mark_running(&mut conn, crawl_id).await? {
        return Ok(RunOutcome::NotRunnable);
    }
    let settings: CrawlSettings = serde_json::from_value(crawl.config.clone())
        .map_err(|e| CrawlError::Config(e.to_string()))?;
    let start = Url::parse(&settings.start_url).map_err(|e| CrawlError::Config(e.to_string()))?;
    let project_id = store::website_project(&mut conn, crawl.website_id).await?;
    if seo_db::orgs::emergency_stop_active(&mut conn, crawl.organization_id, Some(project_id))
        .await?
    {
        store::finish(&mut conn, crawl_id, "paused", Some("emergency_stop"), None).await?;
        return Ok(RunOutcome::Paused("emergency_stop".into()));
    }
    drop(conn);

    let mut run = Run {
        deps: deps.clone(),
        pool: pool.clone(),
        scope: Scope::new(settings.scope_hosts.iter().cloned()),
        rules: UrlRules {
            keep_params: settings
                .keep_query_params
                .iter()
                .map(|p| p.to_ascii_lowercase())
                .collect(),
        },
        robots: RobotsPolicy::default(),
        delay: Duration::from_millis(u64::from(settings.min_delay_ms)),
        gates: Mutex::new(HashMap::new()),
        dropped_params: std::sync::Mutex::new(stat_map(&crawl.stats, "dropped_params")),
        trap_skips: AtomicU64::new(
            crawl
                .stats
                .get("trap_skips")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        ),
        budget_hit: AtomicBool::new(false),
        penalties: std::sync::Mutex::new(HashMap::new()),
        health: std::sync::Mutex::new(HashMap::new()),
        robots_delay: Duration::ZERO,
        retries_reduced: AtomicU64::new(stat_u64(&crawl.stats, "retries_reduced_hosts")),
        reduced_counted: AtomicBool::new(stat_u64(&crawl.stats, "retries_reduced_hosts") > 0),
        time_hit: AtomicBool::new(false),
        retries: AtomicU64::new(stat_u64(&crawl.stats, "retries")),
        throttled: AtomicU64::new(stat_u64(&crawl.stats, "throttled_responses")),
        recovered: AtomicU64::new(stat_u64(&crawl.stats, "recovered_after_retry")),
        render_attempted: AtomicU64::new(stat_u64(&crawl.stats, "render_attempted")),
        render_success: AtomicU64::new(stat_u64(&crawl.stats, "render_success")),
        render_failed: AtomicU64::new(stat_u64(&crawl.stats, "render_failed")),
        render_blocked: AtomicU64::new(stat_u64(&crawl.stats, "render_blocked_resources")),
        crawl,
        settings,
    };

    let mut stats = match run.crawl.stats.clone() {
        Value::Object(m) => Value::Object(m),
        _ => json!({}),
    };
    run.load_robots(&start, &mut stats).await;
    if stats.get("setup_done").is_none() {
        run.setup(&start, &mut stats).await?;
    }
    run.save_stats(&mut stats).await?;

    if stats.get("robots_status").and_then(Value::as_str) == Some("unavailable") {
        // RFC 9309: a server error on robots.txt means "do not crawl".
        let mut conn = run.conn().await?;
        store::finish(
            &mut conn,
            crawl_id,
            "completed",
            Some("robots_unavailable"),
            None,
        )
        .await?;
        return Ok(RunOutcome::Completed);
    }

    // Pages are fetched as a continuous pipeline: `concurrency` requests stay
    // in flight and a slot is refilled the moment any page finishes, so one
    // slow page never holds up the others. The per-host politeness gate in
    // `fetch` still spaces out request starts.
    let concurrency = run.settings.concurrency_per_host.clamp(1, MAX_PARALLEL) as usize;
    let deadline = Instant::now()
        + Duration::from_secs(u64::from(run.settings.max_crawl_minutes.clamp(1, 1440)) * 60);
    let run_ref = &run;
    let mut inflight = futures::stream::FuturesUnordered::new();
    let mut stop: Option<Stop> = None;
    let mut failure: Option<CrawlError> = None;
    let mut last_control: Option<Instant> = None;
    let mut since_stop_check = Instant::now();
    let mut last_stats = Instant::now();
    loop {
        if cancel.is_cancelled() {
            // Worker shutdown: leave at once. URLs still `fetching` are
            // re-queued when the crawl resumes.
            stop = Some(Stop::Interrupted);
            break;
        }
        if stop.is_none()
            && failure.is_none()
            && last_control.is_none_or(|t| t.elapsed() >= CONTROL_INTERVAL)
        {
            last_control = Some(Instant::now());
            let mut conn = run_ref.conn().await?;
            let flags = store::control_flags(&mut conn, crawl_id).await?;
            if flags.cancel {
                // A person pressed Stop: end now. Pages in flight are dropped
                // mid-request instead of waiting out slow answers, retries and
                // back-off (that took minutes on slow sites). Their rows stay
                // `fetching`; a cancelled crawl is final and never resumes.
                stop = Some(Stop::Cancelled);
                break;
            } else if flags.pause {
                stop = Some(Stop::PauseRequested);
            } else if since_stop_check.elapsed() > Duration::from_secs(15) {
                since_stop_check = Instant::now();
                if seo_db::orgs::emergency_stop_active(
                    &mut conn,
                    run_ref.crawl.organization_id,
                    Some(project_id),
                )
                .await?
                {
                    stop = Some(Stop::Emergency);
                }
            }
        }
        // The time budget is spent: start nothing new, let the pages in
        // flight finish, and end the crawl as partial.
        if !run_ref.time_hit.load(Ordering::Relaxed) && Instant::now() >= deadline {
            run_ref.time_hit.store(true, Ordering::Relaxed);
            tracing::info!(crawl_id = %crawl_id, "crawl time budget reached; finishing pages in flight");
        }
        // Refill free slots unless the crawl is stopping (then the pages in
        // flight finish normally and nothing new starts).
        if stop.is_none()
            && failure.is_none()
            && !run_ref.time_hit.load(Ordering::Relaxed)
            && inflight.len() < concurrency
        {
            let mut conn = run_ref.conn().await?;
            let free = (concurrency - inflight.len()) as i64;
            let items = store::claim_batch(&mut conn, crawl_id, free).await?;
            drop(conn);
            for item in items {
                inflight.push(run_ref.process(item));
            }
        }
        if inflight.is_empty() {
            // Nothing in flight and nothing left to claim: the frontier is done.
            break;
        }
        // Wake when a page finishes, or after CONTROL_INTERVAL to look at the
        // pause/cancel flags while every page in flight is still slow.
        if let Ok(Some(Err(e))) = tokio::time::timeout(CONTROL_INTERVAL, inflight.next()).await {
            failure.get_or_insert(e);
        }
        if last_stats.elapsed() >= STATS_INTERVAL {
            last_stats = Instant::now();
            // Pages are in flight: never wait for the crawl's row here.
            run_ref.save_stats_if_free(&mut stats).await?;
        }
    }
    drop(inflight);
    if let Some(e) = failure {
        run.save_stats(&mut stats).await?;
        return Err(e);
    }
    if let Some(stop) = stop {
        run.save_stats(&mut stats).await?;
        let (status, reason) = stop.status_and_reason();
        let mut conn = run.conn().await?;
        store::finish(&mut conn, crawl_id, status, Some(reason), None).await?;
        return Ok(match stop {
            Stop::Cancelled => RunOutcome::Cancelled,
            _ => RunOutcome::Paused(reason.into()),
        });
    }
    run.save_stats(&mut stats).await?;

    let resource_deadline = deadline.max(Instant::now() + RESOURCE_GRACE);
    match run.check_resources(cancel, resource_deadline).await? {
        ResourceEnd::Done => {}
        ResourceEnd::TimeBudget => {
            stats["resource_checks_stopped"] = json!("time_budget");
        }
        ResourceEnd::Cancelled => {
            run.save_stats(&mut stats).await?;
            let mut conn = run.conn().await?;
            store::finish(&mut conn, crawl_id, "cancelled", Some("cancelled"), None).await?;
            return Ok(RunOutcome::Cancelled);
        }
    }

    if run.recheck_failed(cancel, deadline, &mut stats).await? == RecheckEnd::Cancelled {
        run.save_stats(&mut stats).await?;
        let mut conn = run.conn().await?;
        store::finish(&mut conn, crawl_id, "cancelled", Some("cancelled"), None).await?;
        return Ok(RunOutcome::Cancelled);
    }

    let mut conn = run.conn().await?;
    let size = store::frontier_size(&mut conn, crawl_id).await?;
    let stop_reason = if run.time_hit.load(Ordering::Relaxed) {
        stats["complete"] = json!(false);
        Some("time_budget")
    } else if run.budget_hit.load(Ordering::Relaxed) || size >= i64::from(run.settings.max_pages) {
        stats["complete"] = json!(false);
        Some("page_budget")
    } else {
        stats["complete"] = json!(true);
        None
    };
    run.save_stats(&mut stats).await?;
    let mut conn2 = run.conn().await?;
    store::finish(&mut conn2, crawl_id, "completed", stop_reason, None).await?;
    drop(conn);
    Ok(RunOutcome::Completed)
}

fn stat_u64(stats: &Value, key: &str) -> u64 {
    stats.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// Statuses worth asking again: rate limiting and server-side failures that
/// are often temporary (including CDN "origin unreachable" codes 520-524).
/// 501 Not Implemented is permanent and is not retried.
pub fn retryable_status(status: u16) -> bool {
    matches!(status, 429 | 500 | 502 | 503 | 504 | 520..=524)
}

/// `Retry-After` in seconds (the HTTP-date form is ignored).
fn retry_after(r: &seo_fetch::Response) -> Option<Duration> {
    r.header("retry-after")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
}

/// Wait before retry number `attempt` (1-based): exponential from `base_ms`,
/// at least what the server asked for, never more than [`MAX_RETRY_WAIT`].
pub fn retry_wait(base_ms: u32, attempt: u32, hint: Option<Duration>) -> Duration {
    let exp = Duration::from_millis(u64::from(base_ms))
        .saturating_mul(1u32 << attempt.saturating_sub(1).min(10));
    exp.max(hint.unwrap_or_default()).min(MAX_RETRY_WAIT)
}

/// A real "slow down" from the server: 429, or 503 with `Retry-After`.
/// A bare 503 is usually one broken page, not the whole site asking for
/// less traffic, so it is retried on its own and does not slow other pages.
pub fn is_throttle(status: u16, has_retry_after: bool) -> bool {
    status == 429 || (status == 503 && has_retry_after)
}

/// Spacing between page request starts to one host. The configured delay
/// is shared by the parallel requests, so `concurrency_per_host` really runs
/// that many at once. Starts are never closer than [`MIN_SPACING`] (unless
/// the delay is 0), and a robots.txt crawl-delay is always kept in full.
pub fn page_spacing(min_delay_ms: u32, parallel: u32, robots_delay: Duration) -> Duration {
    let delay = Duration::from_millis(u64::from(min_delay_ms));
    let shared = delay / parallel.clamp(1, MAX_PARALLEL);
    shared.max(MIN_SPACING.min(delay)).max(robots_delay)
}

/// Error streak and retry results for one host during a crawl.
#[derive(Debug, Default)]
struct HostHealth {
    /// Server errors and network failures in a row, across URLs.
    error_streak: u32,
    /// Retried URLs in a row that did not recover.
    fruitless: u32,
    /// Retries are cut to one short retry.
    reduced: bool,
}

impl HostHealth {
    /// A server error or network failure. True on every
    /// [`OVERLOAD_STREAK`]th error in a row: the host looks overloaded and
    /// gets one more step of spacing. Stepping once per streak (not once per
    /// error) slows a struggling site down gently, so a site full of broken
    /// pages is not slowed to a crawl.
    // `is_multiple_of` needs Rust 1.87; the workspace supports 1.85.
    #[allow(clippy::manual_is_multiple_of)]
    fn failed(&mut self) -> bool {
        self.error_streak = self.error_streak.saturating_add(1);
        self.error_streak % OVERLOAD_STREAK == 0
    }

    /// The host is in a long run of errors right now.
    fn struggling(&self) -> bool {
        self.error_streak >= OVERLOAD_STREAK
    }

    fn answered(&mut self) {
        self.error_streak = 0;
    }

    /// The result of a retried URL. True when this call cut retries.
    fn retried(&mut self, recovered: bool) -> bool {
        if recovered {
            self.fruitless = 0;
            self.reduced = false;
            return false;
        }
        self.fruitless = self.fruitless.saturating_add(1);
        if !self.reduced && self.fruitless >= FRUITLESS_LIMIT {
            self.reduced = true;
            return true;
        }
        false
    }
}

/// Header names that carry a request or trace id. Kept as evidence for
/// server errors so the site owner can find the request in their logs.
const REQUEST_ID_HEADERS: &[&str] = &[
    "x-request-id",
    "x-correlation-id",
    "cf-ray",
    "x-amz-cf-id",
    "x-amzn-requestid",
    "x-vercel-id",
    "x-cache-id",
];

fn request_id(r: &seo_fetch::Response) -> Option<String> {
    REQUEST_ID_HEADERS.iter().find_map(|h| {
        r.header(h)
            .map(|v| format!("{h}: {}", v.chars().take(120).collect::<String>()))
    })
}

fn stat_map(stats: &Value, key: &str) -> HashMap<String, u64> {
    stats
        .get(key)
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_u64().map(|n| (k.clone(), n)))
                .collect()
        })
        .unwrap_or_default()
}

pub fn url_hash(url: &str) -> Vec<u8> {
    Sha256::digest(url.as_bytes()).to_vec()
}

fn origin(u: &Url) -> String {
    let mut o = format!("{}://{}", u.scheme(), u.host_str().unwrap_or_default());
    if let Some(p) = u.port() {
        o.push_str(&format!(":{p}"));
    }
    o
}

impl Run {
    async fn conn(&self) -> Result<sqlx::pool::PoolConnection<sqlx::Postgres>, CrawlError> {
        Ok(self.pool.acquire().await.map_err(seo_db::DbError::from)?)
    }

    /// Writes the crawl's stats, waiting for the crawl's row. Only where no
    /// page is in flight: before the page loop, after it, between phases.
    async fn save_stats(&self, stats: &mut Value) -> Result<(), CrawlError> {
        self.fill_stats(stats);
        let mut conn = self.conn().await?;
        store::set_stats(&mut conn, self.crawl.id, stats).await?;
        Ok(())
    }

    /// The periodic save inside the page loop. Skipped when a page's
    /// transaction holds the crawl's row: that page commits only when the loop
    /// polls it again, so waiting for the row here stalled the crawl for good,
    /// and every new check of the site waited behind it (emneladventures.com,
    /// 13 Dec 2026, stuck at page 111). The next save writes the stats.
    async fn save_stats_if_free(&self, stats: &mut Value) -> Result<(), CrawlError> {
        self.fill_stats(stats);
        let mut conn = self.conn().await?;
        store::try_set_stats(&mut conn, self.crawl.id, stats).await?;
        Ok(())
    }

    fn fill_stats(&self, stats: &mut Value) {
        let params = self
            .dropped_params
            .lock()
            .map(|m| m.clone())
            .unwrap_or_default();
        stats["dropped_params"] = json!(params);
        stats["trap_skips"] = json!(self.trap_skips.load(Ordering::Relaxed));
        stats["retries"] = json!(self.retries.load(Ordering::Relaxed));
        stats["throttled_responses"] = json!(self.throttled.load(Ordering::Relaxed));
        stats["recovered_after_retry"] = json!(self.recovered.load(Ordering::Relaxed));
        stats["retries_reduced_hosts"] = json!(self.retries_reduced.load(Ordering::Relaxed));
        stats["parallel_requests"] =
            json!(self.settings.concurrency_per_host.clamp(1, MAX_PARALLEL));
        stats["page_spacing_ms"] = json!(self.page_spacing().as_millis() as u64);
        stats["max_retries"] = json!(self.settings.max_retries.min(MAX_RETRIES));
        stats["rendering"] = json!(if self.settings.render_javascript {
            "raw_html_with_rendered_sample"
        } else {
            "raw_html"
        });
        stats["render_attempted"] = json!(self.render_attempted.load(Ordering::Relaxed));
        stats["render_success"] = json!(self.render_success.load(Ordering::Relaxed));
        stats["render_failed"] = json!(self.render_failed.load(Ordering::Relaxed));
        stats["render_blocked_resources"] = json!(self.render_blocked.load(Ordering::Relaxed));
        stats["render_page_limit"] = json!(20);
    }

    /// Waits for the host's politeness gate, then reserves the next slot,
    /// `delay` after this one.
    async fn wait_turn(&self, host: &str, delay: Duration) {
        let delay = delay + self.penalty(host);
        let wait = {
            let mut gates = self.gates.lock().await;
            let now = Instant::now();
            let next = gates.get(host).copied().unwrap_or(now);
            let slot = next.max(now);
            gates.insert(host.to_string(), slot + delay);
            slot.saturating_duration_since(now)
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait).await;
        }
    }

    fn penalty(&self, host: &str) -> Duration {
        self.penalties
            .lock()
            .ok()
            .and_then(|m| m.get(host).copied())
            .unwrap_or_default()
    }

    /// The host asked us to slow down, or keeps failing: add spacing, up
    /// to [`MAX_PENALTY`].
    fn penalise(&self, host: &str) {
        if let Ok(mut m) = self.penalties.lock() {
            let step = self.page_spacing().max(Duration::from_millis(250));
            let p = m.entry(host.to_string()).or_default();
            *p = (*p + step).min(MAX_PENALTY);
        }
    }

    fn page_spacing(&self) -> Duration {
        page_spacing(
            self.settings.min_delay_ms,
            self.settings.concurrency_per_host,
            self.robots_delay,
        )
    }

    /// Records a server error or network failure for the host, spacing it
    /// out when the errors keep coming.
    fn note_failure(&self, host: &str) {
        let overloaded = self
            .health
            .lock()
            .map(|mut m| m.entry(host.to_string()).or_default().failed())
            .unwrap_or(false);
        if overloaded {
            self.penalise(host);
        }
    }

    fn note_answer(&self, host: &str) {
        if let Ok(mut m) = self.health.lock() {
            m.entry(host.to_string()).or_default().answered();
        }
        self.relax(host);
    }

    /// Retries are cut for the host: its retries keep failing, or it is in
    /// a long run of errors right now. Checked before every retry, so pages
    /// already in flight pick it up too.
    fn retries_reduced(&self, host: &str) -> bool {
        self.health
            .lock()
            .map(|m| m.get(host).is_some_and(|h| h.reduced || h.struggling()))
            .unwrap_or(false)
    }

    fn note_retried(&self, host: &str, recovered: bool) {
        let cut = self
            .health
            .lock()
            .map(|mut m| m.entry(host.to_string()).or_default().retried(recovered))
            .unwrap_or(false);
        if cut && !self.reduced_counted.swap(true, Ordering::Relaxed) {
            self.retries_reduced.fetch_add(1, Ordering::Relaxed);
            tracing::info!(host = %host, "retries cut to one: this host keeps failing on retry");
        }
    }

    /// A normal answer: halve any extra spacing.
    fn relax(&self, host: &str) {
        if let Ok(mut m) = self.penalties.lock() {
            if let Some(p) = m.get_mut(host) {
                *p /= 2;
                if *p < Duration::from_millis(50) {
                    m.remove(host);
                }
            }
        }
    }

    /// Keeps every request to `host` waiting at least `wait` from now.
    async fn hold_host(&self, host: &str, wait: Duration) {
        let mut gates = self.gates.lock().await;
        let until = Instant::now() + wait;
        let e = gates.entry(host.to_string()).or_insert(until);
        if *e < until {
            *e = until;
        }
    }

    fn page_options(&self) -> Option<Duration> {
        Some(
            self.settings
                .request_timeout_ms
                .map_or(DEFAULT_PAGE_TIMEOUT, |ms| {
                    Duration::from_millis(u64::from(ms.clamp(1_000, 60_000)))
                }),
        )
    }

    /// Fetches a page, retrying 429/5xx answers and transient network
    /// errors with exponential backoff. Returns the last result and one
    /// observation per attempt. Logs carry the host only, never the full URL
    /// (query strings can hold tokens).
    async fn fetch_with_retries(
        &self,
        url: &Url,
        opts: &RequestOptions,
    ) -> (Result<seo_fetch::Fetched, FetchError>, Vec<Value>) {
        let host = url.host_str().unwrap_or_default().to_string();
        let configured = self.settings.max_retries.min(MAX_RETRIES);
        let mut reduced_seen = false;
        let mut observations = Vec::new();
        let mut attempt: u32 = 0;
        loop {
            let at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
            let r = self.fetch(url, opts).await;
            let (retry, hint, throttled, timed_out) = match &r {
                Ok(f) => {
                    let resp = &f.response;
                    let st = resp.status;
                    let hint = retry_after(resp);
                    let mut o = json!({
                        "at": at,
                        "status": st,
                        "ms": resp.elapsed.as_millis() as u64,
                    });
                    if let Some(id) = request_id(resp) {
                        o["request_id"] = json!(id);
                    }
                    if let Some(ra) = hint {
                        o["retry_after_s"] = json!(ra.as_secs());
                    }
                    observations.push(o);
                    let throttled = is_throttle(st, hint.is_some());
                    if throttled {
                        self.throttled.fetch_add(1, Ordering::Relaxed);
                        self.penalise(&host);
                    } else if retryable_status(st) {
                        self.note_failure(&host);
                    } else {
                        self.note_answer(&host);
                    }
                    (
                        f.redirects.is_empty() && retryable_status(st),
                        hint,
                        throttled,
                        false,
                    )
                }
                Err(e) => {
                    observations.push(json!({"at": at, "error": e.kind()}));
                    if e.is_transient() {
                        self.note_failure(&host);
                    }
                    (e.is_transient(), None, false, e.kind() == "timeout")
                }
            };
            // A timeout already cost a full timeout, and a host whose
            // retries keep failing gains nothing from more: one retry each.
            let reduced = self.retries_reduced(&host);
            reduced_seen |= reduced;
            let max = if timed_out || reduced {
                configured.min(1)
            } else {
                configured
            };
            if !retry || attempt >= max {
                let ok_now = matches!(&r, Ok(f) if !retryable_status(f.response.status));
                if reduced_seen && !self.reduced_counted.swap(true, Ordering::Relaxed) {
                    self.retries_reduced.fetch_add(1, Ordering::Relaxed);
                    tracing::info!(host = %host, "retries cut to one: this host keeps failing");
                }
                if attempt > 0 {
                    self.note_retried(&host, ok_now);
                    if ok_now {
                        self.recovered.fetch_add(1, Ordering::Relaxed);
                    }
                }
                return (r, observations);
            }
            attempt += 1;
            self.retries.fetch_add(1, Ordering::Relaxed);
            let wait = if reduced && !throttled {
                retry_wait(self.settings.retry_backoff_ms, 1, None)
            } else {
                retry_wait(self.settings.retry_backoff_ms, attempt, hint)
            };
            tracing::debug!(host = %host, attempt, wait_ms = wait.as_millis() as u64, "retrying page fetch");
            // Only a real "slow down" holds every request to the host. A page
            // that fails on its own waits alone, so the other pages keep
            // going in parallel.
            if throttled {
                self.hold_host(&host, wait).await;
            }
            tokio::time::sleep(wait).await;
        }
    }

    async fn fetch(
        &self,
        url: &Url,
        opts: &RequestOptions,
    ) -> Result<seo_fetch::Fetched, FetchError> {
        self.fetch_paced(url, opts, self.page_spacing()).await
    }

    /// `fetch` with an explicit per-host spacing (see `RESOURCE_DELAY`).
    async fn fetch_paced(
        &self,
        url: &Url,
        opts: &RequestOptions,
        delay: Duration,
    ) -> Result<seo_fetch::Fetched, FetchError> {
        self.wait_turn(url.host_str().unwrap_or_default(), delay)
            .await;
        let _permit = self.deps.global.acquire().await;
        let started = Instant::now();
        let r = self.deps.fetcher.get(url, opts).await;
        metrics::histogram!("crawler_fetch_seconds").record(started.elapsed().as_secs_f64());
        metrics::counter!("crawler_fetches_total", "result" => if r.is_ok() { "ok" } else { "error" }).increment(1);
        r
    }

    async fn load_robots(&mut self, start: &Url, stats: &mut Value) {
        let robots_url = match Url::parse(&format!("{}/robots.txt", origin(start))) {
            Ok(u) => u,
            Err(_) => return,
        };
        let opts = RequestOptions {
            max_body_bytes: Some(crate::robots::MAX_ROBOTS_BYTES),
            accept: Some("text/plain, */*"),
            ..Default::default()
        };
        let token = seo_fetch::ROBOTS_TOKEN;
        let fetched_at = chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let mut body: Option<String> = None;
        let (policy, sitemaps, status) = match self.fetch(&robots_url, &opts).await {
            Ok(f) if f.response.status == 200 => {
                let text = String::from_utf8_lossy(&f.response.body).to_string();
                let (p, s) = RobotsPolicy::from_outcome(RobotsOutcome::Fetched(&text), token);
                body = Some(crate::robots::parsed_part(&text).to_string());
                (p, s, "fetched")
            }
            Ok(f) if (400..500).contains(&f.response.status) => {
                let (p, s) = RobotsPolicy::from_outcome(RobotsOutcome::ClientError, token);
                (p, s, "missing")
            }
            _ => {
                let (p, s) = RobotsPolicy::from_outcome(RobotsOutcome::Unavailable, token);
                (p, s, "unavailable")
            }
        };
        // Kept so other user agents can be evaluated against the same rules
        // (AI Answer Readiness). Failing to save it never stops the crawl.
        match self.conn().await {
            Ok(mut conn) => {
                if let Err(e) =
                    store::set_robots_txt(&mut conn, self.crawl.id, body.as_deref()).await
                {
                    tracing::warn!(error = %e, "could not save robots.txt text");
                }
            }
            Err(e) => tracing::warn!(error = %e, "could not save robots.txt text"),
        }
        stats["robots_fetched_at"] = json!(fetched_at);
        stats["robots_url"] = json!(robots_url.as_str());
        if let Some(cd) = policy.crawl_delay {
            let cd = Duration::from_secs_f64(cd).min(MAX_CRAWL_DELAY);
            self.robots_delay = cd;
            if cd > self.delay {
                self.delay = cd;
            }
        }
        stats["robots_status"] = json!(status);
        stats["robots_sitemaps"] = json!(sitemaps);
        stats["robots_crawl_delay"] = json!(policy.crawl_delay);
        stats["robots_blocks_start"] = json!(!policy.allowed(&urls::robots_path(start)));
        stats["effective_delay_ms"] = json!(self.page_spacing().as_millis() as u64);
        self.robots = policy;
    }

    /// First run only: start URL, sitemaps, HTTP→HTTPS check.
    async fn setup(&self, start: &Url, stats: &mut Value) -> Result<(), CrawlError> {
        let mut conn = self.conn().await?;
        let mut start_norm = start.clone();
        urls::normalize_url(&mut start_norm, &self.rules);
        store::discover(
            &mut conn,
            &self.crawl,
            &[Discovered {
                url: start_norm.to_string(),
                url_hash: url_hash(start_norm.as_str()),
                depth: 0,
                priority: 0,
                from_page: None,
                in_sitemap: false,
                sitemap_lastmod: None,
                sitemap_url: None,
            }],
            i64::from(self.settings.max_pages),
        )
        .await?;
        drop(conn);

        // Sitemaps declared in robots.txt, else the conventional location.
        let declared: Vec<String> = stats["robots_sitemaps"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let (queue, conventional) = if declared.is_empty() {
            (vec![format!("{}/sitemap.xml", origin(start))], true)
        } else {
            (declared, false)
        };
        let statuses = self.read_sitemaps(queue, conventional).await?;
        stats["sitemaps"] = json!(statuses);

        // Does http:// redirect to https://?
        if start.scheme() == "https" {
            let mut http = start.clone();
            let _ = http.set_scheme("http");
            let _ = http.set_port(None);
            let probe = async {
                self.wait_turn(http.host_str().unwrap_or_default(), self.delay)
                    .await;
                self.deps
                    .fetcher
                    .request(&http, &RequestOptions::default())
                    .await
            };
            stats["http_redirects_to_https"] = match probe.await {
                Ok(r) if r.is_redirect() => json!(r
                    .header("location")
                    .map(|l| l.starts_with("https://"))
                    .unwrap_or(false)),
                Ok(_) => json!(false),
                Err(_) => Value::Null,
            };
        }
        stats["setup_done"] = json!(true);
        Ok(())
    }

    async fn read_sitemaps(
        &self,
        mut queue: Vec<String>,
        conventional: bool,
    ) -> Result<Vec<Value>, CrawlError> {
        let mut statuses = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let max_entries = u64::from(self.settings.max_pages) * 2;
        let mut entries_total = 0u64;
        while let Some(sm) = queue.pop() {
            if statuses.len() >= MAX_SITEMAP_FILES || !seen.insert(sm.clone()) {
                continue;
            }
            let Ok(u) = Url::parse(&sm) else {
                statuses.push(json!({"url": sm, "ok": false, "error": "invalid url", "urls": 0}));
                continue;
            };
            let opts = RequestOptions {
                max_body_bytes: Some(SITEMAP_FETCH_BYTES),
                accept: Some("application/xml, text/xml, */*"),
                ..Default::default()
            };
            let resp = match self.fetch(&u, &opts).await {
                Ok(f) => f.response,
                Err(e) => {
                    statuses.push(json!({"url": sm, "ok": false, "error": e.kind(), "urls": 0}));
                    continue;
                }
            };
            if resp.status != 200 {
                // A missing conventional /sitemap.xml just means "no sitemap".
                if !(conventional && statuses.is_empty() && resp.status == 404) {
                    statuses.push(json!({"url": sm, "ok": false, "error": format!("HTTP {}", resp.status), "urls": 0}));
                }
                continue;
            }
            let parsed = sitemap::decode_body(&resp.body, sitemap::MAX_UNCOMPRESSED)
                .and_then(|b| sitemap::parse(&b));
            match parsed {
                Err(e) => {
                    // A conventional /sitemap.xml that serves HTML (soft 404) is "no sitemap".
                    if !(conventional
                        && statuses.is_empty()
                        && matches!(e, sitemap::SitemapError::NotASitemap(_)))
                    {
                        statuses.push(
                            json!({"url": sm, "ok": false, "error": e.to_string(), "urls": 0}),
                        );
                    }
                }
                Ok(Sitemap::Index(children)) => {
                    statuses.push(
                        json!({"url": sm, "ok": true, "error": null, "urls": 0, "index": true}),
                    );
                    queue.extend(children.into_iter().map(|c| c.loc));
                }
                Ok(Sitemap::UrlSet(list)) => {
                    let mut items = Vec::new();
                    for e in &list {
                        if entries_total >= max_entries {
                            break;
                        }
                        let Ok(mut eu) = Url::parse(&e.loc) else {
                            continue;
                        };
                        if urls::normalize_url(&mut eu, &self.rules).is_none()
                            || !self.scope.contains(&eu)
                        {
                            continue;
                        }
                        entries_total += 1;
                        items.push(Discovered {
                            url: eu.to_string(),
                            url_hash: url_hash(eu.as_str()),
                            depth: 1,
                            priority: 40,
                            from_page: None,
                            in_sitemap: true,
                            sitemap_lastmod: e.lastmod.clone(),
                            sitemap_url: Some(sm.clone()),
                        });
                    }
                    let mut conn = self.conn().await?;
                    for chunk in items.chunks(1000) {
                        store::discover(
                            &mut conn,
                            &self.crawl,
                            chunk,
                            i64::from(self.settings.max_pages),
                        )
                        .await?;
                    }
                    statuses
                        .push(json!({"url": sm, "ok": true, "error": null, "urls": list.len()}));
                }
            }
        }
        Ok(statuses)
    }

    async fn process(&self, item: FrontierItem) -> Result<(), CrawlError> {
        let Ok(url) = Url::parse(&item.url) else {
            let mut conn = self.conn().await?;
            store::skip(&mut conn, self.crawl.id, item.id, "invalid_url").await?;
            return Ok(());
        };
        if !self.robots.allowed(&urls::robots_path(&url)) {
            let mut conn = self.conn().await?;
            store::skip(&mut conn, self.crawl.id, item.id, "robots").await?;
            return Ok(());
        }
        // A full body is needed for the render sample, and when the stored
        // copy was read by an older parser (it lacks facts the current one
        // stores), so no conditional request then.
        let wants_body = (self.settings.render_javascript
            && self.render_attempted.load(Ordering::Relaxed) < 20)
            || stale_parser(&item);
        let opts = RequestOptions {
            if_none_match: (!wants_body)
                .then(|| item.latest_snapshot_id.and(item.etag.clone()))
                .flatten(),
            if_modified_since: (!wants_body)
                .then(|| item.latest_snapshot_id.and(item.last_modified.clone()))
                .flatten(),
            accept: Some("text/html,application/xhtml+xml;q=0.9,*/*;q=0.5"),
            timeout: self.page_options(),
            ..Default::default()
        };
        let (result, observations) = self.fetch_with_retries(&url, &opts).await;
        let observations = Value::Array(observations);
        let fetched = match result {
            Ok(f) => f,
            Err(e) => return self.record_error(&item, &e, observations).await,
        };
        let resp = &fetched.response;

        // Redirect: record the chain; the destination is crawled as its own URL.
        if !fetched.redirects.is_empty() {
            let chain: Vec<Value> = fetched
                .redirects
                .iter()
                .map(|h| json!({"url": h.url, "status": h.status}))
                .collect();
            let mut links = Vec::new();
            let mut dest = resp.url.clone();
            let mut discovered = Vec::new();
            if urls::normalize_url(&mut dest, &self.rules).is_some() && self.scope.contains(&dest) {
                discovered.push(self.discovered(&dest, item.depth, item.page_id, false));
                links.push((dest.to_string(), false, "link", None::<String>));
            }
            let first_status = fetched.redirects[0].status;
            let snapshot = SnapshotData {
                status_code: Some(i32::from(first_status)),
                final_url: resp.url.to_string(),
                redirect_chain: Value::Array(chain),
                response_ms: Some(resp.elapsed.as_millis() as i32),
                ..Default::default()
            };
            let signature = signature(&[&first_status.to_string(), resp.url.as_str()]);
            return self
                .record_page(
                    &item,
                    Some(i32::from(first_status)),
                    false,
                    None,
                    snapshot,
                    signature,
                    None,
                    None,
                    links,
                    discovered,
                    vec![],
                    observations,
                )
                .await;
        }

        let status = resp.status;
        if status == 304 {
            if let Some(snap_id) = item.latest_snapshot_id {
                let mut conn = self.conn().await?;
                let prev = store::snapshot_state(&mut conn, snap_id).await?;
                drop(conn);
                let base = Url::parse(&prev.final_url).unwrap_or(url.clone());
                let data: Option<PageData> =
                    serde_json::from_value(prev.data.get("page").cloned().unwrap_or(Value::Null))
                        .ok();
                let (links, discovered, resources) = match &data {
                    Some(d) => self.links_of(d, &base, item.depth, item.page_id),
                    None => (vec![], vec![], vec![]),
                };
                // Same rule as a fresh fetch (and seo_audit's PageInput::indexable):
                // 200, no noindex in meta robots or X-Robots-Tag, and not
                // canonicalised to another URL.
                let noindex = prev
                    .meta_robots
                    .iter()
                    .any(|d| d == "noindex" || d == "none")
                    || prev
                        .x_robots_tag
                        .as_deref()
                        .map(x_robots_noindex)
                        .unwrap_or(false);
                let final_url = Url::parse(&prev.final_url).ok();
                let indexable = prev.status_code == Some(200)
                    && !noindex
                    && !self.canonicalised_away(
                        prev.canonical.as_deref(),
                        &url,
                        final_url.as_ref(),
                    );
                return self
                    .record_unchanged(
                        &item,
                        prev.status_code,
                        Some(indexable),
                        links,
                        discovered,
                        resources,
                        observations,
                    )
                    .await;
            }
        }

        let content_type = resp.header("content-type").map(str::to_string);
        let is_html = content_type
            .as_deref()
            .map(|c| c.contains("text/html") || c.contains("application/xhtml"))
            .unwrap_or(false);
        let headers = interesting_headers(resp);
        let x_robots = resp.header("x-robots-tag").map(str::to_string);
        let mut snapshot = SnapshotData {
            status_code: Some(i32::from(status)),
            final_url: resp.url.to_string(),
            redirect_chain: json!([]),
            content_type: content_type.clone(),
            content_length: Some(resp.body.len() as i32),
            truncated: resp.truncated,
            response_ms: Some(resp.elapsed.as_millis() as i32),
            headers,
            x_robots_tag: x_robots.clone(),
            ..Default::default()
        };

        if !(is_html && status == 200) {
            let signature =
                signature(&[&status.to_string(), content_type.as_deref().unwrap_or("")]);
            return self
                .record_page(
                    &item,
                    Some(i32::from(status)),
                    false,
                    Some(false),
                    snapshot,
                    signature,
                    etag(resp),
                    last_modified(resp),
                    vec![],
                    vec![],
                    vec![],
                    observations,
                )
                .await;
        }

        let body = String::from_utf8_lossy(&resp.body).to_string();
        let page = html::extract(&body, &seo_fetch::ROBOTS_TOKEN.to_ascii_lowercase());
        // A bounded sample keeps the browser check affordable and avoids
        // overwhelming the site. The original raw HTML remains authoritative
        // for HTTP, robots and indexing checks.
        let render_slot = !resp.truncated
            && self.settings.render_javascript
            && self
                .render_attempted
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                    (n < 20).then_some(n + 1)
                })
                .is_ok();
        let rendered = if render_slot {
            let _browser_permit = self.deps.render_global.acquire().await;
            let origin = resp.url.origin();
            let result = crate::render::render(
                &resp.url,
                &body,
                resp.header("content-security-policy"),
                |resource_url| {
                    let origin = origin.clone();
                    async move {
                        // Only the page's own origin is allowed. Each request is
                        // checked again by the guarded resolver; redirects are
                        // returned to the browser and revalidated at the next hop.
                        if resource_url.origin() != origin
                            || !self.robots.allowed(&urls::robots_path(&resource_url))
                        {
                            return None;
                        }
                        let host = resource_url.host_str()?;
                        self.wait_turn(host, self.page_spacing()).await;
                        let _permit = self.deps.global.acquire().await.ok()?;
                        let response = self
                            .deps
                            .fetcher
                            .request(
                                &resource_url,
                                &RequestOptions {
                                    max_body_bytes: Some(1024 * 1024),
                                    timeout: self.page_options(),
                                    ..Default::default()
                                },
                            )
                            .await
                            .ok()?;
                        if is_throttle(response.status, retry_after(&response).is_some()) {
                            self.penalise(host);
                            if let Some(delay) = retry_after(&response) {
                                self.hold_host(host, delay.min(Duration::from_secs(60)))
                                    .await;
                            }
                        }
                        if response.status >= 500 {
                            self.note_failure(host);
                        }
                        if response.truncated {
                            return None;
                        }
                        Some(crate::render::Resource {
                            status: response.status,
                            content_type: response.header("content-type").map(str::to_owned),
                            location: response.header("location").map(str::to_owned),
                            body: response.body.to_vec(),
                        })
                    }
                },
            )
            .await;
            match result {
                Ok(rendered) => {
                    self.render_success.fetch_add(1, Ordering::Relaxed);
                    self.render_blocked
                        .fetch_add(rendered.blocked, Ordering::Relaxed);
                    Some(rendered)
                }
                Err(error) => {
                    self.render_failed.fetch_add(1, Ordering::Relaxed);
                    tracing::warn!(url = %resp.url, reason = %error, "isolated rendering unavailable; retaining raw HTML");
                    None
                }
            }
        } else {
            None
        };
        let base = page
            .base_href
            .as_deref()
            .and_then(|b| resp.url.join(b).ok())
            .unwrap_or_else(|| resp.url.clone());
        let canonical_abs = page
            .canonicals
            .first()
            .and_then(|c| base.join(c).ok())
            .map(|mut c| {
                urls::normalize_url(&mut c, &self.rules);
                c.to_string()
            });
        let noindex = page.noindex() || x_robots.as_deref().map(x_robots_noindex).unwrap_or(false);
        // A page whose canonical names another URL asks search engines to
        // index that URL instead, so it is not indexable itself.
        let canonical_away =
            self.canonicalised_away(canonical_abs.as_deref(), &url, Some(&resp.url));
        let content_hash = html::content_hash(&page.text);
        let simhash = html::simhash(&page.text);
        let h1 = page.h1s().next().map(str::to_string);
        let signature = signature(&[
            "200",
            &content_hash,
            page.title.as_deref().unwrap_or(""),
            page.meta_description.as_deref().unwrap_or(""),
            h1.as_deref().unwrap_or(""),
            canonical_abs.as_deref().unwrap_or(""),
            &page.meta_robots.join(","),
            x_robots.as_deref().unwrap_or(""),
        ]);

        let (links, discovered, resources) = if page.nofollow() {
            // meta nofollow: record links for the graph but do not follow them.
            let (l, _, r) = self.links_of(&page, &base, item.depth, item.page_id);
            (l, vec![], r)
        } else {
            self.links_of(&page, &base, item.depth, item.page_id)
        };

        snapshot.title = page.title.clone();
        snapshot.meta_description = page.meta_description.clone();
        snapshot.h1 = h1;
        snapshot.canonical = canonical_abs;
        snapshot.meta_robots = page.meta_robots.clone();
        snapshot.lang = page.lang.clone();
        snapshot.word_count = Some(page.word_count as i32);
        snapshot.content_hash = Some(content_hash);
        snapshot.simhash = simhash.map(|h| h as i64);
        snapshot.text_content = Some(page.text.clone());
        let mut stored = page.clone();
        stored.text = String::new();
        snapshot.data = json!({ "page": stored });
        if let Some(rendered) = rendered {
            let rendered_page = html::extract(
                &rendered.html,
                &seo_fetch::ROBOTS_TOKEN.to_ascii_lowercase(),
            );
            snapshot.data["rendered_page"] = json!(rendered_page);
            snapshot.data["render_info"] = json!({
                "method": "isolated_chromium", "requested_resources": rendered.requested,
                "blocked_resources": rendered.blocked, "checked_at": chrono::Utc::now().to_rfc3339(),
            });
        } else if render_slot {
            snapshot.data["render_info"] =
                json!({"method":"isolated_chromium", "status":"unavailable"});
        }

        self.record_page(
            &item,
            Some(200),
            false,
            Some(!noindex && !canonical_away),
            snapshot,
            signature,
            etag(resp),
            last_modified(resp),
            links,
            discovered,
            resources,
            observations,
        )
        .await
    }

    /// True when `canonical` (already absolute and normalised) names a URL
    /// other than the requested URL and the final URL after redirects.
    fn canonicalised_away(
        &self,
        canonical: Option<&str>,
        requested: &Url,
        final_url: Option<&Url>,
    ) -> bool {
        let Some(canonical) = canonical else {
            return false;
        };
        let norm = |u: &Url| {
            let mut u = u.clone();
            urls::normalize_url(&mut u, &self.rules);
            u.to_string()
        };
        canonical != norm(requested) && final_url.map(|f| canonical != norm(f)).unwrap_or(true)
    }

    fn discovered(&self, u: &Url, from_depth: i32, from: Uuid, sitemap: bool) -> Discovered {
        let depth = from_depth + 1;
        Discovered {
            url: u.to_string(),
            url_hash: url_hash(u.as_str()),
            depth,
            priority: (10 + depth * 10).min(i32::from(i16::MAX)) as i16,
            from_page: Some(from),
            in_sitemap: sitemap,
            sitemap_lastmod: None,
            sitemap_url: None,
        }
    }

    /// Normalises a page's links: (links for the graph, URLs to crawl,
    /// resources to status-check).
    #[allow(clippy::type_complexity)]
    fn links_of(
        &self,
        page: &PageData,
        base: &Url,
        depth: i32,
        from: Uuid,
    ) -> (
        Vec<(String, bool, &'static str, Option<String>)>,
        Vec<Discovered>,
        Vec<(String, &'static str, bool)>,
    ) {
        let mut links = Vec::new();
        let mut discovered = Vec::new();
        let mut resources = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for l in &page.links {
            let Some(n) = urls::normalize(base, &l.href, &self.rules) else {
                continue;
            };
            if !n.dropped_params.is_empty() {
                if let Ok(mut m) = self.dropped_params.lock() {
                    for p in &n.dropped_params {
                        *m.entry(p.clone()).or_default() += 1;
                    }
                }
            }
            let internal = self.scope.contains(&n.url);
            links.push((n.url.to_string(), l.nofollow, "link", Some(l.text.clone())));
            if internal {
                if l.nofollow || !seen.insert(n.url.to_string()) {
                    continue;
                }
                if urls::trap_reason(&n.url).is_some() {
                    self.trap_skips.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                if depth < self.settings.max_depth as i32 {
                    discovered.push(self.discovered(&n.url, depth, from, false));
                }
            } else if self.settings.check_external_links && seen.insert(n.url.to_string()) {
                resources.push((n.url.to_string(), "external_link", false));
            }
        }
        for img in &page.images {
            let Some(n) = urls::normalize(
                base,
                &img.src,
                &UrlRules {
                    keep_params: vec![],
                },
            ) else {
                continue;
            };
            let u = n.url.to_string();
            let internal = self.scope.contains(&n.url);
            links.push((u.clone(), false, "image", img.alt.clone()));
            if seen.insert(format!("img:{u}")) {
                resources.push((u, "image", internal));
            }
        }
        (links, discovered, resources)
    }

    /// After the page phase, asks once more for a small sample of pages that
    /// failed during the crawl: server errors 500, 502-504 and 520-524, and
    /// timeouts or connection failures. 429 answers are not rechecked: the
    /// site asked the crawler to slow down.
    ///
    /// The requests go one at a time, never in parallel, each after at least
    /// [`RECHECK_MIN_GAP`] (or the crawl's page spacing, a robots.txt
    /// crawl-delay or the page's `Retry-After`, when longer) since the
    /// previous request ended. Robots.txt is checked again, the page timeout
    /// applies, nothing starts after the crawl's time budget, and Stop ends it
    /// at once. A page whose `Retry-After` asks for more than
    /// [`RECHECK_MAX_RETRY_AFTER`] is skipped.
    ///
    /// Each result is saved in the page's `recheck` column; the crawl's own
    /// observations, status and error are kept unchanged. A summary goes to
    /// `stats.recheck`. The recheck records what one later request returned.
    /// It does not explain why the crawl's requests failed.
    async fn recheck_failed(
        &self,
        cancel: &CancellationToken,
        deadline: Instant,
        stats: &mut Value,
    ) -> Result<RecheckEnd, CrawlError> {
        let limit = self.settings.recheck_failed_sample.min(MAX_RECHECK_SAMPLE);
        let now = || chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        let mut summary = json!({
            "limit": limit,
            "candidates": 0,
            "sampled": 0,
            "succeeded": 0,
            "still_failing": 0,
            "skipped": [],
            "results": [],
            "min_gap_ms": RECHECK_MIN_GAP.as_millis() as u64,
            "started_at": now(),
        });
        let done = |summary: &mut Value, status: &str, reason: Option<&str>| {
            summary["status"] = json!(status);
            if let Some(r) = reason {
                summary["stopped_because"] = json!(r);
            }
            summary["finished_at"] = json!(now());
        };
        if limit == 0 {
            done(&mut summary, "off", None);
            stats["recheck"] = summary;
            return Ok(RecheckEnd::Done);
        }
        let mut conn = self.conn().await?;
        let (candidates, total) =
            store::recheck_candidates(&mut conn, self.crawl.id, i64::from(limit)).await?;
        drop(conn);
        summary["candidates"] = json!(total);
        if candidates.is_empty() {
            done(&mut summary, "nothing_to_recheck", None);
            stats["recheck"] = summary;
            return Ok(RecheckEnd::Done);
        }
        if self.time_hit.load(Ordering::Relaxed) || Instant::now() >= deadline {
            done(&mut summary, "skipped", Some("time_budget"));
            stats["recheck"] = summary;
            return Ok(RecheckEnd::Done);
        }
        let opts = RequestOptions {
            accept: Some("text/html,application/xhtml+xml;q=0.9,*/*;q=0.5"),
            timeout: self.page_options(),
            ..Default::default()
        };
        let timeout = self.page_options().unwrap_or(DEFAULT_PAGE_TIMEOUT);
        let mut skipped: Vec<Value> = Vec::new();
        let mut results: Vec<Value> = Vec::new();
        let (mut succeeded, mut still_failing) = (0u64, 0u64);
        let mut stopped: Option<&str> = None;
        let mut last_end = Instant::now();
        for c in candidates {
            if cancel.is_cancelled() {
                stopped = Some("worker_shutdown");
                break;
            }
            let mut conn = self.conn().await?;
            let flags = store::control_flags(&mut conn, self.crawl.id).await?;
            drop(conn);
            if flags.cancel {
                return Ok(RecheckEnd::Cancelled);
            }
            if flags.pause {
                stopped = Some("pause_requested");
                break;
            }
            let Ok(url) = Url::parse(&c.url) else {
                skipped.push(json!({"url": c.url, "reason": "invalid_url"}));
                continue;
            };
            if !self.robots.allowed(&urls::robots_path(&url)) {
                skipped.push(json!({"url": c.url, "reason": "robots"}));
                continue;
            }
            let hint = c
                .retry_after_s
                .and_then(|s| u64::try_from(s).ok())
                .map(Duration::from_secs);
            if hint.is_some_and(|h| h > RECHECK_MAX_RETRY_AFTER) {
                skipped.push(json!({
                    "url": c.url,
                    "reason": "retry_after_too_long",
                    "retry_after_s": c.retry_after_s,
                }));
                continue;
            }
            let host = url.host_str().unwrap_or_default().to_string();
            let gap = self
                .page_spacing()
                .max(RECHECK_MIN_GAP)
                .max(hint.unwrap_or_default())
                + self.penalty(&host);
            let wait = gap.saturating_sub(last_end.elapsed());
            if Instant::now() + wait + timeout > deadline {
                stopped = Some("time_budget");
                break;
            }
            tokio::select! {
                _ = cancel.cancelled() => {
                    stopped = Some("worker_shutdown");
                    break;
                }
                _ = tokio::time::sleep(wait) => {}
            }
            let gap_ms = last_end.elapsed().as_millis() as u64;
            let at = now();
            let r = self.fetch_paced(&url, &opts, gap).await;
            last_end = Instant::now();
            let mut obs = json!({"at": at, "gap_ms": gap_ms});
            match &r {
                Ok(f) => {
                    obs["status"] = json!(f.response.status);
                    obs["ms"] = json!(f.response.elapsed.as_millis() as u64);
                    if let Some(ra) = retry_after(&f.response) {
                        obs["retry_after_s"] = json!(ra.as_secs());
                    }
                    if !f.redirects.is_empty() {
                        obs["final_url"] = json!(f.response.url.as_str());
                    }
                    if f.response.status < 400 {
                        succeeded += 1;
                    } else {
                        still_failing += 1;
                    }
                }
                Err(e) => {
                    obs["error"] = json!(e.kind());
                    still_failing += 1;
                }
            }
            let mut conn = self.conn().await?;
            store::set_recheck(&mut conn, self.crawl.id, c.id, &obs).await?;
            drop(conn);
            results.push(json!({
                "url": c.url,
                "crawl_status": c.status_code,
                "crawl_error": c.error_kind,
                "recheck": obs,
            }));
        }
        summary["sampled"] = json!(results.len());
        summary["succeeded"] = json!(succeeded);
        summary["still_failing"] = json!(still_failing);
        summary["skipped"] = json!(skipped);
        summary["results"] = json!(results);
        done(
            &mut summary,
            if stopped.is_some() { "stopped" } else { "done" },
            stopped,
        );
        tracing::info!(
            crawl_id = %self.crawl.id,
            sampled = results.len(),
            succeeded,
            still_failing,
            "sequential recheck of failed pages finished"
        );
        stats["recheck"] = summary;
        Ok(RecheckEnd::Done)
    }

    async fn record_error(
        &self,
        item: &FrontierItem,
        e: &FetchError,
        observations: Value,
    ) -> Result<(), CrawlError> {
        let redirects = match e {
            FetchError::RedirectLoop { hops }
            | FetchError::TooManyRedirects { hops }
            | FetchError::RedirectBlocked { hops, .. } => hops.clone(),
            _ => vec![],
        };
        let mut conn = self.conn().await?;
        let snapshot = if redirects.is_empty() {
            None
        } else {
            Some(SnapshotData {
                status_code: redirects.first().map(|h| i32::from(h.status)),
                final_url: item.url.clone(),
                redirect_chain: json!(redirects
                    .iter()
                    .map(|h| json!({"url": h.url, "status": h.status}))
                    .collect::<Vec<_>>()),
                ..Default::default()
            })
        };
        store::record_fetch(
            &mut conn,
            &self.crawl,
            &FetchRecord {
                crawl_page_id: item.id,
                page_id: item.page_id,
                state: "failed",
                status_code: None,
                not_modified: false,
                indexable: Some(false),
                error_kind: Some(e.kind().to_string()),
                error: Some(e.to_string().chars().take(300).collect()),
                response_ms: None,
                signature: snapshot.as_ref().map(|_| signature(&[e.kind()])),
                new_snapshot: snapshot,
                etag: None,
                last_modified: None,
                links: vec![],
                observations: Some(observations),
            },
        )
        .await?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn record_page(
        &self,
        item: &FrontierItem,
        status: Option<i32>,
        not_modified: bool,
        indexable: Option<bool>,
        mut snapshot: SnapshotData,
        signature: String,
        etag: Option<String>,
        last_modified: Option<String>,
        links: Vec<(String, bool, &'static str, Option<String>)>,
        discovered: Vec<Discovered>,
        resources: Vec<(String, &'static str, bool)>,
        observations: Value,
    ) -> Result<(), CrawlError> {
        let mut conn = self.conn().await?;
        let response_ms = snapshot.response_ms;
        // A page stored by an older parser gets a new snapshot even when
        // nothing SEO-relevant changed, so its new facts are kept.
        let changed = item.latest_signature.as_deref() != Some(signature.as_str())
            || item.latest_snapshot_id.is_none()
            || snapshot.data.get("render_info").is_some()
            || (stale_parser(item) && snapshot.data.get("page").is_some());
        if changed {
            if let Some(prev_id) = item.latest_snapshot_id {
                // Keep what the page looked like before, for regression rules.
                let prev = store::snapshot_state(&mut conn, prev_id).await?;
                if let Value::Object(m) = &mut snapshot.data {
                    m.insert(
                        "previous".into(),
                        json!({
                            "status": prev.status_code,
                            "noindex": prev.meta_robots.iter().any(|d| d == "noindex" || d == "none")
                                || prev.x_robots_tag.as_deref().map(|x| x.to_ascii_lowercase().contains("noindex")).unwrap_or(false),
                            "canonical": prev.canonical,
                            "title": prev.title,
                        }),
                    );
                } else {
                    snapshot.data = json!({"previous": {"status": prev.status_code}});
                }
            }
        }
        let link_rows = self.link_rows(&mut conn, links).await?;
        store::record_fetch(
            &mut conn,
            &self.crawl,
            &FetchRecord {
                crawl_page_id: item.id,
                page_id: item.page_id,
                state: "done",
                status_code: status,
                not_modified,
                indexable,
                error_kind: None,
                error: None,
                response_ms,
                new_snapshot: changed.then_some(snapshot),
                signature: Some(signature),
                etag,
                last_modified,
                links: link_rows,
                observations: Some(observations),
            },
        )
        .await?;
        self.enqueue(&mut conn, discovered, resources).await
    }

    #[allow(clippy::too_many_arguments)]
    async fn record_unchanged(
        &self,
        item: &FrontierItem,
        status: Option<i32>,
        indexable: Option<bool>,
        links: Vec<(String, bool, &'static str, Option<String>)>,
        discovered: Vec<Discovered>,
        resources: Vec<(String, &'static str, bool)>,
        observations: Value,
    ) -> Result<(), CrawlError> {
        let mut conn = self.conn().await?;
        let link_rows = self.link_rows(&mut conn, links).await?;
        store::record_fetch(
            &mut conn,
            &self.crawl,
            &FetchRecord {
                crawl_page_id: item.id,
                page_id: item.page_id,
                state: "done",
                status_code: status,
                not_modified: true,
                indexable,
                error_kind: None,
                error: None,
                // A 304 is not a full response; it is not counted as page timing.
                response_ms: None,
                new_snapshot: None,
                signature: None,
                etag: None,
                last_modified: None,
                links: link_rows,
                observations: Some(observations),
            },
        )
        .await?;
        self.enqueue(&mut conn, discovered, resources).await
    }

    async fn link_rows(
        &self,
        conn: &mut sqlx::PgConnection,
        links: Vec<(String, bool, &'static str, Option<String>)>,
    ) -> Result<Vec<LinkRow>, CrawlError> {
        let internal: Vec<(String, Vec<u8>)> = links
            .iter()
            .filter(|(u, _, kind, _)| {
                *kind == "link"
                    && Url::parse(u)
                        .map(|x| self.scope.contains(&x))
                        .unwrap_or(false)
            })
            .map(|(u, ..)| (u.clone(), url_hash(u)))
            .collect();
        let ids: HashMap<Vec<u8>, Uuid> = store::page_ids_for(conn, &self.crawl, &internal)
            .await?
            .into_iter()
            .collect();
        Ok(links
            .into_iter()
            .map(|(u, nofollow, kind, anchor)| {
                let internal = Url::parse(&u)
                    .map(|x| self.scope.contains(&x))
                    .unwrap_or(false);
                let to_page_id = if kind == "link" && internal {
                    ids.get(&url_hash(&u)).copied()
                } else {
                    None
                };
                LinkRow {
                    to_url: u,
                    to_page_id,
                    kind,
                    internal,
                    nofollow,
                    anchor: anchor.map(|a| a.chars().take(300).collect()),
                }
            })
            .collect())
    }

    async fn enqueue(
        &self,
        conn: &mut sqlx::PgConnection,
        discovered: Vec<Discovered>,
        resources: Vec<(String, &'static str, bool)>,
    ) -> Result<(), CrawlError> {
        if !discovered.is_empty() {
            let offered = discovered.len() as u64;
            let added = store::discover(
                conn,
                &self.crawl,
                &discovered,
                i64::from(self.settings.max_pages),
            )
            .await?;
            if added < offered
                && store::frontier_size(conn, self.crawl.id).await?
                    >= i64::from(self.settings.max_pages)
            {
                self.budget_hit.store(true, Ordering::Relaxed);
            }
        }
        if !resources.is_empty() {
            let items: Vec<(String, Vec<u8>, &'static str, bool)> = resources
                .into_iter()
                .map(|(u, k, i)| {
                    let h = url_hash(&u);
                    (u, h, k, i)
                })
                .collect();
            store::add_resources(
                conn,
                &self.crawl,
                &items,
                i64::from(self.settings.max_resource_checks),
            )
            .await?;
        }
        Ok(())
    }

    /// HEAD requests (GET when HEAD is refused) for images and external links,
    /// `RESOURCE_CONCURRENCY` at a time as one continuous stream per round.
    /// Status checks of images and links. Returns false when it stopped at
    /// `deadline` with checks left.
    /// Checks outbound links and images. A person's Stop is read every
    /// [`CONTROL_INTERVAL`] here too (it used to be ignored until the whole
    /// phase ended), and checks still in flight are dropped at once.
    async fn check_resources(
        &self,
        cancel: &CancellationToken,
        deadline: Instant,
    ) -> Result<ResourceEnd, CrawlError> {
        let mut last_control = Instant::now();
        loop {
            if cancel.is_cancelled() {
                return Ok(ResourceEnd::Done);
            }
            if Instant::now() >= deadline {
                return Ok(ResourceEnd::TimeBudget);
            }
            if self.stop_requested().await? {
                return Ok(ResourceEnd::Cancelled);
            }
            let mut conn = self.conn().await?;
            let items = store::unchecked_resources(&mut conn, self.crawl.id, RESOURCE_PAGE).await?;
            drop(conn);
            if items.is_empty() {
                return Ok(ResourceEnd::Done);
            }
            let mut checks = futures::stream::iter(items)
                .map(|r| self.check_resource(r))
                .buffer_unordered(RESOURCE_CONCURRENCY);
            loop {
                // Wake when a check finishes, or after CONTROL_INTERVAL to read
                // the Stop flag while every check in flight is still slow.
                match tokio::time::timeout(CONTROL_INTERVAL, checks.next()).await {
                    Ok(Some(done)) => done?,
                    Ok(None) => break,
                    Err(_) => {}
                }
                if cancel.is_cancelled() {
                    return Ok(ResourceEnd::Done);
                }
                if Instant::now() >= deadline {
                    return Ok(ResourceEnd::TimeBudget);
                }
                if last_control.elapsed() >= CONTROL_INTERVAL {
                    last_control = Instant::now();
                    if self.stop_requested().await? {
                        return Ok(ResourceEnd::Cancelled);
                    }
                }
            }
        }
    }

    /// Whether a person asked to stop this crawl.
    async fn stop_requested(&self) -> Result<bool, CrawlError> {
        let mut conn = self.conn().await?;
        Ok(store::control_flags(&mut conn, self.crawl.id).await?.cancel)
    }

    async fn check_resource(&self, r: store::ResourceItem) -> Result<(), CrawlError> {
        let (status, err) = match Url::parse(&r.url) {
            Err(_) => (None, Some("invalid_url".to_string())),
            Ok(u) => {
                // The site's own hosts keep the page delay (and any robots.txt
                // crawl-delay); other hosts get the lighter resource spacing.
                let delay = if self.scope.contains(&u) {
                    self.page_spacing()
                } else {
                    self.delay.min(RESOURCE_DELAY)
                };
                let first = self.check_once(&u, delay).await;
                // One retry, after a pause, for answers that are often
                // temporary (rate limits, 5xx, timeouts). Only the second
                // answer is kept: a link is reported broken only when the
                // failure was reproduced.
                let again = match &first {
                    (Some(s), _) => u16::try_from(*s).map(retryable_status).unwrap_or(false),
                    (None, Some(kind)) => {
                        matches!(kind.as_str(), "timeout" | "connect" | "request")
                    }
                    _ => false,
                };
                if again && self.settings.max_retries > 0 {
                    self.retries.fetch_add(1, Ordering::Relaxed);
                    let wait = retry_wait(self.settings.retry_backoff_ms, 1, None);
                    // Only a 429 holds every check to that host; any other
                    // failure waits in its own slot.
                    if first.0 == Some(429) {
                        self.hold_host(u.host_str().unwrap_or_default(), wait).await;
                    } else {
                        tokio::time::sleep(wait).await;
                    }
                    self.check_once(&u, delay).await
                } else {
                    first
                }
            }
        };
        let mut conn = self.conn().await?;
        store::record_resource(&mut conn, r.id, status, err.as_deref()).await?;
        Ok(())
    }

    /// HEAD, falling back to a small GET when HEAD is refused.
    async fn check_once(&self, u: &Url, delay: Duration) -> (Option<i32>, Option<String>) {
        let timeout = self.page_options();
        let head = RequestOptions {
            method_head: true,
            max_body_bytes: Some(0),
            timeout,
            ..Default::default()
        };
        match self.fetch_paced(u, &head, delay).await {
            Ok(f) if matches!(f.response.status, 405 | 501) => {
                let get = RequestOptions {
                    max_body_bytes: Some(1024),
                    timeout,
                    ..Default::default()
                };
                match self.fetch_paced(u, &get, delay).await {
                    Ok(f) => (Some(i32::from(f.response.status)), None),
                    Err(e) => (None, Some(e.kind().to_string())),
                }
            }
            Ok(f) => (Some(i32::from(f.response.status)), None),
            Err(e) => (None, Some(e.kind().to_string())),
        }
    }
}

/// An X-Robots-Tag value that blocks indexing: `noindex` or `none`, with or
/// without a user-agent prefix such as `googlebot: noindex`.
fn x_robots_noindex(value: &str) -> bool {
    value.split(',').any(|d| {
        let d = d.trim().to_ascii_lowercase();
        let directive = d.rsplit(':').next().unwrap_or("").trim();
        directive == "noindex" || directive == "none"
    })
}

fn signature(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0u8]);
    }
    hex::encode(h.finalize())
}

fn etag(r: &seo_fetch::Response) -> Option<String> {
    r.header("etag").map(str::to_string)
}

fn last_modified(r: &seo_fetch::Response) -> Option<String> {
    r.header("last-modified").map(str::to_string)
}

/// The stored HTML of this page was read by an older parser version.
fn stale_parser(item: &FrontierItem) -> bool {
    item.parser_version
        .is_some_and(|v| v < crate::html::PARSER_VERSION as i32)
}

/// Response headers kept with snapshots (SEO and security relevant only;
/// never cookies or anything that could carry secrets).
fn interesting_headers(r: &seo_fetch::Response) -> Value {
    const KEEP: &[&str] = &[
        "content-type",
        "content-language",
        "cache-control",
        "etag",
        "last-modified",
        "x-robots-tag",
        "link",
        "strict-transport-security",
        "content-security-policy",
        "x-frame-options",
        "x-content-type-options",
        "referrer-policy",
        "permissions-policy",
        "server",
        "vary",
        "retry-after",
    ];
    let mut m = serde_json::Map::new();
    for k in KEEP.iter().chain(REQUEST_ID_HEADERS) {
        if let Some(v) = r.header(k) {
            m.insert(
                (*k).to_string(),
                json!(v.chars().take(1000).collect::<String>()),
            );
        }
    }
    Value::Object(m)
}

/// Builds the settings of a new crawl from the website record. Fails when
/// the configuration asks for something this server cannot do honestly.
pub fn settings_for(t: &seo_db::crawls::CrawlTarget) -> Result<CrawlSettings, String> {
    let c = &t.crawl_config;
    let get_u32 = |k: &str, d: u32, min: u32, max: u32| -> u32 {
        c.get(k)
            .and_then(Value::as_u64)
            .map(|v| v.clamp(u64::from(min), u64::from(max)) as u32)
            .unwrap_or(d)
    };
    let start_url = t
        .production_url
        .clone()
        .unwrap_or_else(|| format!("https://{}/", t.primary_domain));
    let start = Url::parse(&start_url).map_err(|e| format!("invalid start URL: {e}"))?;
    let mut hosts = vec![t.primary_domain.to_ascii_lowercase()];
    hosts.extend(t.domains.iter().map(|d| d.to_ascii_lowercase()));
    if let Some(h) = start.host_str() {
        hosts.push(h.to_ascii_lowercase());
    }
    hosts.sort();
    hosts.dedup();
    Ok(CrawlSettings {
        start_url: start.to_string(),
        scope_hosts: hosts,
        max_pages: get_u32("max_pages", 5000, 1, 100_000),
        max_depth: get_u32("max_depth", 10, 1, 50),
        concurrency_per_host: get_u32("concurrency_per_host", 4, 1, MAX_PARALLEL),
        min_delay_ms: get_u32("min_delay_ms", 500, 0, 60_000),
        render_javascript: c
            .get("render_javascript")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        keep_query_params: c
            .get("keep_query_params")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_ascii_lowercase)
                    .collect()
            })
            .unwrap_or_default(),
        check_external_links: c
            .get("check_external_links")
            .and_then(Value::as_bool)
            .unwrap_or(true),
        max_resource_checks: get_u32("max_resource_checks", 1000, 0, 20_000),
        max_retries: get_u32("max_retries", d_max_retries(), 0, MAX_RETRIES),
        retry_backoff_ms: get_u32("retry_backoff_ms", d_retry_backoff(), 100, 30_000),
        request_timeout_ms: c
            .get("request_timeout_ms")
            .and_then(Value::as_u64)
            .map(|v| v.clamp(1_000, 60_000) as u32),
        max_crawl_minutes: get_u32("max_crawl_minutes", d_max_minutes(), 1, 1440),
        recheck_failed_sample: get_u32(
            "recheck_failed_sample",
            d_recheck_sample(),
            0,
            MAX_RECHECK_SAMPLE,
        ),
        ai_user_agents: c
            .get("ai_user_agents")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .filter(|t| {
                        !t.is_empty()
                            && t.len() <= 64
                            && t.chars()
                                .all(|c| c.is_ascii_alphabetic() || c == '_' || c == '-')
                    })
                    .take(40)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default(),
    })
}

/// Job kind that runs (or resumes) a crawl. Payload: `{"crawl_id": ...}`.
pub const CRAWL_JOB: &str = "crawl.run";

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("{0}")]
    NotCrawlable(String),
    #[error("the website already has an active crawl")]
    AlreadyRunning,
    #[error(transparent)]
    Db(#[from] seo_db::DbError),
}

/// Creates a crawl for the website and queues the job that runs it, in the
/// caller's transaction.
pub async fn start_crawl(
    conn: &mut sqlx::PgConnection,
    website_id: Uuid,
    trigger: &str,
    requested_by: Option<Uuid>,
) -> Result<Crawl, StartError> {
    let target = store::crawl_target(conn, website_id).await?;
    if target.archived {
        return Err(StartError::NotCrawlable("the website is archived".into()));
    }
    let settings = settings_for(&target).map_err(StartError::NotCrawlable)?;
    let config =
        serde_json::to_value(&settings).map_err(|e| StartError::NotCrawlable(e.to_string()))?;
    let crawl = match store::create_crawl(
        conn,
        target.organization_id,
        &store::NewCrawl {
            website_id,
            trigger,
            requested_by,
            start_url: &settings.start_url,
            config: &config,
        },
    )
    .await
    {
        Ok(c) => c,
        Err(seo_db::DbError::Conflict(_)) => return Err(StartError::AlreadyRunning),
        Err(e) => return Err(e.into()),
    };
    enqueue_run(conn, &crawl, "start").await?;
    Ok(crawl)
}

/// Queues a run of an existing crawl (start or resume).
pub async fn enqueue_run(
    conn: &mut sqlx::PgConnection,
    crawl: &Crawl,
    reason: &str,
) -> Result<(), seo_db::DbError> {
    let key = format!("crawl:{}:{}:{}", crawl.id, reason, Uuid::now_v7());
    seo_job_engine::queue::enqueue(
        conn,
        &seo_job_engine::NewJob::new(
            Some(crawl.organization_id),
            CRAWL_JOB,
            json!({"crawl_id": crawl.id}),
        )
        .idempotency_key(key)
        .max_attempts(5),
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{
        is_throttle, page_spacing, retry_wait, retryable_status, x_robots_noindex, HostHealth,
        FRUITLESS_LIMIT, MAX_RETRY_WAIT, OVERLOAD_STREAK,
    };
    use std::time::Duration;

    #[test]
    fn retry_policy() {
        for s in [429, 500, 502, 503, 504, 520, 524] {
            assert!(retryable_status(s), "{s}");
        }
        for s in [200, 301, 404, 410, 501, 505] {
            assert!(!retryable_status(s), "{s}");
        }
        // Exponential from the base, never above the cap.
        assert_eq!(retry_wait(1000, 1, None), Duration::from_secs(1));
        assert_eq!(retry_wait(1000, 2, None), Duration::from_secs(2));
        assert_eq!(retry_wait(1000, 3, None), Duration::from_secs(4));
        assert_eq!(retry_wait(1000, 9, None), MAX_RETRY_WAIT);
        // Retry-After wins when longer, and is capped too.
        assert_eq!(
            retry_wait(1000, 1, Some(Duration::from_secs(7))),
            Duration::from_secs(7)
        );
        assert_eq!(
            retry_wait(1000, 1, Some(Duration::from_secs(3600))),
            MAX_RETRY_WAIT
        );
    }

    #[test]
    fn x_robots_tag_noindex_forms() {
        assert!(x_robots_noindex("noindex"));
        assert!(x_robots_noindex("NOINDEX, nofollow"));
        assert!(x_robots_noindex("none"));
        assert!(x_robots_noindex("googlebot: noindex"));
        assert!(x_robots_noindex("nofollow, googlebot: none"));
        assert!(!x_robots_noindex("nofollow"));
        assert!(!x_robots_noindex("noarchive, nosnippet"));
        assert!(!x_robots_noindex(
            "unavailable_after: 25 Jun 2010 15:00:00 PST"
        ));
    }

    #[test]
    fn a_bare_503_is_a_page_error_not_a_slow_down() {
        assert!(is_throttle(429, false));
        assert!(is_throttle(503, true));
        assert!(!is_throttle(503, false));
        assert!(!is_throttle(500, true));
    }

    #[test]
    fn parallel_requests_share_the_delay_but_keep_robots_crawl_delay() {
        let zero = Duration::ZERO;
        // 500 ms shared by 4 parallel requests: a start every 125 ms.
        assert_eq!(page_spacing(500, 4, zero), Duration::from_millis(125));
        // Never closer than 100 ms however many run in parallel.
        assert_eq!(page_spacing(500, 16, zero), Duration::from_millis(100));
        assert_eq!(page_spacing(500, 99, zero), Duration::from_millis(100));
        // A short delay is kept as given; no delay means no spacing.
        assert_eq!(page_spacing(50, 8, zero), Duration::from_millis(50));
        assert_eq!(page_spacing(0, 8, zero), zero);
        // robots.txt crawl-delay is never divided.
        assert_eq!(
            page_spacing(500, 8, Duration::from_secs(2)),
            Duration::from_secs(2)
        );
    }

    #[test]
    fn a_host_that_keeps_failing_is_spaced_out_and_retried_less() {
        let mut h = HostHealth::default();
        for _ in 1..OVERLOAD_STREAK {
            assert!(!h.failed());
        }
        assert!(
            h.failed(),
            "a long run of errors means the host is struggling"
        );
        assert!(h.struggling());
        for _ in 1..OVERLOAD_STREAK {
            assert!(!h.failed(), "one step of spacing per run, not per error");
        }
        assert!(h.failed());
        h.answered();
        assert!(!h.struggling(), "one good answer resets the streak");
        assert!(!h.failed());

        let mut h = HostHealth::default();
        for _ in 1..FRUITLESS_LIMIT {
            assert!(!h.retried(false));
        }
        assert!(h.retried(false), "retries are cut once they keep failing");
        assert!(h.reduced);
        assert!(!h.retried(false), "cut only once");
        assert!(!h.retried(true));
        assert!(!h.reduced, "a recovery brings full retries back");
    }
}
