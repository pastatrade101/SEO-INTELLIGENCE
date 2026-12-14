//! Crawls, the URL registry, page snapshots and the per-crawl frontier.
//!
//! API-facing functions take a [`TenantTx`] (row-level security applies).
//! Runner functions take a plain connection from the worker pool and always
//! filter by crawl id, which carries the organization.

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbResult, TenantTx};
use seo_core::PageRequest;

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Crawl {
    pub id: Uuid,
    pub organization_id: Uuid,
    pub website_id: Uuid,
    /// `queued`, `running`, `paused`, `completed`, `cancelled` or `failed`.
    pub status: String,
    /// `manual` or `scheduled`.
    pub trigger: String,
    pub requested_by: Option<Uuid>,
    pub start_url: String,
    #[schema(value_type = Object)]
    pub config: Value,
    pub pause_requested: bool,
    pub cancel_requested: bool,
    /// Why the crawl stopped before visiting every URL (`page_budget`,
    /// `emergency_stop`, `robots_unavailable`, ...).
    pub stop_reason: Option<String>,
    pub pages_discovered: i32,
    pub pages_crawled: i32,
    pub pages_failed: i32,
    pub pages_not_modified: i32,
    pub pages_changed: i32,
    pub pages_skipped: i32,
    #[schema(value_type = Object)]
    pub stats: Value,
    /// Summary written after analysis: findings opened/resolved, graph stats.
    #[schema(value_type = Option<Object>)]
    pub analysis: Option<Value>,
    pub error: Option<String>,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

const CRAWL_COLS: &str = "id, organization_id, website_id, status, trigger, requested_by, start_url, config,
    pause_requested, cancel_requested, stop_reason, pages_discovered, pages_crawled, pages_failed,
    pages_not_modified, pages_changed, pages_skipped, stats, analysis, error, started_at, finished_at, created_at";

pub struct NewCrawl<'a> {
    pub website_id: Uuid,
    pub trigger: &'a str,
    pub requested_by: Option<Uuid>,
    pub start_url: &'a str,
    pub config: &'a Value,
}

/// Fails with [`DbError::Conflict`] when the website already has an active crawl.
pub async fn create_crawl(
    conn: &mut PgConnection,
    org_id: Uuid,
    c: &NewCrawl<'_>,
) -> DbResult<Crawl> {
    Ok(sqlx::query_as(&format!(
        "INSERT INTO crawls (id, organization_id, website_id, trigger, requested_by, start_url, config)
         VALUES ($1, $2, $3, $4, $5, $6, $7) RETURNING {CRAWL_COLS}"
    ))
    .bind(Uuid::now_v7())
    .bind(org_id)
    .bind(c.website_id)
    .bind(c.trigger)
    .bind(c.requested_by)
    .bind(c.start_url)
    .bind(c.config)
    .fetch_one(conn)
    .await?)
}

pub async fn get_crawl(tx: &mut TenantTx, id: Uuid) -> DbResult<Crawl> {
    Ok(
        sqlx::query_as(&format!("SELECT {CRAWL_COLS} FROM crawls WHERE id = $1"))
            .bind(id)
            .fetch_one(tx.conn())
            .await?,
    )
}

pub async fn load_crawl(conn: &mut PgConnection, id: Uuid) -> DbResult<Crawl> {
    Ok(
        sqlx::query_as(&format!("SELECT {CRAWL_COLS} FROM crawls WHERE id = $1"))
            .bind(id)
            .fetch_one(conn)
            .await?,
    )
}

pub async fn list_crawls(
    tx: &mut TenantTx,
    website_id: Uuid,
    page: &PageRequest,
) -> DbResult<Vec<Crawl>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {CRAWL_COLS} FROM crawls WHERE website_id = $1 AND id > $2 ORDER BY id LIMIT $3"
    ))
    .bind(website_id)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

pub async fn latest_crawl(conn: &mut PgConnection, website_id: Uuid) -> DbResult<Option<Crawl>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {CRAWL_COLS} FROM crawls WHERE website_id = $1 ORDER BY id DESC LIMIT 1"
    ))
    .bind(website_id)
    .fetch_optional(conn)
    .await?)
}

/// The newest crawl whose results have been analysed into findings.
pub async fn latest_analysed_crawl(
    conn: &mut PgConnection,
    website_id: Uuid,
) -> DbResult<Option<Crawl>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {CRAWL_COLS} FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1"
    ))
    .bind(website_id)
    .fetch_optional(conn)
    .await?)
}

/// The AI Answer Readiness analysis of a crawl, when one was stored.
pub async fn answer_readiness(conn: &mut PgConnection, crawl_id: Uuid) -> DbResult<Option<Value>> {
    Ok(
        sqlx::query_scalar::<_, Option<Value>>("SELECT answer_readiness FROM crawls WHERE id = $1")
            .bind(crawl_id)
            .fetch_optional(conn)
            .await?
            .flatten(),
    )
}

pub enum ControlOutcome {
    Updated(Box<Crawl>),
    /// The crawl is not in a state that allows this action.
    InvalidState(String),
}

/// Pause: a running crawl stops at its next checkpoint; a queued crawl
/// pauses immediately.
pub async fn request_pause(tx: &mut TenantTx, id: Uuid) -> DbResult<ControlOutcome> {
    let current = get_crawl(tx, id).await?;
    let sql = match current.status.as_str() {
        "running" => "UPDATE crawls SET pause_requested = true WHERE id = $1",
        "queued" => "UPDATE crawls SET status = 'paused', pause_requested = false WHERE id = $1",
        s => return Ok(ControlOutcome::InvalidState(s.to_string())),
    };
    sqlx::query(sql).bind(id).execute(tx.conn()).await?;
    Ok(ControlOutcome::Updated(Box::new(get_crawl(tx, id).await?)))
}

