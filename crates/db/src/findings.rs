//! Findings lifecycle, internal link opportunities and the action plan.
//!
//! Lifecycle: a finding is `open` when first detected. If a later crawl
//! that covered its page (or the whole site, for site-level findings) no
//! longer detects it, it becomes `resolved`. Detected again after that, it
//! is reopened and counted as a regression. `ignored` is set by people and
//! is kept while the issue is still detected. Every transition is recorded
//! in `finding_events`.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;
use sqlx::{FromRow, PgConnection};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::{DbResult, TenantTx};
use seo_core::PageRequest;

/// A finding produced by the audit engine for one crawl.
#[derive(Debug, Clone)]
pub struct Candidate {
    pub rule_id: String,
    pub fingerprint: String,
    pub page_id: Option<Uuid>,
    pub url: Option<String>,
    pub category: String,
    pub severity: String,
    pub confidence: f32,
    pub classification: String,
    pub title: String,
    pub evidence: Value,
    pub recommendation: String,
    pub effort: String,
    pub impact: String,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct ReconcileOutcome {
    pub opened: u64,
    pub regressed: u64,
    pub resolved: u64,
    pub still_open: u64,
    /// New or regressed findings, for incident creation: (id, severity, title).
    #[serde(skip)]
    pub new_or_regressed: Vec<(Uuid, String, String)>,
}

/// Applies one crawl's candidates to the website's findings.
///
/// `covered_pages`: pages this crawl fetched successfully enough to re-check
/// (the caller leaves out failed fetches and 5xx/429 answers: a page that
/// could not be read proves nothing about its other findings). Their open
/// findings that were not detected again are resolved. `site_covered` allows
/// site-level findings to be resolved after a complete crawl. Unreached pages
/// remain open because absence from the crawl does not prove a fix.
#[allow(clippy::too_many_arguments)]
pub async fn reconcile(
    conn: &mut PgConnection,
    org_id: Uuid,
    website_id: Uuid,
    crawl_id: Uuid,
    candidates: &[Candidate],
    covered_pages: &[Uuid],
    rendered_pages: &[Uuid],
    site_covered: bool,
) -> DbResult<ReconcileOutcome> {
    let mut out = ReconcileOutcome::default();
    let mut tx = sqlx::Connection::begin(&mut *conn).await?;

    // Previous status of every candidate key.
    let rules: Vec<&str> = candidates.iter().map(|c| c.rule_id.as_str()).collect();
    let fps: Vec<&str> = candidates.iter().map(|c| c.fingerprint.as_str()).collect();
    let prev: Vec<(String, String, String)> = sqlx::query_as(
        "SELECT f.rule_id, f.fingerprint, f.status FROM findings f
         JOIN unnest($2::text[], $3::text[]) AS t(r, fp) ON f.rule_id = t.r AND f.fingerprint = t.fp
         WHERE f.website_id = $1",
    )
    .bind(website_id)
    .bind(&rules)
    .bind(&fps)
    .fetch_all(&mut *tx)
    .await?;
    let prev: HashMap<(String, String), String> =
        prev.into_iter().map(|(r, f, s)| ((r, f), s)).collect();

    for c in candidates {
        let (id,): (Uuid,) = sqlx::query_as(
            "INSERT INTO findings (id, organization_id, website_id, rule_id, fingerprint, page_id, url,
                 category, severity, confidence, classification, title, evidence, recommendation, effort,
                 impact, first_seen_at, last_seen_at, detected_at, last_crawl_id)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                     now(), now(), now(), $17)
             ON CONFLICT (website_id, rule_id, fingerprint) DO UPDATE SET
                 page_id = EXCLUDED.page_id, url = EXCLUDED.url, category = EXCLUDED.category,
                 severity = EXCLUDED.severity, confidence = EXCLUDED.confidence,
                 classification = EXCLUDED.classification, title = EXCLUDED.title,
                 evidence = EXCLUDED.evidence, recommendation = EXCLUDED.recommendation,
                 effort = EXCLUDED.effort, impact = EXCLUDED.impact,
                 last_seen_at = now(), last_crawl_id = EXCLUDED.last_crawl_id,
                 times_seen = CASE WHEN findings.status = 'resolved' THEN 1
                                   WHEN findings.last_crawl_id IS DISTINCT FROM EXCLUDED.last_crawl_id
                                       THEN findings.times_seen + 1
                                   ELSE findings.times_seen END,
                 status = CASE WHEN findings.status = 'resolved' THEN 'open' ELSE findings.status END,
                 detected_at = CASE WHEN findings.status = 'resolved' THEN now() ELSE findings.detected_at END,
                 resolved_at = CASE WHEN findings.status = 'resolved' THEN NULL ELSE findings.resolved_at END,
                 regression_count = findings.regression_count
                     + CASE WHEN findings.status = 'resolved' THEN 1 ELSE 0 END
             RETURNING id",
        )
        .bind(Uuid::now_v7())
        .bind(org_id)
        .bind(website_id)
        .bind(&c.rule_id)
        .bind(&c.fingerprint)
        .bind(c.page_id)
        .bind(&c.url)
        .bind(&c.category)
        .bind(&c.severity)
        .bind(c.confidence)
        .bind(&c.classification)
        .bind(&c.title)
        .bind(&c.evidence)
        .bind(&c.recommendation)
        .bind(&c.effort)
        .bind(&c.impact)
        .bind(crawl_id)
        .fetch_one(&mut *tx)
        .await?;

