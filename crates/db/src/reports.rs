//! Read-only aggregates used by the website report. Every query runs inside
//! the caller's tenant transaction, so row-level security applies.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::FromRow;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbResult, TenantTx};

/// Count of crawled URLs per HTTP status class (`2xx`, `3xx`, `4xx`, `5xx`)
/// or `failed` when no response was received.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Bucket {
    pub key: String,
    pub count: i64,
}

pub async fn status_classes(tx: &mut TenantTx, crawl_id: Uuid) -> DbResult<Vec<Bucket>> {
    Ok(sqlx::query_as(
        "SELECT CASE WHEN status_code IS NULL THEN 'failed'
                     ELSE (status_code / 100)::text || 'xx' END AS key,
                count(*) AS count
         FROM crawl_pages WHERE crawl_id = $1 AND state IN ('done', 'failed')
         GROUP BY 1 ORDER BY 1",
    )
    .bind(crawl_id)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn skip_reasons(tx: &mut TenantTx, crawl_id: Uuid) -> DbResult<Vec<Bucket>> {
    Ok(sqlx::query_as(
        "SELECT COALESCE(skip_reason, 'other') AS key, count(*) AS count
         FROM crawl_pages WHERE crawl_id = $1 AND state = 'skipped' GROUP BY 1 ORDER BY 2 DESC",
    )
    .bind(crawl_id)
    .fetch_all(tx.conn())
    .await?)
}

/// Depth at which the crawler discovered each 2xx page (links followed from
/// the start URL); depths of 6 and more are grouped as `6+`.
pub async fn depth_histogram(tx: &mut TenantTx, crawl_id: Uuid) -> DbResult<Vec<Bucket>> {
    Ok(sqlx::query_as(
        "SELECT CASE WHEN depth >= 6 THEN '6+' ELSE depth::text END AS key, count(*) AS count
         FROM crawl_pages WHERE crawl_id = $1 AND state = 'done' AND status_code BETWEEN 200 AND 299
         GROUP BY 1 ORDER BY 1",
    )
    .bind(crawl_id)
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Default, Serialize, FromRow, ToSchema)]
pub struct CoverageCounts {
    /// URLs that loaded as HTML with a 2xx answer (or an unchanged 304).
    /// Error pages and redirects are not counted here.
    pub html_ok: i64,
    /// Of `html_ok`: indexable as the crawler saw them.
    pub indexable: i64,
    /// Of `html_ok`: noindex, or canonical pointing elsewhere.
    pub non_indexable: i64,
    pub in_sitemap: i64,
    /// Indexable pages that are not listed in any sitemap.
    pub indexable_not_in_sitemap: i64,
    pub not_modified: i64,
    pub changed: i64,
    /// URLs that answered with a 4xx or 5xx status.
    #[sqlx(default)]
    pub error_pages: i64,
    /// URLs that answered with a redirect the crawler did not follow.
    #[sqlx(default)]
    pub redirects: i64,
    /// URLs that gave no answer (timeout, connection or TLS error).
    #[sqlx(default)]
    pub no_answer: i64,
}

pub async fn coverage(tx: &mut TenantTx, crawl_id: Uuid) -> DbResult<CoverageCounts> {
    // "Loaded" means a 2xx answer, or a 304 for a page that was 2xx before.
    // Error pages also carry indexable = false, so they must be excluded
    // here or they are counted as HTML pages that are not indexable.
    Ok(sqlx::query_as(
        "SELECT count(*) FILTER (WHERE loaded) AS html_ok,
                count(*) FILTER (WHERE loaded AND indexable) AS indexable,
                count(*) FILTER (WHERE loaded AND NOT indexable) AS non_indexable,
                count(*) FILTER (WHERE in_sitemap AND state IN ('done', 'failed')) AS in_sitemap,
                count(*) FILTER (WHERE loaded AND indexable AND NOT in_sitemap) AS indexable_not_in_sitemap,
                count(*) FILTER (WHERE not_modified) AS not_modified,
                count(*) FILTER (WHERE changed) AS changed,
                count(*) FILTER (WHERE status_code >= 400 AND state IN ('done', 'failed')) AS error_pages,
                count(*) FILTER (WHERE status_code BETWEEN 300 AND 399 AND NOT not_modified
                                   AND state IN ('done', 'failed')) AS redirects,
                count(*) FILTER (WHERE status_code IS NULL AND state = 'failed') AS no_answer
         FROM (SELECT *, indexable IS NOT NULL
                         AND (status_code BETWEEN 200 AND 299 OR not_modified) AS loaded
               FROM crawl_pages WHERE crawl_id = $1) p",
    )
    .bind(crawl_id)
    .fetch_one(tx.conn())
    .await?)
}

/// Server response times of the 2xx pages this crawl fetched, whether or not
/// they changed (redirect chains, 304 answers and failures are excluded).
#[derive(Debug, Clone, Default, Serialize, FromRow, ToSchema)]
pub struct Timing {
    pub samples: i64,
    pub p50_ms: Option<f64>,
    pub p90_ms: Option<f64>,
    pub max_ms: Option<i32>,
    /// Average word count of the HTML pages in this crawl.
    pub avg_words: Option<f64>,
    /// Median HTML size of the pages in this crawl (bytes, uncompressed).
    #[sqlx(default)]
    pub html_p50_bytes: Option<f64>,
    /// Largest HTML page in this crawl (bytes, uncompressed) and its URL.
    #[sqlx(default)]
    pub html_max_bytes: Option<i32>,
    #[sqlx(default)]
    pub heaviest_url: Option<String>,
}

pub async fn timing(tx: &mut TenantTx, crawl_id: Uuid) -> DbResult<Timing> {
    // Timing comes from crawl_pages because a snapshot (and its response_ms)
    // is only written when a page changed. Word counts come from the snapshot
    // each crawl page points at, which also covers unchanged pages.
    Ok(sqlx::query_as(
        "SELECT count(cp.response_ms) FILTER (WHERE cp.status_code BETWEEN 200 AND 299) AS samples,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY cp.response_ms)
                    FILTER (WHERE cp.status_code BETWEEN 200 AND 299) AS p50_ms,
                percentile_cont(0.9) WITHIN GROUP (ORDER BY cp.response_ms)
                    FILTER (WHERE cp.status_code BETWEEN 200 AND 299) AS p90_ms,
                max(cp.response_ms) FILTER (WHERE cp.status_code BETWEEN 200 AND 299) AS max_ms,
                avg(ps.word_count)::float8 AS avg_words,
                percentile_cont(0.5) WITHIN GROUP (ORDER BY ps.content_length)
                    FILTER (WHERE ps.content_type LIKE 'text/html%') AS html_p50_bytes,
                max(ps.content_length) FILTER (WHERE ps.content_type LIKE 'text/html%') AS html_max_bytes,
                (SELECT h.url FROM crawl_pages h
                   JOIN page_snapshots hs ON hs.id = h.snapshot_id
                  WHERE h.crawl_id = $1 AND h.state = 'done' AND hs.content_type LIKE 'text/html%'
                  ORDER BY hs.content_length DESC NULLS LAST, h.url LIMIT 1) AS heaviest_url
         FROM crawl_pages cp
         LEFT JOIN page_snapshots ps ON ps.id = cp.snapshot_id
         WHERE cp.crawl_id = $1 AND cp.state = 'done'",
    )
    .bind(crawl_id)
    .fetch_one(tx.conn())
    .await?)
}

/// Pages of this crawl with at least one open critical or high finding.
pub async fn pages_with_serious_findings(
    tx: &mut TenantTx,
    website_id: Uuid,
    crawl_id: Uuid,
) -> DbResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(DISTINCT cp.page_id) FROM crawl_pages cp
         JOIN findings f ON f.page_id = cp.page_id AND f.website_id = $1
         WHERE cp.crawl_id = $2 AND cp.state = 'done' AND f.status = 'open'
           AND f.last_crawl_id = $2 AND f.severity IN ('critical', 'high')",
    )
    .bind(website_id)
    .bind(crawl_id)
    .fetch_one(tx.conn())
    .await?)
}