pub async fn request_cancel(tx: &mut TenantTx, id: Uuid) -> DbResult<ControlOutcome> {
    let current = get_crawl(tx, id).await?;
    let sql = match current.status.as_str() {
        "running" => "UPDATE crawls SET cancel_requested = true WHERE id = $1",
        // Fetching is over but the worker is still analysing: the worker reads
        // this flag before it stores anything and ends the crawl as cancelled.
        "completed" if current.analysis.is_none() => {
            "UPDATE crawls SET cancel_requested = true WHERE id = $1"
        }
        "queued" | "paused" => {
            "UPDATE crawls SET status = 'cancelled', stop_reason = 'cancelled', finished_at = now() WHERE id = $1"
        }
        s => return Ok(ControlOutcome::InvalidState(s.to_string())),
    };
    sqlx::query(sql).bind(id).execute(tx.conn()).await?;
    Ok(ControlOutcome::Updated(Box::new(get_crawl(tx, id).await?)))
}

/// Paused → queued. Conflict if another crawl of the website is active.
pub async fn resume(tx: &mut TenantTx, id: Uuid) -> DbResult<ControlOutcome> {
    let current = get_crawl(tx, id).await?;
    if current.status != "paused" {
        return Ok(ControlOutcome::InvalidState(current.status));
    }
    sqlx::query(
        "UPDATE crawls SET status = 'queued', pause_requested = false, stop_reason = NULL WHERE id = $1",
    )
    .bind(id)
    .execute(tx.conn())
    .await?;
    Ok(ControlOutcome::Updated(Box::new(get_crawl(tx, id).await?)))
}

// ------------------------------------------------------------------ runner

#[derive(Debug, Clone, Copy, Default)]
pub struct ControlFlags {
    pub pause: bool,
    pub cancel: bool,
}

pub async fn control_flags(conn: &mut PgConnection, id: Uuid) -> DbResult<ControlFlags> {
    let (pause, cancel): (bool, bool) =
        sqlx::query_as("SELECT pause_requested, cancel_requested FROM crawls WHERE id = $1")
            .bind(id)
            .fetch_one(conn)
            .await?;
    Ok(ControlFlags { pause, cancel })
}

/// queued/running → running. URLs left `fetching` by a crashed worker go
/// back to the queue. Returns false when the crawl is not runnable.
pub async fn mark_running(conn: &mut PgConnection, id: Uuid) -> DbResult<bool> {
    let n = sqlx::query(
        "UPDATE crawls SET status = 'running', started_at = COALESCE(started_at, now())
         WHERE id = $1 AND status IN ('queued', 'running')",
    )
    .bind(id)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if n == 0 {
        return Ok(false);
    }
    sqlx::query(
        "UPDATE crawl_pages SET state = 'queued' WHERE crawl_id = $1 AND state = 'fetching'",
    )
    .bind(id)
    .execute(conn)
    .await?;
    Ok(true)
}

pub async fn set_stats(conn: &mut PgConnection, id: Uuid, stats: &Value) -> DbResult<()> {
    sqlx::query("UPDATE crawls SET stats = $2 WHERE id = $1")
        .bind(id)
        .bind(stats)
        .execute(conn)
        .await?;
    Ok(())
}

/// [`set_stats`] for the save while pages are in flight: skipped, without
/// waiting, when another transaction holds the crawl's row. A page records its
/// counts on that row inside its own transaction, and that transaction commits
/// only when the crawl loop polls the page again; a loop waiting here for the
/// row would wait for ever. Returns false when it skipped (the next save
/// writes the stats).
pub async fn try_set_stats(conn: &mut PgConnection, id: Uuid, stats: &Value) -> DbResult<bool> {
    let done = sqlx::query(
        "UPDATE crawls SET stats = $2
         WHERE id = (SELECT id FROM crawls WHERE id = $1 FOR NO KEY UPDATE SKIP LOCKED)",
    )
    .bind(id)
    .bind(stats)
    .execute(conn)
    .await?;
    Ok(done.rows_affected() == 1)
}

/// Final state. `status` is `completed`, `paused`, `cancelled` or `failed`.
pub async fn finish(
    conn: &mut PgConnection,
    id: Uuid,
    status: &str,
    stop_reason: Option<&str>,
    error: Option<&str>,
) -> DbResult<()> {
    sqlx::query(
        "UPDATE crawls SET status = $2, stop_reason = $3, error = $4,
                pause_requested = false, cancel_requested = false,
                finished_at = CASE WHEN $2 = 'paused' THEN NULL ELSE now() END
         WHERE id = $1",
    )
    .bind(id)
    .bind(status)
    .bind(stop_reason)
    .bind(error)
    .execute(conn)
    .await?;
    Ok(())
}

pub async fn set_analysis(conn: &mut PgConnection, id: Uuid, analysis: &Value) -> DbResult<()> {
    // A Stop that came after the worker's last check is too late: the crawl
    // finished, so the flag is cleared with the analysis.
    sqlx::query("UPDATE crawls SET analysis = $2, cancel_requested = false WHERE id = $1")
        .bind(id)
        .bind(analysis)
        .execute(conn)
        .await?;
    Ok(())
}

/// Saves the robots.txt body the crawl fetched (see the `robots_txt` column).
pub async fn set_robots_txt(conn: &mut PgConnection, id: Uuid, body: Option<&str>) -> DbResult<()> {
    sqlx::query("UPDATE crawls SET robots_txt = $2 WHERE id = $1")
        .bind(id)
        .bind(body)
        .execute(conn)
        .await?;
    Ok(())
}

/// The robots.txt body saved by the crawl, if any.
pub async fn robots_txt(conn: &mut PgConnection, id: Uuid) -> DbResult<Option<String>> {
    Ok(
        sqlx::query_scalar::<_, Option<String>>("SELECT robots_txt FROM crawls WHERE id = $1")
            .bind(id)
            .fetch_optional(conn)
            .await?
            .flatten(),
    )
}

/// Saves the separate AI Answer Readiness analysis of a crawl.
pub async fn set_answer_readiness(
    conn: &mut PgConnection,
    id: Uuid,
    analysis: &Value,
) -> DbResult<()> {
    sqlx::query("UPDATE crawls SET answer_readiness = $2 WHERE id = $1")
        .bind(id)
        .bind(analysis)
        .execute(conn)
        .await?;
    Ok(())
}