        let event = match prev
            .get(&(c.rule_id.clone(), c.fingerprint.clone()))
            .map(String::as_str)
        {
            None => {
                out.opened += 1;
                Some("opened")
            }
            Some("resolved") => {
                out.regressed += 1;
                Some("regressed")
            }
            Some(_) => {
                out.still_open += 1;
                None
            }
        };
        if let Some(kind) = event {
            out.new_or_regressed
                .push((id, c.severity.clone(), c.title.clone()));
            insert_event(&mut tx, org_id, id, kind, Some(crawl_id), None, None).await?;
        }
    }

    // Resolve what this crawl verified as gone.
    let resolved: Vec<(Uuid,)> = sqlx::query_as(
        "UPDATE findings SET status = 'resolved', resolved_at = now()
         WHERE website_id = $1 AND status = 'open'
           AND (last_crawl_id IS DISTINCT FROM $2)
           AND ((page_id IS NOT NULL AND page_id = ANY($3)) OR (page_id IS NULL AND $4))
           AND (rule_id <> 'javascript.rendered_difference' OR page_id = ANY($5))
         RETURNING id",
    )
    .bind(website_id)
    .bind(crawl_id)
    .bind(covered_pages)
    .bind(site_covered)
    .bind(rendered_pages)
    .fetch_all(&mut *tx)
    .await?;
    for (id,) in &resolved {
        insert_event(&mut tx, org_id, *id, "resolved", Some(crawl_id), None, None).await?;
    }
    out.resolved = resolved.len() as u64;

    tx.commit().await?;
    Ok(out)
}