/// Pages of this crawl with at least one open finding of any severity.
pub async fn pages_with_open_findings(
    tx: &mut TenantTx,
    website_id: Uuid,
    crawl_id: Uuid,
) -> DbResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(DISTINCT cp.page_id) FROM crawl_pages cp
         JOIN findings f ON f.page_id = cp.page_id AND f.website_id = $1
         WHERE cp.crawl_id = $2 AND cp.state = 'done' AND f.status = 'open' AND f.last_crawl_id = $2",
    )
    .bind(website_id)
    .bind(crawl_id)
    .fetch_one(tx.conn())
    .await?)
}

/// Pages of this crawl that were fetched (done), for the share above.
pub async fn pages_done(tx: &mut TenantTx, crawl_id: Uuid) -> DbResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM crawl_pages WHERE crawl_id = $1 AND state = 'done'",
    )
    .bind(crawl_id)
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct CategoryCount {
    pub category: String,
    pub severity: String,
    pub count: i64,
}

pub async fn open_by_category(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Vec<CategoryCount>> {
    Ok(sqlx::query_as(
        "SELECT category, severity, count(*) AS count FROM findings
         WHERE website_id = $1 AND status = 'open' GROUP BY 1, 2 ORDER BY 1, 2",
    )
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn status_counts(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Vec<Bucket>> {
    Ok(sqlx::query_as(
        "SELECT status AS key, count(*) AS count FROM findings WHERE website_id = $1 GROUP BY 1 ORDER BY 1",
    )
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn open_by_classification(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Vec<Bucket>> {
    Ok(sqlx::query_as(
        "SELECT classification AS key, count(*) AS count FROM findings
         WHERE website_id = $1 AND status = 'open' GROUP BY 1 ORDER BY 1",
    )
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?)
}

/// A finding that changed state in a given crawl.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct FindingChange {
    pub finding_id: Uuid,
    /// `opened`, `resolved` or `regressed`.
    pub kind: String,
    pub rule_id: String,
    pub severity: String,
    pub title: String,
    pub url: Option<String>,
}

/// Up to `limit` changes recorded by a crawl, most severe first.
pub async fn crawl_changes(
    tx: &mut TenantTx,
    crawl_id: Uuid,
    limit: i64,
) -> DbResult<Vec<FindingChange>> {
    Ok(sqlx::query_as(
        "SELECT e.finding_id, e.kind, f.rule_id, f.severity, f.title, f.url
         FROM finding_events e JOIN findings f ON f.id = e.finding_id
         WHERE e.crawl_id = $1 AND e.kind IN ('opened', 'resolved', 'regressed')
         ORDER BY CASE f.severity WHEN 'critical' THEN 0 WHEN 'high' THEN 1 WHEN 'medium' THEN 2
                  WHEN 'low' THEN 3 ELSE 4 END, e.kind, f.url NULLS FIRST
         LIMIT $2",
    )
    .bind(crawl_id)
    .bind(limit)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn crawl_change_counts(tx: &mut TenantTx, crawl_id: Uuid) -> DbResult<Vec<Bucket>> {
    Ok(sqlx::query_as(
        "SELECT kind AS key, count(*) AS count FROM finding_events
         WHERE crawl_id = $1 AND kind IN ('opened', 'resolved', 'regressed') GROUP BY 1 ORDER BY 1",
    )
    .bind(crawl_id)
    .fetch_all(tx.conn())
    .await?)
}

/// Pages ranked by the weight of their open findings.
#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct PageIssues {
    pub page_id: Uuid,
    pub url: String,
    pub open_findings: i64,
    pub critical: i64,
    pub high: i64,
    /// Sum of severity weights (critical 16, high 8, medium 4, low 2, info 1).
    pub weight: i64,
}

pub async fn worst_pages(
    tx: &mut TenantTx,
    website_id: Uuid,
    limit: i64,
) -> DbResult<Vec<PageIssues>> {
    Ok(sqlx::query_as(
        "SELECT f.page_id, p.url, count(*) AS open_findings,
                count(*) FILTER (WHERE f.severity = 'critical') AS critical,
                count(*) FILTER (WHERE f.severity = 'high') AS high,
                sum(CASE f.severity WHEN 'critical' THEN 16 WHEN 'high' THEN 8 WHEN 'medium' THEN 4
                    WHEN 'low' THEN 2 ELSE 1 END)::bigint AS weight
         FROM findings f JOIN pages p ON p.id = f.page_id
         WHERE f.website_id = $1 AND f.status = 'open' AND f.page_id IS NOT NULL
         GROUP BY f.page_id, p.url ORDER BY weight DESC, open_findings DESC, p.url LIMIT $2",
    )
    .bind(website_id)
    .bind(limit)
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct ImportantPage {
    pub page_id: Uuid,
    pub url: String,
    pub pagerank: f64,
    pub inlinks: Option<i32>,
    pub depth: i32,
}

/// Pages that receive the most internal link equity in this crawl.
pub async fn top_pages(
    tx: &mut TenantTx,
    crawl_id: Uuid,
    limit: i64,
) -> DbResult<Vec<ImportantPage>> {
    Ok(sqlx::query_as(
        "SELECT page_id, url, pagerank, inlinks, depth FROM crawl_pages
         WHERE crawl_id = $1 AND pagerank IS NOT NULL ORDER BY pagerank DESC, url LIMIT $2",
    )
    .bind(crawl_id)
    .bind(limit)
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct CrawlPoint {
    pub crawl_id: Uuid,
    pub finished_at: Option<DateTime<Utc>>,
    pub pages_crawled: i32,
    #[schema(value_type = Option<Object>)]
    pub analysis: Option<Value>,
}

/// Analysed crawls, oldest first (at most `limit`, the most recent ones).
pub async fn crawl_history(
    tx: &mut TenantTx,
    website_id: Uuid,
    limit: i64,
) -> DbResult<Vec<CrawlPoint>> {
    let mut rows: Vec<CrawlPoint> = sqlx::query_as(
        "SELECT id AS crawl_id, finished_at, pages_crawled, analysis FROM crawls
         WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT $2",
    )
    .bind(website_id)
    .bind(limit)
    .fetch_all(tx.conn())
    .await?;
    rows.reverse();
    Ok(rows)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct MonitorStatus {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    pub target: String,
    pub state: String,
    pub enabled: bool,
    pub last_checked_at: Option<DateTime<Utc>>,
    /// Share of checks in the last 30 days whose outcome was `up`.
    pub up_ratio_30d: Option<f64>,
    pub checks_30d: i64,
}

pub async fn monitor_status(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Vec<MonitorStatus>> {
    Ok(sqlx::query_as(
        "SELECT m.id, m.name, m.kind, m.target, m.state, m.enabled, m.last_checked_at,
                (count(c.id) FILTER (WHERE c.outcome = 'up'))::float8 / NULLIF(count(c.id), 0) AS up_ratio_30d,
                count(c.id) AS checks_30d
         FROM monitors m
         LEFT JOIN monitor_checks c ON c.monitor_id = m.id AND c.checked_at > now() - interval '30 days'
         WHERE m.website_id = $1
         GROUP BY m.id ORDER BY m.kind, m.name",
    )
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct IncidentSummary {
    pub id: Uuid,
    pub title: String,
    pub severity: String,
    pub status: String,
    pub opened_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
}

/// Active incidents plus those resolved in the last 30 days.
pub async fn recent_incidents(
    tx: &mut TenantTx,
    website_id: Uuid,
    limit: i64,
) -> DbResult<Vec<IncidentSummary>> {
    Ok(sqlx::query_as(
        "SELECT id, title, severity, status, opened_at, resolved_at FROM incidents
         WHERE website_id = $1 AND (status <> 'resolved' OR resolved_at > now() - interval '30 days')
         ORDER BY (status = 'resolved'), opened_at DESC LIMIT $2",
    )
    .bind(website_id)
    .bind(limit)
    .fetch_all(tx.conn())
    .await?)
}