/// A failed page that the end-of-crawl recheck may ask for again.
#[derive(Debug, Clone, FromRow)]
pub struct RecheckCandidate {
    pub id: Uuid,
    pub url: String,
    pub status_code: Option<i32>,
    pub error_kind: Option<String>,
    /// `Retry-After` (seconds) of the last answer, when the server sent one.
    pub retry_after_s: Option<i64>,
}

/// Pages of the crawl that ended with a server error (500, 502-504,
/// 520-524) or a transient network failure (timeout, connect, DNS, request),
/// shallowest first. Returns the first `limit` and the total number.
pub async fn recheck_candidates(
    conn: &mut PgConnection,
    crawl_id: Uuid,
    limit: i64,
) -> DbResult<(Vec<RecheckCandidate>, i64)> {
    const FILTER: &str = "crawl_id = $1
          AND ((status_code IN (500, 502, 503, 504) OR status_code BETWEEN 520 AND 524)
               OR (status_code IS NULL AND state = 'failed'
                   AND error_kind IN ('timeout', 'connect', 'dns', 'request')))";
    let total: i64 =
        sqlx::query_scalar(&format!("SELECT count(*) FROM crawl_pages WHERE {FILTER}"))
            .bind(crawl_id)
            .fetch_one(&mut *conn)
            .await?;
    let rows = sqlx::query_as::<_, RecheckCandidate>(&format!(
        "SELECT id, url, status_code, error_kind,
                (observations->-1->>'retry_after_s')::bigint AS retry_after_s
         FROM crawl_pages WHERE {FILTER}
         ORDER BY depth, url LIMIT $2"
    ))
    .bind(crawl_id)
    .bind(limit)
    .fetch_all(conn)
    .await?;
    Ok((rows, total))
}

/// Saves the result of the end-of-crawl sequential recheck of a failed page
/// in its own column. The page's crawl observations, recorded status, error
/// and content stay exactly as the crawl saw them.
pub async fn set_recheck(
    conn: &mut PgConnection,
    crawl_id: Uuid,
    crawl_page_id: Uuid,
    recheck: &Value,
) -> DbResult<()> {
    sqlx::query("UPDATE crawl_pages SET recheck = $3 WHERE crawl_id = $1 AND id = $2")
        .bind(crawl_id)
        .bind(crawl_page_id)
        .bind(recheck)
        .execute(conn)
        .await?;
    Ok(())
}

/// A URL found during the crawl (start URL, sitemap entry or link).
#[derive(Debug, Clone)]
pub struct Discovered {
    pub url: String,
    pub url_hash: Vec<u8>,
    pub depth: i32,
    pub priority: i16,
    pub from_page: Option<Uuid>,
    pub in_sitemap: bool,
    pub sitemap_lastmod: Option<String>,
    /// The sitemap file that listed the URL (sitemap entries only).
    pub sitemap_url: Option<String>,
}

/// Registers URLs in the website's page registry and adds the ones new to
/// this crawl to its frontier, as long as the page budget allows. Returns
/// the number of URLs newly added to the frontier.
pub async fn discover(
    conn: &mut PgConnection,
    crawl: &Crawl,
    items: &[Discovered],
    max_pages: i64,
) -> DbResult<u64> {
    if items.is_empty() {
        return Ok(0);
    }
    let urls: Vec<&str> = items.iter().map(|i| i.url.as_str()).collect();
    let hashes: Vec<&[u8]> = items.iter().map(|i| i.url_hash.as_slice()).collect();
    let depths: Vec<i32> = items.iter().map(|i| i.depth).collect();
    let prios: Vec<i16> = items.iter().map(|i| i.priority).collect();
    let froms: Vec<Option<Uuid>> = items.iter().map(|i| i.from_page).collect();
    let sitemaps: Vec<bool> = items.iter().map(|i| i.in_sitemap).collect();
    let lastmods: Vec<Option<&str>> = items.iter().map(|i| i.sitemap_lastmod.as_deref()).collect();
    let sitemap_urls: Vec<Option<&str>> = items.iter().map(|i| i.sitemap_url.as_deref()).collect();
    let ids: Vec<Uuid> = items.iter().map(|_| Uuid::now_v7()).collect();
    let cp_ids: Vec<Uuid> = items.iter().map(|_| Uuid::now_v7()).collect();

    // 1. Upsert pages. 2. Insert into the frontier up to the budget; URLs
    //    already in it get their sitemap flag / better priority merged.
    let added: i64 = sqlx::query_scalar(
        "WITH input AS (
             SELECT * FROM unnest($4::text[], $5::bytea[], $6::int[], $7::smallint[], $8::uuid[],
                                  $9::bool[], $10::text[], $11::uuid[], $12::uuid[], $14::text[])
                 AS t(url, url_hash, depth, priority, from_page, in_sitemap, lastmod, page_id, cp_id,
                      sitemap_url)
         ),
         up AS (
             INSERT INTO pages (id, organization_id, website_id, url, url_hash)
             SELECT DISTINCT ON (url_hash) page_id, $2, $3, url, url_hash FROM input
             ON CONFLICT (website_id, url_hash) DO UPDATE SET last_seen_at = pages.last_seen_at
             RETURNING id, url_hash
         ),
         budget AS (
             SELECT GREATEST($13 - (SELECT count(*) FROM crawl_pages WHERE crawl_id = $1), 0) AS room
         ),
         ranked AS (
             SELECT DISTINCT ON (up.id) i.*, up.id AS pid
             FROM input i JOIN up ON up.url_hash = i.url_hash
             ORDER BY up.id, i.in_sitemap DESC, i.depth
         ),
         merged AS (
             UPDATE crawl_pages cp SET
                 in_sitemap = cp.in_sitemap OR r.in_sitemap,
                 sitemap_lastmod = COALESCE(cp.sitemap_lastmod, r.lastmod),
                 sitemap_url = COALESCE(cp.sitemap_url, r.sitemap_url),
                 priority = LEAST(cp.priority, r.priority),
                 depth = CASE WHEN cp.state = 'queued' THEN LEAST(cp.depth, r.depth) ELSE cp.depth END
             FROM ranked r
             WHERE cp.crawl_id = $1 AND cp.page_id = r.pid
             RETURNING cp.page_id
         ),
         fresh AS (
             SELECT r.* FROM ranked r
             WHERE NOT EXISTS (SELECT 1 FROM crawl_pages cp WHERE cp.crawl_id = $1 AND cp.page_id = r.pid)
             ORDER BY r.priority, r.depth
             LIMIT (SELECT room FROM budget)
         ),
         ins AS (
             INSERT INTO crawl_pages (id, organization_id, crawl_id, page_id, url, depth, priority,
                                      discovered_from, in_sitemap, sitemap_lastmod, sitemap_url)
             SELECT cp_id, $2, $1, pid, url, depth, priority, from_page, in_sitemap, lastmod,
                    sitemap_url FROM fresh
             ON CONFLICT (crawl_id, page_id) DO NOTHING
             RETURNING 1
         )
         SELECT count(*) FROM ins",
    )
    .bind(crawl.id)
    .bind(crawl.organization_id)
    .bind(crawl.website_id)
    .bind(&urls)
    .bind(&hashes)
    .bind(&depths)
    .bind(&prios)
    .bind(&froms)
    .bind(&sitemaps)
    .bind(&lastmods)
    .bind(&ids)
    .bind(&cp_ids)
    .bind(max_pages)
    .bind(&sitemap_urls)
    .fetch_one(&mut *conn)
    .await?;
    if added > 0 {
        sqlx::query("UPDATE crawls SET pages_discovered = pages_discovered + $2 WHERE id = $1")
            .bind(crawl.id)
            .bind(added as i32)
            .execute(conn)
            .await?;
    }
    Ok(added as u64)
}