async fn insert_event(
    conn: &mut PgConnection,
    org_id: Uuid,
    finding_id: Uuid,
    kind: &str,
    crawl_id: Option<Uuid>,
    actor: Option<Uuid>,
    note: Option<&str>,
) -> DbResult<()> {
    sqlx::query(
        "INSERT INTO finding_events (id, organization_id, finding_id, kind, crawl_id, actor_user_id, note)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::now_v7())
    .bind(org_id)
    .bind(finding_id)
    .bind(kind)
    .bind(crawl_id)
    .bind(actor)
    .bind(note)
    .execute(conn)
    .await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct Finding {
    pub id: Uuid,
    pub website_id: Uuid,
    /// Stable rule identifier, e.g. `title.missing`.
    pub rule_id: String,
    pub page_id: Option<Uuid>,
    pub url: Option<String>,
    pub category: String,
    /// `critical`, `high`, `medium`, `low` or `info`.
    pub severity: String,
    /// 0-1: how sure the engine is that this is a real problem.
    pub confidence: f32,
    /// `error` (confirmed problem), `best_practice`, `heuristic` or `experimental`.
    pub classification: String,
    pub title: String,
    #[schema(value_type = Object)]
    pub evidence: Value,
    pub recommendation: String,
    /// `low`, `medium` or `high`.
    pub effort: String,
    pub impact: String,
    /// `open`, `resolved` or `ignored`.
    pub status: String,
    pub status_note: Option<String>,
    pub first_seen_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub detected_at: DateTime<Utc>,
    pub resolved_at: Option<DateTime<Utc>>,
    pub last_crawl_id: Option<Uuid>,
    pub regression_count: i32,
    /// Consecutive crawls that reported the finding (reset when it is
    /// reopened). 2 or more means it persisted across crawls.
    pub times_seen: i32,
    /// Lifecycle relative to the latest analysed crawl.
    pub latest_state: String,
    /// Latest crawl result for the finding's page, when reached.
    pub latest_crawl_status: Option<String>,
    /// Actual final HTTP response; 304 means cached content was reused.
    pub latest_http_status: Option<i32>,
    pub cached_http_status: Option<i32>,
    pub last_observed_language: Option<String>,
    pub last_observed_canonical: Option<String>,
    #[schema(value_type = Object)]
    pub last_observed_hreflang: serde_json::Value,
}

const FINDING_COLS: &str = "id, website_id, rule_id, page_id, url, category, severity, confidence,
    classification, title, evidence, recommendation, effort, impact, status, status_note, first_seen_at,
    last_seen_at, detected_at, resolved_at, last_crawl_id, regression_count, times_seen,
    CASE
      WHEN status = 'ignored' THEN 'ignored'
      WHEN status = 'resolved' THEN 'resolved'
      WHEN last_crawl_id IS DISTINCT FROM (SELECT id FROM crawls WHERE website_id = findings.website_id AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1) THEN 'not_rechecked'
      WHEN EXISTS (SELECT 1 FROM finding_events e WHERE e.finding_id = findings.id AND e.kind = 'regressed' AND e.crawl_id = findings.last_crawl_id) THEN 'returned'
      WHEN EXISTS (SELECT 1 FROM finding_events e WHERE e.finding_id = findings.id AND e.kind = 'opened' AND e.crawl_id = findings.last_crawl_id) THEN 'new'
      ELSE 'observed_latest'
    END AS latest_state,
    (SELECT cp.state FROM crawl_pages cp WHERE cp.page_id = findings.page_id AND cp.crawl_id = (SELECT id FROM crawls WHERE website_id = findings.website_id AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)) AS latest_crawl_status,
    (SELECT COALESCE((cp.observations->-1->>'status')::int, CASE WHEN cp.not_modified THEN 304 ELSE cp.status_code END) FROM crawl_pages cp WHERE cp.page_id = findings.page_id AND cp.crawl_id = (SELECT id FROM crawls WHERE website_id = findings.website_id AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)) AS latest_http_status,
    (SELECT CASE WHEN cp.not_modified THEN cp.status_code END FROM crawl_pages cp WHERE cp.page_id = findings.page_id AND cp.crawl_id = (SELECT id FROM crawls WHERE website_id = findings.website_id AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)) AS cached_http_status,
    (SELECT s.lang FROM crawl_pages cp JOIN page_snapshots s ON s.id = cp.snapshot_id WHERE cp.page_id = findings.page_id AND cp.crawl_id = findings.last_crawl_id) AS last_observed_language,
    (SELECT s.canonical FROM crawl_pages cp JOIN page_snapshots s ON s.id = cp.snapshot_id WHERE cp.page_id = findings.page_id AND cp.crawl_id = findings.last_crawl_id) AS last_observed_canonical,
    COALESCE((SELECT s.data->'page'->'hreflang' FROM crawl_pages cp JOIN page_snapshots s ON s.id = cp.snapshot_id WHERE cp.page_id = findings.page_id AND cp.crawl_id = findings.last_crawl_id), '[]'::jsonb) AS last_observed_hreflang";

#[derive(Debug, Clone, Default)]
pub struct FindingFilter {
    pub status: Option<String>,
    pub severity: Option<String>,
    pub category: Option<String>,
    pub rule_id: Option<String>,
    pub page_id: Option<Uuid>,
}

pub async fn list_findings(
    tx: &mut TenantTx,
    website_id: Uuid,
    f: &FindingFilter,
    page: &PageRequest,
) -> DbResult<Vec<Finding>> {
    Ok(sqlx::query_as(&format!(
        "SELECT {FINDING_COLS} FROM findings
         WHERE website_id = $1
           AND ($2::text IS NULL OR status = $2)
           AND ($3::text IS NULL OR severity = $3)
           AND ($4::text IS NULL OR category = $4)
           AND ($5::text IS NULL OR rule_id = $5)
           AND ($6::uuid IS NULL OR page_id = $6)
           AND id > $7
         ORDER BY id LIMIT $8"
    ))
    .bind(website_id)
    .bind(&f.status)
    .bind(&f.severity)
    .bind(&f.category)
    .bind(&f.rule_id)
    .bind(f.page_id)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

pub async fn get_finding(tx: &mut TenantTx, id: Uuid) -> DbResult<Finding> {
    Ok(sqlx::query_as(&format!(
        "SELECT {FINDING_COLS} FROM findings WHERE id = $1"
    ))
    .bind(id)
    .fetch_one(tx.conn())
    .await?)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct FindingEvent {
    pub id: Uuid,
    /// `opened`, `resolved`, `regressed`, `ignored` or `reopened`.
    pub kind: String,
    pub crawl_id: Option<Uuid>,
    pub actor_user_id: Option<Uuid>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

pub async fn finding_events(tx: &mut TenantTx, finding_id: Uuid) -> DbResult<Vec<FindingEvent>> {
    Ok(sqlx::query_as(
        "SELECT id, kind, crawl_id, actor_user_id, note, created_at FROM finding_events
         WHERE finding_id = $1 ORDER BY created_at, id LIMIT 500",
    )
    .bind(finding_id)
    .fetch_all(tx.conn())
    .await?)
}

/// People can ignore a finding (accepted / not applicable) or reopen it.
/// Resolution is only ever set by a crawl that verifies the fix.
pub async fn set_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
    note: Option<&str>,
    actor: Uuid,
) -> DbResult<Finding> {
    let current = get_finding(tx, id).await?;
    let event = match (current.status.as_str(), status) {
        (s, t) if s == t => None,
        (_, "ignored") => Some("ignored"),
        (_, "open") => Some("reopened"),
        _ => None,
    };
    sqlx::query(
        "UPDATE findings SET status = $2, status_note = $3, resolved_at = NULL WHERE id = $1",
    )
    .bind(id)
    .bind(status)
    .bind(note)
    .execute(tx.conn())
    .await?;
    if let Some(kind) = event {
        let org = tx.org_id();
        insert_event(tx.conn(), org, id, kind, None, Some(actor), note).await?;
    }
    get_finding(tx, id).await
}

/// Ordering weight of a severity (critical highest).
pub fn severity_weight(s: &str) -> u8 {
    match s {
        "critical" => 5,
        "high" => 4,
        "medium" => 3,
        "low" => 2,
        _ => 1,
    }
}

// ------------------------------------------------------------- action plan

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct ActionItem {
    pub rule_id: String,
    pub category: String,
    pub severity: String,
    pub classification: String,
    pub title: String,
    pub recommendation: String,
    pub effort: String,
    pub impact: String,
    /// Number of open occurrences (findings) of the rule. For page rules this
    /// is one per page; for site rules it counts site-level findings.
    pub affected: i64,
    /// Distinct pages with at least one open occurrence (0 for site-level
    /// rules).
    pub affected_pages: i64,
    /// Open occurrences observed in the latest analysed crawl.
    pub observed_latest: i64,
    /// Open occurrences last observed in an earlier crawl.
    pub not_rechecked: i64,
    pub regressions: i64,
    /// Up to five affected URLs, as examples.
    pub example_urls: Vec<String>,
    /// Average confidence of the open occurrences (0-1).
    pub confidence: f64,
    /// Occurrences whose evidence says every attempt in the crawl failed.
    pub reproduced: i64,
    /// Occurrences seen once (no retry) in the crawl.
    pub observed_once: i64,
    /// Occurrences reported by 2 or more consecutive crawls.
    pub persistent: i64,
    /// The other rule most of this group's occurrences are related to (the
    /// same failing destination, or the same placeholder response), shown
    /// only when it covers most of the group. A shared URL, not a confirmed
    /// cause.
    pub depends_on: Option<String>,
    /// Occurrences related to another rule's findings.
    pub dependent: i64,
    /// The rule most occurrences in the latest crawl are related to, however
    /// few they are. The health score charges those occurrences once, with
    /// that rule.
    #[sqlx(default)]
    pub related_rule: Option<String>,
    /// Occurrences observed in the latest crawl that are related to another
    /// rule's findings.
    #[sqlx(default)]
    pub related_latest: i64,
    /// 1 = availability and indexing blockers, 2 = crawl and index
    /// correctness, 3 = on-page content, 4 = enhancements, heuristics,
    /// security hardening and accessibility. See [`priority_tier`].
    #[sqlx(default)]
    pub priority_tier: i16,
    #[sqlx(default)]
    pub priority_label: String,
    /// Plain-language reason for the position in the plan.
    #[sqlx(default)]
    pub priority_reason: String,
    /// Sort key derived from the ordering (tier, then severity, confidence,
    /// pages affected; effort only breaks ties). Higher comes first. It has
    /// no meaning beyond ordering one website's plan.
    #[sqlx(default)]
    pub priority_score: f64,
    /// Up to five occurrences as `[{"url": ..., "evidence": {...}}]`, in the
    /// same order as `example_urls`, so a report can show what was seen.
    #[sqlx(default)]
    #[schema(value_type = Object)]
    pub example_evidence: serde_json::Value,
    /// Shared image URLs seen in example evidence in the latest crawl.
    #[sqlx(skip)]
    pub shared_resources: Vec<SharedResource>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SharedResource {
    pub url: String,
    pub pages: i64,
}

/// Priority tier of a rule. Availability and indexing blockers come before
/// crawl/index correctness, which comes before on-page content, which comes
/// before enhancements. A critical finding is always tier 1; a group the
/// engine is unsure about (average confidence below 0.5) moves down one tier.
pub fn priority_tier(rule_id: &str, severity: &str, confidence: f64) -> (i16, &'static str) {
    const T1: &[&str] = &[
        "http.server_error",
        "http.fetch_failed",
        "robots.unavailable",
        "robots.blocks_start",
        "indexability.homepage_noindex",
        "redirects.loop",
        "regression.noindex_added",
        "regression.page_broken",
    ];
    const T2: &[&str] = &[
        "http.client_error",
        "http.rate_limited",
        "links.broken_internal",
        "images.broken",
        "pagination.broken",
        "canonical.conflict",
        "canonical.invalid_target",
        "indexability.noindex_linked",
        "robots.blocked_linked",
        "redirects.chain",
        "content.soft_404",
        "security.http_not_redirected",
        "regression.canonical_changed",
    ];
    const T3: &[&str] = &[
        "title.missing",
        "title.duplicate",
        "title.length",
        "title.multiple",
        "meta_description.missing",
        "meta_description.duplicate",
        "meta_description.length",
        "headings.h1_missing",
        "headings.h1_multiple",
        "content.duplicate",
        "content.near_duplicate",
        "structured_data.invalid",
        "links.orphan",
        "links.click_depth",
        "links.to_redirect",
        "links.nofollow_internal",
        "mobile.viewport_missing",
        "html.lang_missing",
    ];
    let mut tier: i16 = if severity == "critical" || T1.contains(&rule_id) {
        1
    } else if T2.contains(&rule_id)
        || rule_id.starts_with("sitemap.")
        || rule_id.starts_with("hreflang.")
    {
        2
    } else if T3.contains(&rule_id) {
        3
    } else {
        4
    };
    if confidence < 0.5 && severity != "critical" {
        tier = (tier + 1).min(4);
    }
    let label = match tier {
        1 => "Availability and indexing blockers",
        2 => "Crawling and indexing correctness",
        3 => "On-page content",
        _ => "Enhancements, heuristics, security and accessibility",
    };
    (tier, label)
}

fn effort_weight(e: &str) -> u8 {
    match e {
        "low" => 1,
        "medium" => 2,
        _ => 3,
    }
}

/// Fills the tier, reason and sort key, then orders the plan.
pub fn rank_actions(items: &mut [ActionItem]) {
    for i in items.iter_mut() {
        let (tier, label) = priority_tier(&i.rule_id, &i.severity, i.confidence);
        i.priority_tier = tier;
        i.priority_label = label.to_string();
        let mut why = vec![
            format!("{label} (group {tier} of 4)"),
            format!("severity {}", i.severity),
            format!(
                "confidence: {}",
                if i.confidence >= 0.95 {
                    "confirmed"
                } else if i.confidence >= 0.75 {
                    "likely"
                } else {
                    "needs checking"
                }
            ),
        ];
        if i.affected_pages > 0 {
            why.push(format!("{} page(s) affected", i.affected_pages));
        } else {
            why.push(format!("{} site-level finding(s)", i.affected));
        }
        if i.reproduced > 0 || i.observed_once > 0 {
            why.push(format!(
                "{} reproduced on retry, {} seen once",
                i.reproduced, i.observed_once
            ));
        }
        if i.persistent > 0 {
            why.push(format!(
                "{} also reported by the previous crawl",
                i.persistent
            ));
        }
        let mut reason = why.join(" · ");
        if let Some(dep) = &i.depends_on {
            reason.push_str(&format!(
                ". {} of {} occurrence(s) are related to the {dep} findings (same URL or same response): fixing those may clear them",
                i.dependent, i.affected
            ));
        }
        reason.push_str(". Effort only breaks ties.");
        i.priority_reason = reason;
        i.priority_score = f64::from(5 - tier) * 1_000_000.0
            + f64::from(severity_weight(&i.severity)) * 100_000.0
            + (i.confidence * 100.0).round() * 1_000.0
            + (i.affected_pages.max(i.affected).min(999) as f64)
            + f64::from(4 - effort_weight(&i.effort)) * 0.1;
    }
    items.sort_by(|a, b| {
        b.priority_score
            .partial_cmp(&a.priority_score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });
}

/// Open findings grouped by rule and ranked: "what to fix first". See
/// [`rank_actions`] for the order.
pub async fn action_plan(
    tx: &mut TenantTx,
    website_id: Uuid,
    limit: i64,
) -> DbResult<Vec<ActionItem>> {
    // Inside its own (non-recursive) definition the CTE name `findings` is not
    // in scope, so `FROM findings f` there reads the table. No schema name: the
    // tables live in `public` in tests and in `seo` on the shared Supabase database.
    let mut items: Vec<ActionItem> = sqlx::query_as(
        "WITH findings AS (
            SELECT f.*, CASE WHEN f.rule_id = 'http.intermittent_error'
              AND jsonb_typeof(f.evidence->'attempts') = 'array'
              AND EXISTS (SELECT 1 FROM jsonb_array_elements(f.evidence->'attempts') a WHERE a->>'status' = '429')
              AND NOT EXISTS (SELECT 1 FROM jsonb_array_elements(f.evidence->'attempts') a WHERE ((a->>'status')::int >= 400 AND a->>'status' <> '429') OR a->>'error' IS NOT NULL)
              THEN 'http.rate_limit_recovered' ELSE f.rule_id END AS report_rule_id
            FROM findings f WHERE f.website_id = $1 AND f.status = 'open'
         ) SELECT report_rule_id AS rule_id,
                (array_agg(category ORDER BY id))[1] AS category,
                (array_agg(severity ORDER BY CASE severity WHEN 'critical' THEN 5 WHEN 'high' THEN 4
                    WHEN 'medium' THEN 3 WHEN 'low' THEN 2 ELSE 1 END DESC))[1] AS severity,
                (array_agg(classification ORDER BY id))[1] AS classification,
                (array_agg(title ORDER BY id))[1] AS title,
                (array_agg(recommendation ORDER BY id))[1] AS recommendation,
                (array_agg(effort ORDER BY id))[1] AS effort,
                (array_agg(impact ORDER BY id))[1] AS impact,
                count(*) AS affected,
                count(DISTINCT page_id) AS affected_pages,
                count(*) FILTER (WHERE last_crawl_id = (SELECT id FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)) AS observed_latest,
                count(*) FILTER (WHERE last_crawl_id IS DISTINCT FROM (SELECT id FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)) AS not_rechecked,
                sum(regression_count)::bigint AS regressions,
                COALESCE((array_agg(url ORDER BY id) FILTER (WHERE url IS NOT NULL))[1:5], '{}') AS example_urls,
                avg(confidence)::float8 AS confidence,
                count(*) FILTER (WHERE evidence->>'persistence' = 'reproduced') AS reproduced,
                count(*) FILTER (WHERE evidence->>'persistence' = 'observed_once') AS observed_once,
                count(*) FILTER (WHERE times_seen >= 2) AS persistent,
                mode() WITHIN GROUP (ORDER BY evidence->>'depends_on') FILTER (WHERE evidence->>'depends_on' IS NOT NULL) AS depends_on,
                count(*) FILTER (WHERE evidence->>'depends_on' IS NOT NULL) AS dependent,
                mode() WITHIN GROUP (ORDER BY evidence->>'depends_on') FILTER (WHERE evidence->>'depends_on' IS NOT NULL AND last_crawl_id = (SELECT id FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)) AS related_rule,
                count(*) FILTER (WHERE evidence->>'depends_on' IS NOT NULL AND last_crawl_id = (SELECT id FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)) AS related_latest,
                COALESCE(jsonb_path_query_array(
                    jsonb_agg(jsonb_build_object('url', url, 'evidence', CASE WHEN report_rule_id IN ('title.duplicate','meta_description.duplicate') THEN evidence || COALESCE((SELECT jsonb_strip_nulls(jsonb_build_object('language', s.lang, 'canonical', s.canonical, 'hreflang', s.data->'page'->'hreflang')) FROM crawl_pages cp JOIN page_snapshots s ON s.id=cp.snapshot_id WHERE cp.page_id=findings.page_id AND cp.crawl_id=findings.last_crawl_id LIMIT 1),'{}'::jsonb) ELSE evidence END, 'last_observed_at', COALESCE(evidence->>'checked_at', (SELECT cp.fetched_at::text FROM crawl_pages cp WHERE cp.page_id = findings.page_id AND cp.crawl_id = findings.last_crawl_id)), 'last_processed_at', last_seen_at, 'observed_latest', last_crawl_id = (SELECT id FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1), 'latest_crawl_status', (SELECT cp.state FROM crawl_pages cp WHERE cp.page_id = findings.page_id AND cp.crawl_id = (SELECT id FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)), 'latest_http_status', (SELECT COALESCE((cp.observations->-1->>'status')::int, CASE WHEN cp.not_modified THEN 304 ELSE cp.status_code END) FROM crawl_pages cp WHERE cp.page_id = findings.page_id AND cp.crawl_id = (SELECT id FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)), 'cached_http_status', (SELECT CASE WHEN cp.not_modified THEN cp.status_code END FROM crawl_pages cp WHERE cp.page_id = findings.page_id AND cp.crawl_id = (SELECT id FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1))) ORDER BY id),
                    '$[0 to 4]'), '[]'::jsonb) AS example_evidence
         FROM findings
         GROUP BY report_rule_id",
    )
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?;
    let partial: bool = sqlx::query_scalar("SELECT COALESCE((SELECT stop_reason IS NOT NULL FROM crawls WHERE website_id = $1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1), false)")
        .bind(website_id).fetch_one(tx.conn()).await?;
    let shared: Vec<(String, i64)> = sqlx::query_as(
        "SELECT CASE WHEN jsonb_typeof(image)='string' THEN image #>> '{}' ELSE image->>'src' END AS url, count(DISTINCT f.page_id) AS pages
         FROM findings f CROSS JOIN LATERAL jsonb_array_elements(CASE WHEN jsonb_typeof(f.evidence->'images')='array' THEN f.evidence->'images' ELSE '[]'::jsonb END) image
         WHERE f.website_id=$1 AND f.status='open' AND f.rule_id='images.missing_dimensions'
           AND f.last_crawl_id=(SELECT id FROM crawls WHERE website_id=$1 AND analysis IS NOT NULL ORDER BY id DESC LIMIT 1)
         GROUP BY 1 HAVING CASE WHEN jsonb_typeof(image)='string' THEN image #>> '{}' ELSE image->>'src' END IS NOT NULL ORDER BY 2 DESC, 1 LIMIT 5"
    ).bind(website_id).fetch_all(tx.conn()).await?;
    for i in &mut items {
        if i.rule_id == "links.orphan" && partial {
            i.confidence = i.confidence.min(0.4);
            i.impact = "No incoming links were found within the pages crawled. Unvisited pages or JavaScript may contain links; this partial crawl cannot establish that the page is an orphan.".into();
            i.recommendation = "Check the site's navigation and crawl more pages before treating these as orphan pages.".into();
        }
        if i.rule_id == "http.rate_limit_recovered" {
            i.category = "crawl_access".into();
            i.impact = "The server slowed this crawler and a later request succeeded; this does not establish a visitor outage.".into();
            i.recommendation = "Lower concurrency or increase crawl delay, then recheck a small sample and compare server logs.".into();
        }
        if matches!(
            i.rule_id.as_str(),
            "title.duplicate" | "meta_description.duplicate"
        ) {
            i.recommendation = "Compare the page purpose, language, canonical and hreflang relationships. Matching property or brand names across translations can be appropriate; change text only when it does not suit the language or page.".into();
        }
        if i.rule_id == "images.missing_dimensions" {
            i.impact = "These images have no recorded dimensions or inline reserved size. Stylesheets were not checked, so this does not prove layout shift.".into();
            i.recommendation = "Check shared templates and CSS first. Add dimensions or aspect-ratio only where space is not already reserved.".into();
            i.shared_resources = shared
                .iter()
                .map(|(url, pages)| SharedResource {
                    url: url.clone(),
                    pages: *pages,
                })
                .collect();
        }
        // Only name a shared root cause when it explains most of the group.
        if i.dependent * 2 < i.affected {
            i.depends_on = None;
        }
    }
    rank_actions(&mut items);
    items.truncate(limit.max(0) as usize);
    Ok(items)
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct SeverityCount {
    pub severity: String,
    pub open: i64,
}

pub async fn open_counts(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Vec<SeverityCount>> {
    Ok(sqlx::query_as(
        "SELECT severity, count(*) AS open FROM findings
         WHERE website_id = $1 AND status = 'open' GROUP BY severity",
    )
    .bind(website_id)
    .fetch_all(tx.conn())
    .await?)
}

/// Open findings per severity as a JSON object (`{"critical": 1, ...}`,
/// every severity present), for trend snapshots taken after each crawl.
pub async fn open_counts_snapshot(
    conn: &mut PgConnection,
    website_id: Uuid,
) -> DbResult<serde_json::Value> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT severity, count(*) FROM findings WHERE website_id = $1 AND status = 'open' GROUP BY severity",
    )
    .bind(website_id)
    .fetch_all(conn)
    .await?;
    let mut m = serde_json::Map::new();
    for s in ["critical", "high", "medium", "low", "info"] {
        let n = rows
            .iter()
            .find(|(k, _)| k == s)
            .map(|(_, n)| *n)
            .unwrap_or(0);
        m.insert(s.into(), n.into());
    }
    Ok(serde_json::Value::Object(m))
}

// -------------------------------------------------------- link opportunities

#[derive(Debug, Clone)]
pub struct NewOpportunity {
    pub source_page_id: Uuid,
    pub target_page_id: Uuid,
    pub source_url: String,
    pub target_url: String,
    pub anchor_text: String,
    pub context: String,
    pub score: f32,
    pub reason: Value,
}

/// Replaces the open opportunities of a website with this crawl's set.
/// Accepted and dismissed ones keep their status.
pub async fn replace_opportunities(
    conn: &mut PgConnection,
    org_id: Uuid,
    website_id: Uuid,
    crawl_id: Uuid,
    items: &[NewOpportunity],
) -> DbResult<()> {
    let mut tx = sqlx::Connection::begin(&mut *conn).await?;
    for o in items {
        sqlx::query(
            "INSERT INTO link_opportunities (id, organization_id, website_id, crawl_id, source_page_id,
                 target_page_id, source_url, target_url, anchor_text, context, score, reason)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
             ON CONFLICT (website_id, source_page_id, target_page_id) DO UPDATE SET
                 crawl_id = EXCLUDED.crawl_id, source_url = EXCLUDED.source_url,
                 target_url = EXCLUDED.target_url, anchor_text = EXCLUDED.anchor_text,
                 context = EXCLUDED.context, score = EXCLUDED.score, reason = EXCLUDED.reason",
        )
        .bind(Uuid::now_v7())
        .bind(org_id)
        .bind(website_id)
        .bind(crawl_id)
        .bind(o.source_page_id)
        .bind(o.target_page_id)
        .bind(&o.source_url)
        .bind(&o.target_url)
        .bind(&o.anchor_text)
        .bind(&o.context)
        .bind(o.score)
        .bind(&o.reason)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query("DELETE FROM link_opportunities WHERE website_id = $1 AND status = 'open' AND crawl_id <> $2")
        .bind(website_id)
        .bind(crawl_id)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok(())
}

#[derive(Debug, Clone, Serialize, FromRow, ToSchema)]
pub struct LinkOpportunity {
    pub id: Uuid,
    pub website_id: Uuid,
    pub crawl_id: Uuid,
    pub source_page_id: Uuid,
    pub target_page_id: Uuid,
    pub source_url: String,
    pub target_url: String,
    /// Phrase already present in the source page's text, to turn into a link.
    pub anchor_text: String,
    /// The sentence containing the phrase.
    pub context: String,
    pub score: f32,
    #[schema(value_type = Object)]
    pub reason: Value,
    /// `open`, `accepted` or `dismissed`.
    pub status: String,
    pub created_at: DateTime<Utc>,
}

pub async fn list_opportunities(
    tx: &mut TenantTx,
    website_id: Uuid,
    status: Option<&str>,
    page: &PageRequest,
) -> DbResult<Vec<LinkOpportunity>> {
    Ok(sqlx::query_as(
        "SELECT id, website_id, crawl_id, source_page_id, target_page_id, source_url, target_url,
                anchor_text, context, score, reason, status, created_at
         FROM link_opportunities
         WHERE website_id = $1 AND ($2::text IS NULL OR status = $2) AND id > $3
         ORDER BY id LIMIT $4",
    )
    .bind(website_id)
    .bind(status)
    .bind(page.after_id())
    .bind(page.fetch_limit())
    .fetch_all(tx.conn())
    .await?)
}

pub async fn set_opportunity_status(
    tx: &mut TenantTx,
    id: Uuid,
    status: &str,
) -> DbResult<LinkOpportunity> {
    Ok(sqlx::query_as(
        "UPDATE link_opportunities SET status = $2 WHERE id = $1
         RETURNING id, website_id, crawl_id, source_page_id, target_page_id, source_url, target_url,
                   anchor_text, context, score, reason, status, created_at",
    )
    .bind(id)
    .bind(status)
    .fetch_one(tx.conn())
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(rule: &str, sev: &str, conf: f64, pages: i64, effort: &str) -> ActionItem {
        ActionItem {
            rule_id: rule.into(),
            category: String::new(),
            severity: sev.into(),
            classification: "error".into(),
            title: String::new(),
            recommendation: String::new(),
            effort: effort.into(),
            impact: String::new(),
            affected: pages,
            affected_pages: pages,
            observed_latest: pages,
            not_rechecked: 0,
            regressions: 0,
            example_urls: vec![],
            confidence: conf,
            reproduced: 0,
            observed_once: 0,
            persistent: 0,
            depends_on: None,
            dependent: 0,
            related_rule: None,
            related_latest: 0,
            priority_tier: 0,
            priority_label: String::new(),
            priority_reason: String::new(),
            priority_score: 0.0,
            example_evidence: serde_json::Value::Null,
            shared_resources: vec![],
        }
    }

    #[test]
    fn outages_outrank_quick_fixes() {
        let mut plan = vec![
            item("title.missing", "high", 1.0, 80, "low"),
            item("meta_description.missing", "low", 1.0, 200, "low"),
            item("http.server_error", "high", 0.95, 3, "medium"),
            item("sitemap.non_indexable_url", "medium", 1.0, 40, "low"),
            item("security.headers", "low", 0.9, 0, "low"),
        ];
        rank_actions(&mut plan);
        let order: Vec<&str> = plan.iter().map(|i| i.rule_id.as_str()).collect();
        assert_eq!(
            order,
            [
                "http.server_error",
                "sitemap.non_indexable_url",
                "title.missing",
                "meta_description.missing",
                "security.headers"
            ]
        );
        assert_eq!(plan[0].priority_tier, 1);
        assert!(plan[0].priority_reason.contains("Availability"));
        assert!(plan[0].priority_reason.contains("Effort only breaks ties"));
    }

    #[test]
    fn low_confidence_moves_down_and_effort_only_breaks_ties() {
        let mut plan = vec![
            item("headings.h1_missing", "medium", 0.4, 10, "low"),
            item("title.duplicate", "medium", 0.9, 10, "high"),
        ];
        rank_actions(&mut plan);
        assert_eq!(plan[0].rule_id, "title.duplicate");
        assert_eq!(plan[1].priority_tier, 4);

        let mut tie = vec![
            item("title.duplicate", "medium", 0.9, 10, "high"),
            item("title.length", "medium", 0.9, 10, "low"),
        ];
        rank_actions(&mut tie);
        assert_eq!(tie[0].rule_id, "title.length");
    }

    #[test]
    fn critical_is_always_first_tier() {
        assert_eq!(priority_tier("whatever.rule", "critical", 0.3).0, 1);
        assert_eq!(priority_tier("http.server_error", "medium", 0.6).0, 1);
        assert_eq!(priority_tier("security.headers", "low", 0.9).0, 4);
    }

    #[test]
    fn related_findings_are_explained_without_claiming_a_cause() {
        let mut i = item("links.broken_internal", "medium", 1.0, 104, "low");
        i.depends_on = Some("http.server_error".into());
        i.dependent = 90;
        let mut plan = vec![i];
        rank_actions(&mut plan);
        let reason = &plan[0].priority_reason;
        assert!(
            reason
                .contains("90 of 104 occurrence(s) are related to the http.server_error findings"),
            "{reason}"
        );
        assert!(!reason.contains("root cause"), "{reason}");
    }
}