/// Number of URLs the crawl knows about (frontier size), for budget checks.
pub async fn frontier_size(conn: &mut PgConnection, crawl_id: Uuid) -> DbResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT count(*) FROM crawl_pages WHERE crawl_id = $1")
            .bind(crawl_id)
            .fetch_one(conn)
            .await?,
    )
}

#[derive(Debug, Clone, FromRow)]
pub struct FrontierItem {
    pub id: Uuid,
    pub page_id: Uuid,
    pub url: String,
    pub depth: i32,
    pub attempts: i16,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub latest_snapshot_id: Option<Uuid>,
    pub latest_signature: Option<String>,
    /// Parser version that read the stored snapshot's HTML (0 for one stored
    /// before versions were recorded). `None` when there is no stored HTML
    /// page (no snapshot, or a redirect, error or non-HTML answer).
    #[sqlx(default)]
    pub parser_version: Option<i32>,
}

/// Takes up to `n` queued URLs (best priority, then shallowest).
pub async fn claim_batch(
    conn: &mut PgConnection,
    crawl_id: Uuid,
    n: i64,
) -> DbResult<Vec<FrontierItem>> {
    Ok(sqlx::query_as(
        "WITH picked AS (
             SELECT id FROM crawl_pages
             WHERE crawl_id = $1 AND state = 'queued'
             ORDER BY priority, depth, id
             LIMIT $2
             FOR UPDATE SKIP LOCKED
         ),
         upd AS (
             UPDATE crawl_pages cp SET state = 'fetching', attempts = cp.attempts + 1
             FROM picked WHERE cp.id = picked.id
             RETURNING cp.id, cp.page_id, cp.url, cp.depth, cp.attempts
         )
         SELECT upd.id, upd.page_id, upd.url, upd.depth, upd.attempts,
                p.etag, p.last_modified, p.latest_snapshot_id, p.latest_signature,
                CASE WHEN s.data ? 'page'
                     THEN COALESCE((s.data->'page'->>'parser_version')::int, 0)
                END AS parser_version
         FROM upd JOIN pages p ON p.id = upd.page_id
         LEFT JOIN page_snapshots s ON s.id = p.latest_snapshot_id
         ORDER BY upd.depth, upd.id",
    )
    .bind(crawl_id)
    .bind(n)
    .fetch_all(conn)
    .await?)
}

/// Puts a URL back in the queue for another attempt.
pub async fn requeue(conn: &mut PgConnection, crawl_page_id: Uuid) -> DbResult<()> {
    sqlx::query("UPDATE crawl_pages SET state = 'queued', priority = priority + 50 WHERE id = $1")
        .bind(crawl_page_id)
        .execute(conn)
        .await?;
    Ok(())
}

pub async fn skip(
    conn: &mut PgConnection,
    crawl_id: Uuid,
    crawl_page_id: Uuid,
    reason: &str,
) -> DbResult<()> {
    sqlx::query("UPDATE crawl_pages SET state = 'skipped', skip_reason = $2, fetched_at = now() WHERE id = $1")
        .bind(crawl_page_id)
        .bind(reason)
        .execute(&mut *conn)
        .await?;
    sqlx::query("UPDATE crawls SET pages_skipped = pages_skipped + 1 WHERE id = $1")
        .bind(crawl_id)
        .execute(conn)
        .await?;
    Ok(())
}

/// New snapshot contents. Written only when the page changed.
#[derive(Debug, Clone, Default)]
pub struct SnapshotData {
    pub status_code: Option<i32>,
    pub final_url: String,
    pub redirect_chain: Value,
    pub content_type: Option<String>,
    pub content_length: Option<i32>,
    pub truncated: bool,
    pub response_ms: Option<i32>,
    pub headers: Value,
    pub title: Option<String>,
    pub meta_description: Option<String>,
    pub h1: Option<String>,
    pub canonical: Option<String>,
    pub meta_robots: Vec<String>,
    pub x_robots_tag: Option<String>,
    pub lang: Option<String>,
    pub word_count: Option<i32>,
    pub content_hash: Option<String>,
    pub simhash: Option<i64>,
    pub data: Value,
    pub text_content: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LinkRow {
    pub to_url: String,
    pub to_page_id: Option<Uuid>,
    pub kind: &'static str,
    pub internal: bool,
    pub nofollow: bool,
    pub anchor: Option<String>,
}

/// Everything learned from fetching one frontier URL.
#[derive(Debug, Clone)]
pub struct FetchRecord {
    pub crawl_page_id: Uuid,
    pub page_id: Uuid,
    /// `done` or `failed`.
    pub state: &'static str,
    pub status_code: Option<i32>,
    pub not_modified: bool,
    pub indexable: Option<bool>,
    pub error_kind: Option<String>,
    pub error: Option<String>,
    /// Server response time of this fetch (None for 304 answers and failures).
    /// Stored on the crawl page, so timing is known for unchanged pages too.
    pub response_ms: Option<i32>,
    /// Some when the page changed: a new snapshot is written.
    pub new_snapshot: Option<SnapshotData>,
    pub signature: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub links: Vec<LinkRow>,
    /// Every request made for this URL in the crawl (see migration
    /// 20261215000001). None keeps what is stored.
    pub observations: Option<Value>,
}

/// Records one fetch atomically: snapshot (when changed), page validators,
/// frontier state, outgoing links and crawl counters.
pub async fn record_fetch(conn: &mut PgConnection, crawl: &Crawl, r: &FetchRecord) -> DbResult<()> {
    let mut tx = sqlx::Connection::begin(&mut *conn).await?;
    let changed = r.new_snapshot.is_some();
    let snapshot_id: Option<Uuid> = if let Some(s) = &r.new_snapshot {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO page_snapshots (id, organization_id, page_id, crawl_id, fetched_at, status_code,
                 final_url, redirect_chain, content_type, content_length, truncated, response_ms, headers,
                 title, meta_description, h1, canonical, meta_robots, x_robots_tag, lang, word_count,
                 content_hash, simhash, data, text_content)
             VALUES ($1, $2, $3, $4, now(), $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17,
                     $18, $19, $20, $21, $22, $23, $24)",
        )
        .bind(id)
        .bind(crawl.organization_id)
        .bind(r.page_id)
        .bind(crawl.id)
        .bind(s.status_code)
        .bind(&s.final_url)
        .bind(&s.redirect_chain)
        .bind(&s.content_type)
        .bind(s.content_length)
        .bind(s.truncated)
        .bind(s.response_ms)
        .bind(&s.headers)
        .bind(&s.title)
        .bind(&s.meta_description)
        .bind(&s.h1)
        .bind(&s.canonical)
        .bind(&s.meta_robots)
        .bind(&s.x_robots_tag)
        .bind(&s.lang)
        .bind(s.word_count)
        .bind(&s.content_hash)
        .bind(s.simhash)
        .bind(&s.data)
        .bind(&s.text_content)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "UPDATE pages SET latest_snapshot_id = $2, latest_signature = $3, etag = $4, last_modified = $5,
                    last_seen_at = now(), last_crawl_id = $6
             WHERE id = $1",
        )
        .bind(r.page_id)
        .bind(id)
        .bind(&r.signature)
        .bind(&r.etag)
        .bind(&r.last_modified)
        .bind(crawl.id)
        .execute(&mut *tx)
        .await?;
        Some(id)
    } else {
        // Unchanged (or 304): keep the snapshot, refresh validators when given.
        let id: Option<Uuid> = sqlx::query_scalar(
            "UPDATE pages SET last_seen_at = now(), last_crawl_id = $2,
                    etag = COALESCE($3, etag), last_modified = COALESCE($4, last_modified)
             WHERE id = $1 RETURNING latest_snapshot_id",
        )
        .bind(r.page_id)
        .bind(crawl.id)
        .bind(&r.etag)
        .bind(&r.last_modified)
        .fetch_one(&mut *tx)
        .await?;
        id
    };

    sqlx::query(
        "UPDATE crawl_pages SET state = $2, status_code = $3, snapshot_id = $4, not_modified = $5,
                changed = $6, indexable = $7, error_kind = $8, error = $9, fetched_at = now(),
                outlinks = $10, response_ms = $11,
                observations = COALESCE($12, observations)
         WHERE id = $1",
    )
    .bind(r.crawl_page_id)
    .bind(r.state)
    .bind(r.status_code)
    .bind(if r.state == "done" { snapshot_id } else { None })
    .bind(r.not_modified)
    .bind(changed)
    .bind(r.indexable)
    .bind(&r.error_kind)
    .bind(&r.error)
    .bind(
        r.links
            .iter()
            .filter(|l| l.internal && l.kind == "link")
            .count() as i32,
    )
    .bind(r.response_ms)
    .bind(&r.observations)
    .execute(&mut *tx)
    .await?;

    if !r.links.is_empty() {
        let to_urls: Vec<&str> = r.links.iter().map(|l| l.to_url.as_str()).collect();
        let to_ids: Vec<Option<Uuid>> = r.links.iter().map(|l| l.to_page_id).collect();
        let kinds: Vec<&str> = r.links.iter().map(|l| l.kind).collect();
        let internal: Vec<bool> = r.links.iter().map(|l| l.internal).collect();
        let nofollow: Vec<bool> = r.links.iter().map(|l| l.nofollow).collect();
        let anchors: Vec<Option<&str>> = r.links.iter().map(|l| l.anchor.as_deref()).collect();
        sqlx::query(
            "INSERT INTO crawl_links (organization_id, crawl_id, from_page_id, to_url, to_page_id, kind,
                                      internal, nofollow, anchor)
             SELECT $1, $2, $3, t.u, t.p, t.k, t.i, t.n, t.a
             FROM unnest($4::text[], $5::uuid[], $6::text[], $7::bool[], $8::bool[], $9::text[])
                  AS t(u, p, k, i, n, a)",
        )
        .bind(crawl.organization_id)
        .bind(crawl.id)
        .bind(r.page_id)
        .bind(&to_urls)
        .bind(&to_ids)
        .bind(&kinds)
        .bind(&internal)
        .bind(&nofollow)
        .bind(&anchors)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query(
        "UPDATE crawls SET
             pages_crawled = pages_crawled + CASE WHEN $2 = 'done' THEN 1 ELSE 0 END,
             pages_failed = pages_failed + CASE WHEN $2 = 'failed' THEN 1 ELSE 0 END,
             pages_not_modified = pages_not_modified + CASE WHEN $3 THEN 1 ELSE 0 END,
             pages_changed = pages_changed + CASE WHEN $4 THEN 1 ELSE 0 END
         WHERE id = $1",
    )
    .bind(crawl.id)
    .bind(r.state)
    .bind(r.not_modified)
    .bind(changed)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}

/// Fields of a stored snapshot the runner needs: links for 304 responses
/// and the previous state for regression detection.
#[derive(Debug, Clone, FromRow)]
pub struct SnapshotState {
    pub status_code: Option<i32>,
    pub final_url: String,
    pub meta_robots: Vec<String>,
    pub x_robots_tag: Option<String>,
    pub canonical: Option<String>,
    pub title: Option<String>,
    pub content_hash: Option<String>,
    pub data: Value,
}

pub async fn snapshot_state(conn: &mut PgConnection, snapshot_id: Uuid) -> DbResult<SnapshotState> {
    Ok(sqlx::query_as(
        "SELECT status_code, final_url, meta_robots, x_robots_tag, canonical, title, content_hash, data
         FROM page_snapshots WHERE id = $1",
    )
    .bind(snapshot_id)
    .fetch_one(conn)
    .await?)
}

/// The website's project, for emergency-stop checks.
pub async fn website_project(conn: &mut PgConnection, website_id: Uuid) -> DbResult<Uuid> {
    Ok(
        sqlx::query_scalar("SELECT project_id FROM websites WHERE id = $1")
            .bind(website_id)
            .fetch_one(conn)
            .await?,
    )
}

/// Page ids for internal link targets, registering unknown URLs.
pub async fn page_ids_for(
    conn: &mut PgConnection,
    crawl: &Crawl,
    urls: &[(String, Vec<u8>)],
) -> DbResult<Vec<(Vec<u8>, Uuid)>> {
    if urls.is_empty() {
        return Ok(vec![]);
    }
    let u: Vec<&str> = urls.iter().map(|x| x.0.as_str()).collect();
    let h: Vec<&[u8]> = urls.iter().map(|x| x.1.as_slice()).collect();
    let ids: Vec<Uuid> = urls.iter().map(|_| Uuid::now_v7()).collect();
    Ok(sqlx::query_as(
        "WITH input AS (SELECT DISTINCT ON (h) * FROM unnest($3::text[], $4::bytea[], $5::uuid[]) AS t(u, h, id)),
         ins AS (
             INSERT INTO pages (id, organization_id, website_id, url, url_hash)
             SELECT id, $1, $2, u, h FROM input
             ON CONFLICT (website_id, url_hash) DO NOTHING
             RETURNING url_hash, id
         )
         SELECT url_hash, id FROM ins
         UNION ALL
         SELECT p.url_hash, p.id FROM pages p JOIN input i ON i.h = p.url_hash
         WHERE p.website_id = $2",
    )
    .bind(crawl.organization_id)
    .bind(crawl.website_id)
    .bind(&u)
    .bind(&h)
    .bind(&ids)
    .fetch_all(conn)
    .await?)
}

// ---------------------------------------------------------------- resources

pub async fn add_resources(
    conn: &mut PgConnection,
    crawl: &Crawl,
    items: &[(String, Vec<u8>, &'static str, bool)],
    max_total: i64,
) -> DbResult<()> {
    if items.is_empty() {
        return Ok(());
    }
    let u: Vec<&str> = items.iter().map(|x| x.0.as_str()).collect();
    let h: Vec<&[u8]> = items.iter().map(|x| x.1.as_slice()).collect();
    let k: Vec<&str> = items.iter().map(|x| x.2).collect();
    let i: Vec<bool> = items.iter().map(|x| x.3).collect();
    let ids: Vec<Uuid> = items.iter().map(|_| Uuid::now_v7()).collect();
    sqlx::query(
        "INSERT INTO crawl_resources (id, organization_id, crawl_id, url, url_hash, kind, internal)
         SELECT t.id, $1, $2, t.u, t.h, t.k, t.i
         FROM unnest($3::uuid[], $4::text[], $5::bytea[], $6::text[], $7::bool[]) AS t(id, u, h, k, i)
         LIMIT GREATEST($8 - (SELECT count(*) FROM crawl_resources WHERE crawl_id = $2), 0)
         ON CONFLICT (crawl_id, kind, url_hash) DO NOTHING",
    )
    .bind(crawl.organization_id)
    .bind(crawl.id)
    .bind(&ids)
    .bind(&u)
    .bind(&h)
    .bind(&k)
    .bind(&i)
    .bind(max_total)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, FromRow)]
pub struct ResourceItem {
    pub id: Uuid,
    pub url: String,
    pub kind: String,
}

pub async fn unchecked_resources(
    conn: &mut PgConnection,
    crawl_id: Uuid,
    n: i64,
) -> DbResult<Vec<ResourceItem>> {
    Ok(sqlx::query_as(
        "SELECT id, url, kind FROM crawl_resources WHERE crawl_id = $1 AND NOT checked ORDER BY id LIMIT $2",
    )
    .bind(crawl_id)
    .bind(n)
    .fetch_all(conn)
    .await?)
}

pub async fn record_resource(
    conn: &mut PgConnection,
    id: Uuid,
    status: Option<i32>,
    error_kind: Option<&str>,
) -> DbResult<()> {
    sqlx::query("UPDATE crawl_resources SET checked = true, status_code = $2, error_kind = $3 WHERE id = $1")
        .bind(id)
        .bind(status)
        .bind(error_kind)
        .execute(conn)
        .await?;
    Ok(())
}

// ------------------------------------------------------------- analysis I/O

/// One crawled URL with its snapshot fields, as the audit engine needs it.
#[derive(Debug, Clone, FromRow)]
pub struct AnalysisPage {
    pub crawl_page_id: Uuid,
    pub page_id: Uuid,
    pub url: String,
    pub state: String,
    pub skip_reason: Option<String>,
    pub depth: i32,
    pub in_sitemap: bool,
    pub status_code: Option<i32>,
    pub error_kind: Option<String>,
    pub final_url: Option<String>,
    pub redirect_chain: Option<Value>,
    pub content_type: Option<String>,
    pub headers: Option<Value>,
    pub title: Option<String>,
    pub meta_description: Option<String>,
    pub canonical: Option<String>,
    pub meta_robots: Option<Vec<String>>,
    pub x_robots_tag: Option<String>,
    pub lang: Option<String>,
    pub word_count: Option<i32>,
    pub content_hash: Option<String>,
    pub simhash: Option<i64>,
    pub data: Option<Value>,
    pub text_content: Option<String>,
    pub sitemap_url: Option<String>,
    pub observations: Option<Value>,
    /// End-of-crawl sequential recheck of a failed page, when one was made.
    pub recheck: Option<Value>,
    pub fetched_at: Option<DateTime<Utc>>,
    pub response_ms: Option<i32>,
    pub snapshot_crawl_id: Option<Uuid>,
}

pub async fn analysis_pages(
    conn: &mut PgConnection,
    crawl_id: Uuid,
) -> DbResult<Vec<AnalysisPage>> {
    Ok(sqlx::query_as(
        "SELECT cp.id AS crawl_page_id, cp.page_id, cp.url, cp.state, cp.skip_reason, cp.depth, cp.in_sitemap,
                cp.status_code, cp.error_kind,
                s.final_url, s.redirect_chain, s.content_type, s.headers, s.title, s.meta_description,
                s.canonical, s.meta_robots, s.x_robots_tag, s.lang, s.word_count, s.content_hash, s.simhash,
                s.data, s.text_content, cp.sitemap_url, cp.observations, cp.recheck, cp.fetched_at, cp.response_ms,
                s.crawl_id AS snapshot_crawl_id
         FROM crawl_pages cp LEFT JOIN page_snapshots s ON s.id = cp.snapshot_id
         WHERE cp.crawl_id = $1
         ORDER BY cp.depth, cp.id",
    )
    .bind(crawl_id)
    .fetch_all(conn)
    .await?)
}

#[derive(Debug, Clone, FromRow)]
pub struct AnalysisLink {
    pub from_page_id: Uuid,
    pub to_url: String,
    pub to_page_id: Option<Uuid>,
    pub kind: String,
    pub internal: bool,
    pub nofollow: bool,
    pub anchor: Option<String>,
}

pub async fn analysis_links(
    conn: &mut PgConnection,
    crawl_id: Uuid,
) -> DbResult<Vec<AnalysisLink>> {
    Ok(sqlx::query_as(
        "SELECT from_page_id, to_url, to_page_id, kind, internal, nofollow, anchor
         FROM crawl_links WHERE crawl_id = $1",
    )
    .bind(crawl_id)
    .fetch_all(conn)
    .await?)
}

#[derive(Debug, Clone, FromRow)]
pub struct AnalysisResource {
    pub url: String,
    pub kind: String,
    pub internal: bool,
    pub checked: bool,
    pub status_code: Option<i32>,
    pub error_kind: Option<String>,
}

pub async fn analysis_resources(
    conn: &mut PgConnection,
    crawl_id: Uuid,
) -> DbResult<Vec<AnalysisResource>> {
    Ok(sqlx::query_as(
        "SELECT url, kind, internal, checked, status_code, error_kind FROM crawl_resources WHERE crawl_id = $1",
    )
    .bind(crawl_id)
    .fetch_all(conn)
    .await?)
}

pub async fn store_graph_metrics(
    conn: &mut PgConnection,
    crawl_id: Uuid,
    rows: &[(Uuid, i32, f64)],
) -> DbResult<()> {
    let ids: Vec<Uuid> = rows.iter().map(|r| r.0).collect();
    let inl: Vec<i32> = rows.iter().map(|r| r.1).collect();
    let pr: Vec<f64> = rows.iter().map(|r| r.2).collect();
    sqlx::query(
        "UPDATE crawl_pages cp SET inlinks = t.i, pagerank = t.p
         FROM unnest($2::uuid[], $3::int[], $4::float8[]) AS t(id, i, p)
         WHERE cp.id = t.id AND cp.crawl_id = $1",
    )
    .bind(crawl_id)
    .bind(&ids)
    .bind(&inl)
    .bind(&pr)
    .execute(conn)
    .await?;
    Ok(())
}

// ------------------------------------------------------------------ reading

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct CrawlPage {
    pub id: Uuid,
    pub page_id: Uuid,
    pub url: String,
    pub state: String,
    pub skip_reason: Option<String>,
    pub depth: i32,
    pub in_sitemap: bool,
    pub status_code: Option<i32>,
    pub snapshot_id: Option<Uuid>,
    pub not_modified: bool,
    pub changed: bool,
    pub indexable: Option<bool>,
    pub error_kind: Option<String>,
    pub inlinks: Option<i32>,
    pub outlinks: Option<i32>,
    /// Internal importance (PageRank over internal followed links), sums to 1.
    pub pagerank: Option<f64>,
    pub fetched_at: Option<DateTime<Utc>>,
}

pub struct CrawlPageFilter<'a> {
    pub state: Option<&'a str>,
}

pub async fn list_crawl_pages(
    tx: &mut TenantTx,
    crawl_id: Uuid,
    f: &CrawlPageFilter<'_>,
    page: &PageRequest,
) -> DbResult<Vec<CrawlPage>> {
    Ok(sqlx::query_as(
        "SELECT id, page_id, url, state, skip_reason, depth, in_sitemap, status_code, snapshot_id,
                not_modified, changed, indexable, error_kind, inlinks, outlinks, pagerank, fetched_at
         FROM crawl_pages
         WHERE crawl_id = $1 AND ($2::text IS NULL OR state = $2) AND id > $3
         ORDER BY id LIMIT $4",
    )
    .bind(crawl_id)
    .bind(f.state)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct PageSummary {
    pub id: Uuid,
    pub website_id: Uuid,
    pub url: String,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub latest_snapshot_id: Option<Uuid>,
}

pub async fn list_pages(
    tx: &mut TenantTx,
    website_id: Uuid,
    url_contains: Option<&str>,
    page: &PageRequest,
) -> DbResult<Vec<PageSummary>> {
    let pattern = url_contains.map(crate::hierarchy::like_pattern);
    Ok(sqlx::query_as(
        "SELECT id, website_id, url, first_seen_at, last_seen_at, latest_snapshot_id FROM pages
         WHERE website_id = $1 AND ($2::text IS NULL OR url ILIKE $2) AND id > $3
         ORDER BY id LIMIT $4",
    )
    .bind(website_id)
    .bind(pattern)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get_page(tx: &mut TenantTx, id: Uuid) -> DbResult<PageSummary> {
    Ok(sqlx::query_as(
        "SELECT id, website_id, url, first_seen_at, last_seen_at, latest_snapshot_id FROM pages WHERE id = $1",
    )
    .bind(id)
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Snapshot {
    pub id: Uuid,
    pub page_id: Uuid,
    pub crawl_id: Uuid,
    pub fetched_at: DateTime<Utc>,
    pub status_code: Option<i32>,
    pub final_url: String,
    #[schema(value_type = Object)]
    pub redirect_chain: Value,
    pub content_type: Option<String>,
    pub content_length: Option<i32>,
    pub truncated: bool,
    pub response_ms: Option<i32>,
    #[schema(value_type = Object)]
    pub headers: Value,
    pub title: Option<String>,
    pub meta_description: Option<String>,
    pub h1: Option<String>,
    pub canonical: Option<String>,
    pub meta_robots: Vec<String>,
    pub x_robots_tag: Option<String>,
    pub lang: Option<String>,
    pub word_count: Option<i32>,
    pub content_hash: Option<String>,
    #[schema(value_type = Object)]
    pub data: Value,
}

const SNAPSHOT_COLS: &str = "id, page_id, crawl_id, fetched_at, status_code, final_url, redirect_chain,
    content_type, content_length, truncated, response_ms, headers, title, meta_description, h1, canonical,
    meta_robots, x_robots_tag, lang, word_count, content_hash, data";

/// Snapshot history of a page, newest first (capped at 100).
pub async fn list_snapshots(tx: &mut TenantTx, page_id: Uuid) -> DbResult<Vec<Snapshot>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {SNAPSHOT_COLS} FROM page_snapshots WHERE page_id = $1 ORDER BY fetched_at DESC LIMIT 100"
    ))
    .bind(page_id)
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get_snapshot(tx: &mut TenantTx, id: Uuid) -> DbResult<Snapshot> {
    Ok(sqlx::query_as(&format!(
        "SELECT {SNAPSHOT_COLS} FROM page_snapshots WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(tx.conn())
    .await?)
}

/// Deletes crawl link and resource rows of all but the latest `keep` crawls
/// per website, and monitor checks older than `check_days`.
pub async fn prune_history(conn: &mut PgConnection, keep: i64, check_days: i64) -> DbResult<u64> {
    let mut n = 0;
    for table in ["crawl_links", "crawl_resources"] {
        n += sqlx::query(&format!(
            "DELETE FROM {table} WHERE crawl_id IN (
                 SELECT id FROM (
                     SELECT id, row_number() OVER (PARTITION BY website_id ORDER BY id DESC) AS rn
                     FROM crawls WHERE status IN ('completed', 'cancelled', 'failed')
                 ) r WHERE rn > $1)"
        ))
        .bind(keep)
        .execute(&mut *conn)
        .await?
        .rows_affected();
    }
    n += sqlx::query(
        "DELETE FROM monitor_checks WHERE checked_at < now() - make_interval(days => $1::int)",
    )
    .bind(check_days as i32)
    .execute(conn)
    .await?
    .rows_affected();
    Ok(n)
}

/// What is needed to start a crawl of a website.
#[derive(Debug, Clone)]
pub struct CrawlTarget {
    pub website_id: Uuid,
    pub organization_id: Uuid,
    pub project_id: Uuid,
    pub primary_domain: String,
    pub crawl_config: Value,
    pub archived: bool,
    /// Hostnames from `website_domains`.
    pub domains: Vec<String>,
    /// Base URL of the production environment, when defined.
    pub production_url: Option<String>,
}

pub async fn crawl_target(conn: &mut PgConnection, website_id: Uuid) -> DbResult<CrawlTarget> {
    let (organization_id, project_id, primary_domain, crawl_config, archived): (
        Uuid,
        Uuid,
        String,
        Value,
        bool,
    ) = sqlx::query_as(
        "SELECT organization_id, project_id, primary_domain, crawl_config, archived_at IS NOT NULL
             FROM websites WHERE id = $1",
    )
    .bind(website_id)
    .fetch_one(&mut *conn)
    .await?;
    let domains: Vec<String> =
        sqlx::query_scalar("SELECT hostname FROM website_domains WHERE website_id = $1")
            .bind(website_id)
            .fetch_all(&mut *conn)
            .await?;
    let production_url: Option<String> = sqlx::query_scalar(
        "SELECT base_url FROM environments WHERE website_id = $1 AND kind = 'production' ORDER BY created_at LIMIT 1",
    )
    .bind(website_id)
    .fetch_optional(conn)
    .await?;
    Ok(CrawlTarget {
        website_id,
        organization_id,
        project_id,
        primary_domain,
        crawl_config,
        archived,
        domains,
        production_url,
    })
}

/// Websites with `crawl_config.recrawl_interval_hours` > 0 whose last crawl
/// started longer ago than that (or never), with no active crawl.
pub async fn due_scheduled_crawls(conn: &mut PgConnection, limit: i64) -> DbResult<Vec<Uuid>> {
    Ok(sqlx::query_scalar(
        "SELECT w.id FROM websites w
         WHERE w.archived_at IS NULL
           AND COALESCE((w.crawl_config->>'recrawl_interval_hours')::int, 0) > 0
           AND NOT EXISTS (SELECT 1 FROM crawls c WHERE c.website_id = w.id AND c.status IN ('queued', 'running'))
           AND COALESCE((SELECT max(c.created_at) FROM crawls c WHERE c.website_id = w.id), 'epoch'::timestamptz)
               < now() - make_interval(hours => (w.crawl_config->>'recrawl_interval_hours')::int)
         ORDER BY w.id LIMIT $1",
    )
    .bind(limit)
    .fetch_all(conn)
    .await?)
}
