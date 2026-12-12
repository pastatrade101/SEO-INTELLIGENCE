//! Website report: everything the platform knows about a website's technical
//! health, assembled from stored data (no new fetching) and rendered as JSON
//! (for the API and a future dashboard), self-contained HTML (to share or
//! print to PDF) or Markdown.
//!
//! Honesty rules: every number comes from a stored crawl, finding or
//! monitor check, or (in the search section, when a Search Console property
//! is linked) from observed Google Search Console data for a stated period;
//! the report states its basis and limitations; nothing is estimated or
//! extrapolated.

pub mod html;
pub mod markdown;
pub mod pdf;
mod pdf_metrics;

use chrono::{DateTime, NaiveDate, Utc};
use seo_db::crawls::{self, Crawl};
use seo_db::findings::{self, ActionItem, LinkOpportunity};
use seo_db::reports::{
    self as q, Bucket, CoverageCounts, FindingChange, ImportantPage, IncidentSummary,
    MonitorStatus, PageIssues, Timing,
};
use seo_db::search::SearchOpportunity;
use seo_db::{DbResult, TenantTx};
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;
use uuid::Uuid;

/// Bumped when fields are removed or change meaning; additions keep it.
pub const SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SiteReport {
    pub schema_version: u32,
    pub generated_at: DateTime<Utc>,
    /// Time zone used for the times printed in HTML, Markdown and PDF
    /// renderings. JSON timestamps are always UTC (RFC 3339).
    pub timezone: DisplayZone,
    pub website: WebsiteInfo,
    pub basis: Basis,
    pub summary: Summary,
    pub coverage: Option<Coverage>,
    pub findings: FindingsSection,
    /// The first 15 issue groups of the ranked plan: availability and
    /// indexing blockers first, then crawl/index correctness, on-page
    /// content and enhancements (see each item's `priority_reason`).
    pub action_plan: Vec<ActionItem>,
    /// Number of issue groups (rules with open findings) in the full plan.
    pub action_plan_total: usize,
    /// Every open issue group, ranked, with up to five example URLs each.
    /// The complete per-URL list is the findings endpoint filtered by
    /// `rule_id`.
    pub all_issue_groups: Vec<ActionItem>,
    /// Changes to the crawl setup that would make the next report more
    /// complete. These are tool settings, not website fixes.
    pub tool_configuration: Vec<String>,
    /// Low-effort fixes of medium severity or higher (at most 5).
    pub quick_wins: Vec<ActionItem>,
    /// Findings opened, resolved or regressed by the latest analysed crawl.
    pub changes: Vec<FindingChange>,
    /// Pages with the heaviest open findings (at most 10).
    pub worst_pages: Vec<PageIssues>,
    pub link_structure: LinkStructure,
    pub monitoring: MonitoringSection,
    /// One point per analysed crawl, oldest first (at most 12).
    pub trend: Vec<TrendPoint>,
    /// Observed Google Search performance and search opportunities; absent
    /// when no Search Console property is linked or no data is stored yet.
    pub search: Option<SearchSection>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SearchSection {
    /// Always "Google Search Console": observed data, not estimates.
    pub source: String,
    pub site_url: String,
    pub period_start: NaiveDate,
    pub period_end: NaiveDate,
    pub previous_start: NaiveDate,
    pub previous_end: NaiveDate,
    pub current: SearchTotals,
    pub previous: SearchTotals,
    pub last_sync_at: Option<DateTime<Utc>>,
    pub last_sync_status: Option<String>,
    /// Open search opportunities, highest estimated impact first (at most 10).
    pub opportunities: Vec<SearchOpportunity>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, Serialize, ToSchema)]
pub struct SearchTotals {
    pub clicks: i64,
    pub impressions: i64,
    pub ctr: Option<f64>,
    pub position: Option<f64>,
}

impl From<seo_db::search::Totals> for SearchTotals {
    fn from(t: seo_db::search::Totals) -> Self {
        Self {
            clicks: t.clicks,
            impressions: t.impressions,
            ctr: t.ctr(),
            position: t.position(),
        }
    }
}

/// Days in the report's search period.
pub const SEARCH_PERIOD_DAYS: i64 = 28;

async fn search_section(tx: &mut TenantTx, website_id: Uuid) -> DbResult<Option<SearchSection>> {
    use seo_db::search as gsc;
    let Some(prop) = gsc::property_for_website(tx.conn(), website_id).await? else {
        return Ok(None);
    };
    let Some(end) = gsc::latest_data_date(tx.conn(), prop.id).await? else {
        return Ok(None);
    };
    let start = end - chrono::Duration::days(SEARCH_PERIOD_DAYS - 1);
    let pend = start - chrono::Duration::days(1);
    let pstart = pend - chrono::Duration::days(SEARCH_PERIOD_DAYS - 1);
    let current = gsc::totals(tx.conn(), prop.id, start, end).await?.into();
    let previous = gsc::totals(tx.conn(), prop.id, pstart, pend).await?.into();
    let opportunities = gsc::top_search_opportunities(tx.conn(), website_id, 10).await?;
    Ok(Some(SearchSection {
        source: "Google Search Console".into(),
        site_url: prop.site_url,
        period_start: start,
        period_end: end,
        previous_start: pstart,
        previous_end: pend,
        current,
        previous,
        last_sync_at: prop.last_sync_at,
        last_sync_status: prop.last_sync_status,
        opportunities,
        notes: vec![
            "Observed Google Search data. Google publishes final data with a delay of two to three days, so the period ends at the last final day."
                .into(),
            "Search opportunities are heuristics based on this site's own data: they show where to look, not guaranteed results."
                .into(),
        ],
    }))
}

/// A fixed UTC offset for display. The report has no time-zone database, so
/// the caller passes the offset in effect (for example `+03:00`).
#[derive(Debug, Clone, Serialize, ToSchema, PartialEq, Eq)]
pub struct DisplayZone {
    /// "UTC" or "UTC+03:00".
    pub label: String,
    pub offset_minutes: i32,
}

impl Default for DisplayZone {
    fn default() -> Self {
        Self {
            label: "UTC".into(),
            offset_minutes: 0,
        }
    }
}

impl DisplayZone {
    /// Parses `+03:00`, `-0530`, `+3` or `UTC`. Offsets beyond ±14 h are
    /// rejected.
    pub fn parse(s: &str) -> Option<Self> {
        let t = s.trim();
        let t = t.strip_prefix("UTC").unwrap_or(t);
        if t.is_empty() || t == "Z" {
            return Some(Self::default());
        }
        let (sign, rest) = match t.as_bytes().first()? {
            b'+' => (1, &t[1..]),
            b'-' => (-1, &t[1..]),
            _ => return None,
        };
        let digits: String = rest.chars().filter(|c| *c != ':').collect();
        if digits.is_empty() || digits.len() > 4 || !digits.chars().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let (h, m) = if digits.len() <= 2 {
            (digits.parse::<i32>().ok()?, 0)
        } else {
            let (a, b) = digits.split_at(digits.len() - 2);
            (a.parse::<i32>().ok()?, b.parse::<i32>().ok()?)
        };
        if h > 14 || m > 59 || h * 60 + m > 14 * 60 {
            return None;
        }
        let offset = sign * (h * 60 + m);
        if offset == 0 {
            return Some(Self::default());
        }
        Some(Self {
            label: format!("UTC{}{:02}:{:02}", if sign > 0 { '+' } else { '-' }, h, m),
            offset_minutes: offset,
        })
    }

    /// `2026-12-12 21:04 UTC+03:00`.
    pub fn format(&self, t: DateTime<Utc>) -> String {
        let local = t + chrono::Duration::minutes(i64::from(self.offset_minutes));
        format!("{} {}", local.format("%Y-%m-%d %H:%M"), self.label)
    }
}

/// What the crawler did, from the crawl's own counters. A counter that the
/// crawl did not record (older crawls) is `None`, never 0.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CrawlActivity {
    /// URLs found in links, sitemaps and redirects.
    pub urls_discovered: i64,
    /// URLs the crawler requested (answered or failed).
    pub urls_requested: i64,
    /// Requests that got an HTTP response (any status).
    pub responses_received: i64,
    /// Requests that got no usable response (timeout, DNS, connection).
    pub requests_failed: i64,
    /// HTML pages with a 2xx response that were analysed.
    pub html_pages_analysed: i64,
    /// URLs not requested: robots.txt rules, out of scope, crawl traps.
    pub urls_skipped: i64,
    /// Extra attempts made after a 429, 5xx, timeout or connection error.
    pub retries: Option<i64>,
    /// 429 or 503 answers that made the crawler slow down.
    pub throttled_responses: Option<i64>,
    /// URLs that failed first and then answered on a retry.
    pub recovered_after_retry: Option<i64>,
    /// How many times each failing URL could be retried.
    pub max_retries: Option<i64>,
    /// `raw_html`: pages were analysed as served, without running scripts.
    pub rendering: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WebsiteInfo {
    pub id: Uuid,
    pub name: String,
    pub primary_domain: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Basis {
    /// One sentence on what the report is based on.
    pub statement: String,
    pub crawl: Option<CrawlInfo>,
    /// True when the latest analysed crawl visited every URL it found.
    pub complete: bool,
    /// What the reader should keep in mind when reading the numbers.
    pub limitations: Vec<String>,
    pub crawl_activity: Option<CrawlActivity>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CrawlInfo {
    pub id: Uuid,
    pub trigger: String,
    pub start_url: String,
    pub started_at: Option<DateTime<Utc>>,
    pub finished_at: Option<DateTime<Utc>>,
    pub duration_seconds: Option<i64>,
    pub stop_reason: Option<String>,
    pub pages_discovered: i32,
    pub pages_crawled: i32,
    pub pages_failed: i32,
    pub pages_skipped: i32,
    pub pages_not_modified: i32,
    pub pages_changed: i32,
}

#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema, PartialEq, Eq)]
pub struct SeverityTotals {
    pub critical: i64,
    pub high: i64,
    pub medium: i64,
    pub low: i64,
    pub info: i64,
}

impl SeverityTotals {
    pub fn total(&self) -> i64 {
        self.critical + self.high + self.medium + self.low + self.info
    }

    fn add(&mut self, severity: &str, n: i64) {
        match severity {
            "critical" => self.critical += n,
            "high" => self.high += n,
            "medium" => self.medium += n,
            "low" => self.low += n,
            _ => self.info += n,
        }
    }

    fn from_json(v: &Value) -> Option<Self> {
        let o = v.as_object()?;
        let g = |k: &str| o.get(k).and_then(Value::as_i64).unwrap_or(0);
        Some(Self {
            critical: g("critical"),
            high: g("high"),
            medium: g("medium"),
            low: g("low"),
            info: g("info"),
        })
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, ToSchema)]
pub struct ChangeCounts {
    pub opened: i64,
    pub resolved: i64,
    pub regressed: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Summary {
    /// Plain-language overview, derived only from the numbers below.
    pub headline: String,
    /// URLs that answered with any HTTP status in the latest analysed crawl
    /// (pages that failed with a 5xx count here too).
    pub pages_checked: i64,
    /// Of those, pages with at least one open critical or high finding.
    pub pages_with_serious_issues: i64,
    /// Of those, pages with at least one open finding of any severity.
    pub pages_with_any_issue: i64,
    /// Share of checked pages with no open critical or high finding (0-1).
    /// A transparent ratio, not a score: it says nothing about rankings.
    pub share_without_serious_issues: Option<f64>,
    /// Open findings (occurrences), by severity. One page can carry several
    /// findings, so this is not a page count.
    pub open_findings: SeverityTotals,
    /// Kinds of issue (rules) with open findings.
    pub issue_groups: usize,
    /// True when no earlier crawl was analysed: this crawl is the baseline,
    /// so nothing can be reported as fixed, new or recurring yet.
    pub baseline: bool,
    pub changes_since_previous_crawl: ChangeCounts,
    pub active_incidents: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Coverage {
    pub status_classes: Vec<Bucket>,
    pub skipped: Vec<Bucket>,
    pub counts: CoverageCounts,
    pub depth: Vec<Bucket>,
    pub timing: Timing,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct RuleSummary {
    pub rule_id: String,
    pub title: String,
    pub severity: String,
    pub classification: String,
    pub affected: i64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CategorySummary {
    pub category: String,
    /// Human-readable category name.
    pub label: String,
    pub open: SeverityTotals,
    /// Rules with open findings in this category, most severe first.
    pub rules: Vec<RuleSummary>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct FindingsSection {
    pub open_by_severity: SeverityTotals,
    pub by_category: Vec<CategorySummary>,
    /// Open findings per classification (error, best_practice, heuristic, experimental).
    pub by_classification: Vec<Bucket>,
    /// All findings of the website per status (open, resolved, ignored).
    pub by_status: Vec<Bucket>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct LinkStructure {
    /// Pages receiving the most internal link equity (PageRank, at most 10).
    pub top_pages: Vec<ImportantPage>,
    /// Indexable pages that no crawled page links to.
    pub orphan_pages: i64,
    /// Pages more than three clicks from the start page.
    pub deep_pages: i64,
    /// Best open internal link suggestions (at most 10).
    pub suggestions: Vec<LinkOpportunity>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MonitoringSection {
    pub monitors: Vec<MonitorStatus>,
    /// Active incidents and those resolved in the last 30 days.
    pub incidents: Vec<IncidentSummary>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TrendPoint {
    pub crawl_id: Uuid,
    pub finished_at: Option<DateTime<Utc>>,
    pub pages_crawled: i32,
    /// Open findings right after this crawl's analysis (absent for crawls
    /// analysed before this was recorded).
    pub open_by_severity: Option<SeverityTotals>,
    pub changes: ChangeCounts,
}

// ------------------------------------------------------------------ build

/// Gathers the report in one tenant transaction (a consistent snapshot).
pub async fn generate(
    tx: &mut TenantTx,
    website_id: Uuid,
    now: DateTime<Utc>,
) -> DbResult<SiteReport> {
    let website = seo_db::hierarchy::get_website(tx, website_id).await?;
    let crawl = crawls::latest_analysed_crawl(tx.conn(), website_id).await?;
    let plan = findings::action_plan(tx, website_id, 500).await?;
    let by_category = q::open_by_category(tx, website_id).await?;
    let by_classification = q::open_by_classification(tx, website_id).await?;
    let by_status = q::status_counts(tx, website_id).await?;
    let worst_pages = q::worst_pages(tx, website_id, 10).await?;
    let suggestions = findings::list_opportunities(
        tx,
        website_id,
        Some("open"),
        &seo_core::PageRequest::first(100),
    )
    .await?;
    let monitors = q::monitor_status(tx, website_id).await?;
    let incidents = q::recent_incidents(tx, website_id, 20).await?;
    let history = q::crawl_history(tx, website_id, 12).await?;
    let search = search_section(tx, website_id).await?;

    let (
        coverage,
        changes,
        change_counts,
        pages_checked,
        serious_pages,
        any_issue_pages,
        top_pages,
    ) = match &crawl {
        Some(c) => {
            let cov = Coverage {
                status_classes: q::status_classes(tx, c.id).await?,
                skipped: q::skip_reasons(tx, c.id).await?,
                counts: q::coverage(tx, c.id).await?,
                depth: q::depth_histogram(tx, c.id).await?,
                timing: q::timing(tx, c.id).await?,
            };
            let changes = q::crawl_changes(tx, c.id, 50).await?;
            let counts = change_counts(&q::crawl_change_counts(tx, c.id).await?);
            let checked = q::pages_done(tx, c.id).await?;
            let serious = q::pages_with_serious_findings(tx, website_id, c.id).await?;
            let any = q::pages_with_open_findings(tx, website_id, c.id).await?;
            let top = q::top_pages(tx, c.id, 10).await?;
            (Some(cov), changes, counts, checked, serious, any, top)
        }
        None => (None, vec![], ChangeCounts::default(), 0, 0, 0, vec![]),
    };

    Ok(assemble(Parts {
        now,
        website: WebsiteInfo {
            id: website.id,
            name: website.name,
            primary_domain: website.primary_domain,
        },
        crawl,
        plan,
        by_category,
        by_classification,
        by_status,
        worst_pages,
        suggestions,
        monitors,
        incidents,
        history,
        coverage,
        changes,
        change_counts,
        pages_checked,
        serious_pages,
        any_issue_pages,
        top_pages,
        search,
    }))
}

/// Everything loaded from the database; [`assemble`] is pure.
pub struct Parts {
    pub now: DateTime<Utc>,
    pub website: WebsiteInfo,
    pub crawl: Option<Crawl>,
    pub plan: Vec<ActionItem>,
    pub by_category: Vec<q::CategoryCount>,
    pub by_classification: Vec<Bucket>,
    pub by_status: Vec<Bucket>,
    pub worst_pages: Vec<PageIssues>,
    pub suggestions: Vec<LinkOpportunity>,
    pub monitors: Vec<MonitorStatus>,
    pub incidents: Vec<IncidentSummary>,
    pub history: Vec<q::CrawlPoint>,
    pub coverage: Option<Coverage>,
    pub changes: Vec<FindingChange>,
    pub change_counts: ChangeCounts,
    pub pages_checked: i64,
    pub serious_pages: i64,
    pub any_issue_pages: i64,
    pub top_pages: Vec<ImportantPage>,
    pub search: Option<SearchSection>,
}

fn change_counts(b: &[Bucket]) -> ChangeCounts {
    let g = |k: &str| b.iter().find(|x| x.key == k).map(|x| x.count).unwrap_or(0);
    ChangeCounts {
        opened: g("opened"),
        resolved: g("resolved"),
        regressed: g("regressed"),
    }
}

fn severity_rank(s: &str) -> u8 {
    seo_db::findings::severity_weight(s)
}

/// Gives grouped action items their generic rule name (a finding's own
/// title is page-specific, e.g. "2 image(s) without alt attribute").
pub fn name_actions(items: &mut [ActionItem]) {
    for i in items {
        if let Some(n) = seo_audit::rules::rule_name(&i.rule_id) {
            i.title = n.to_string();
        }
    }
}

pub fn assemble(mut p: Parts) -> SiteReport {
    name_actions(&mut p.plan);
    let mut open = SeverityTotals::default();
    for c in &p.by_category {
        open.add(&c.severity, c.count);
    }

    // Categories, each with its rules (from the full plan), most severe first.
    let mut categories: Vec<CategorySummary> = Vec::new();
    for c in &p.by_category {
        match categories.iter_mut().find(|x| x.category == c.category) {
            Some(x) => x.open.add(&c.severity, c.count),
            None => {
                let mut t = SeverityTotals::default();
                t.add(&c.severity, c.count);
                categories.push(CategorySummary {
                    category: c.category.clone(),
                    label: seo_audit::rules::category_label(&c.category),
                    open: t,
                    rules: vec![],
                });
            }
        }
    }
    for item in &p.plan {
        if let Some(cat) = categories.iter_mut().find(|x| x.category == item.category) {
            cat.rules.push(RuleSummary {
                rule_id: item.rule_id.clone(),
                title: rule_title(item),
                severity: item.severity.clone(),
                classification: item.classification.clone(),
                affected: item.affected,
            });
        }
    }
    for cat in &mut categories {
        cat.rules.sort_by(|a, b| {
            severity_rank(&b.severity)
                .cmp(&severity_rank(&a.severity))
                .then(b.affected.cmp(&a.affected))
        });
    }
    categories.sort_by(|a, b| {
        (b.open.critical, b.open.high, b.open.medium, b.open.total())
            .cmp(&(a.open.critical, a.open.high, a.open.medium, a.open.total()))
            .then(a.category.cmp(&b.category))
    });

    let affected = |rule: &str| {
        p.plan
            .iter()
            .find(|i| i.rule_id == rule)
            .map(|i| i.affected)
            .unwrap_or(0)
    };
    let quick_wins: Vec<ActionItem> = p
        .plan
        .iter()
        .filter(|i| i.effort == "low" && severity_rank(&i.severity) >= 3)
        .take(5)
        .cloned()
        .collect();

    let active_incidents = p
        .incidents
        .iter()
        .filter(|i| i.status != "resolved")
        .count() as i64;
    let share = (p.pages_checked > 0)
        .then(|| (p.pages_checked - p.serious_pages).max(0) as f64 / p.pages_checked as f64);

    let crawl_info = p.crawl.as_ref().map(|c| CrawlInfo {
        id: c.id,
        trigger: c.trigger.clone(),
        start_url: c.start_url.clone(),
        started_at: c.started_at,
        finished_at: c.finished_at,
        duration_seconds: c
            .started_at
            .zip(c.finished_at)
            .map(|(s, f)| (f - s).num_seconds()),
        stop_reason: c.stop_reason.clone(),
        pages_discovered: c.pages_discovered,
        pages_crawled: c.pages_crawled,
        pages_failed: c.pages_failed,
        pages_skipped: c.pages_skipped,
        pages_not_modified: c.pages_not_modified,
        pages_changed: c.pages_changed,
    });
    let complete = p.crawl.as_ref().is_some_and(|c| c.stop_reason.is_none());
    let analysed_crawls = p.history.iter().filter(|h| h.analysis.is_some()).count();
    let baseline = p.crawl.is_some() && analysed_crawls <= 1;
    let activity = p
        .crawl
        .as_ref()
        .map(|c| crawl_activity(c, p.coverage.as_ref().map(|x| x.counts.html_ok)));

    let summary = Summary {
        headline: headline(
            p.crawl.is_some(),
            &open,
            p.pages_checked,
            p.serious_pages,
            if baseline {
                None
            } else {
                Some(&p.change_counts)
            },
            active_incidents,
        ),
        pages_checked: p.pages_checked,
        pages_with_serious_issues: p.serious_pages,
        pages_with_any_issue: p.any_issue_pages,
        share_without_serious_issues: share,
        open_findings: open,
        issue_groups: p.plan.len(),
        baseline,
        changes_since_previous_crawl: p.change_counts,
        active_incidents,
    };

    let trend = p
        .history
        .iter()
        .map(|h| {
            let f = h.analysis.as_ref().and_then(|a| a.get("findings"));
            let n = |k: &str| {
                f.and_then(|f| f.get(k))
                    .and_then(Value::as_i64)
                    .unwrap_or(0)
            };
            TrendPoint {
                crawl_id: h.crawl_id,
                finished_at: h.finished_at,
                pages_crawled: h.pages_crawled,
                open_by_severity: f
                    .and_then(|f| f.get("open_by_severity"))
                    .and_then(SeverityTotals::from_json),
                changes: ChangeCounts {
                    opened: n("opened"),
                    resolved: n("resolved"),
                    regressed: n("regressed"),
                },
            }
        })
        .collect();

    let mut suggestions = p.suggestions;
    suggestions.sort_by(|a, b| b.score.total_cmp(&a.score));
    suggestions.truncate(10);

    SiteReport {
        schema_version: SCHEMA_VERSION,
        generated_at: p.now,
        timezone: DisplayZone::default(),
        tool_configuration: tool_configuration(p.crawl.as_ref(), p.search.is_some()),
        basis: Basis {
            statement: basis_statement(p.crawl.as_ref()),
            crawl: crawl_info,
            complete,
            limitations: limitations(p.crawl.as_ref()),
            crawl_activity: activity,
        },
        website: p.website,
        summary,
        coverage: p.coverage,
        findings: FindingsSection {
            open_by_severity: open,
            by_category: categories,
            by_classification: p.by_classification,
            by_status: p.by_status,
        },
        action_plan: p.plan.iter().take(15).cloned().collect(),
        action_plan_total: p.plan.len(),
        all_issue_groups: p.plan.clone(),
        quick_wins,
        changes: p.changes,
        worst_pages: p.worst_pages,
        link_structure: LinkStructure {
            top_pages: p.top_pages,
            orphan_pages: affected("links.orphan"),
            deep_pages: affected("links.click_depth"),
            suggestions,
        },
        monitoring: MonitoringSection {
            monitors: p.monitors,
            incidents: p.incidents,
        },
        trend,
        search: p.search,
    }
}

/// Rule titles carry per-page details (e.g. "Page returns HTTP 404"); for a
/// grouped view the rule id is the stable label, the title an example.
fn rule_title(i: &ActionItem) -> String {
    i.title.clone()
}

/// How many ranked issues the PDF and HTML reports show in full before
/// pointing at the appendix.
pub const TOP_ACTIONS: usize = 10;

/// How the action plan is ordered, in words the reader can check.
pub const PRIORITY_ORDER: &str = "Order: availability and indexing blockers first (server errors, pages that \
     cannot be fetched, robots.txt), then crawling and indexing correctness (broken links, sitemaps, canonicals), \
     then on-page content, then enhancements, security hardening and heuristics. Within a group: severity, then the \
     engine's confidence, then pages affected. Effort only breaks ties, so a quick fix never jumps ahead of an \
     outage. Findings the engine is unsure about move down one group.";

impl CrawlActivity {
    /// Label and value rows, in the order every report prints them. A
    /// counter the crawl did not record reads "not recorded for this crawl".
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let opt = |v: Option<i64>| {
            v.map(|n| n.to_string())
                .unwrap_or_else(|| "not recorded for this crawl".into())
        };
        vec![
            ("URLs discovered", self.urls_discovered.to_string()),
            ("URLs requested", self.urls_requested.to_string()),
            (
                "Answered (any HTTP status)",
                self.responses_received.to_string(),
            ),
            (
                "No usable answer (timeout, DNS, connection)",
                self.requests_failed.to_string(),
            ),
            (
                "HTML pages analysed (2xx)",
                self.html_pages_analysed.to_string(),
            ),
            (
                "Not requested (robots.txt, scope, crawl traps)",
                self.urls_skipped.to_string(),
            ),
            ("Retries made", opt(self.retries)),
            ("Recovered on retry", opt(self.recovered_after_retry)),
            ("Slow-down answers (429/503)", opt(self.throttled_responses)),
            (
                "Rendering",
                if self.rendering == "raw_html" {
                    "Raw HTML only, no JavaScript run".into()
                } else {
                    self.rendering.clone()
                },
            ),
        ]
    }
}

impl SiteReport {
    /// The basis statement with the crawl time printed in the report's zone.
    pub fn statement_in_zone(&self) -> String {
        let mut statement = self.basis.statement.clone();
        if let Some(f) = self.basis.crawl.as_ref().and_then(|c| c.finished_at) {
            statement = statement.replace(
                &f.format("%Y-%m-%d %H:%M UTC").to_string(),
                &self.timezone.format(f),
            );
        }
        statement
    }
}

/// "55 pages (61 findings)", or "1 site-wide finding".
pub fn scope_text(i: &ActionItem) -> String {
    let mut s = if i.affected_pages > 0 {
        plural(i.affected_pages, "page", "pages")
    } else {
        plural(i.affected, "site-wide finding", "site-wide findings")
    };
    if i.affected_pages > 0 && i.affected != i.affected_pages {
        s.push_str(&format!(" ({} findings)", i.affected));
    }
    s
}

/// The shared root cause sentence, when most of an issue's findings point
/// at URLs that fail with another issue.
pub fn root_cause_text(i: &ActionItem) -> Option<String> {
    let dep = i.depends_on.as_deref()?;
    Some(format!(
        "{} of {} findings point at URLs that fail with \"{}\". Fix that first; many of these may clear with it.",
        i.dependent,
        i.affected,
        seo_audit::rules::rule_name(dep).unwrap_or(dep)
    ))
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

pub fn headline(
    analysed: bool,
    open: &SeverityTotals,
    checked: i64,
    serious_pages: i64,
    changes: Option<&ChangeCounts>,
    active_incidents: i64,
) -> String {
    if !analysed {
        return "No crawl has been analysed yet. Start a crawl to get the first findings.".into();
    }
    let mut parts = Vec::new();
    if open.critical + open.high == 0 {
        parts.push(format!(
            "No critical or high-severity issues are open across the {} checked",
            plural(checked, "page", "pages")
        ));
    } else {
        let mut sev = Vec::new();
        if open.critical > 0 {
            sev.push(plural(open.critical, "critical issue", "critical issues"));
        }
        if open.high > 0 {
            sev.push(plural(
                open.high,
                "high-severity issue",
                "high-severity issues",
            ));
        }
        parts.push(format!(
            "{} need attention, affecting {} of the {} checked",
            sev.join(" and "),
            serious_pages,
            plural(checked, "page", "pages")
        ));
    }
    let lesser = open.medium + open.low;
    if lesser > 0 {
        parts.push(format!(
            "{} of medium or low severity are also open",
            plural(lesser, "issue", "issues")
        ));
    }
    let mut s = parts.join("; ") + ".";
    match changes {
        None => s.push_str(
            " This is the first analysed crawl, so it is the baseline: later crawls will show what was fixed, \
             what is new and what keeps coming back.",
        ),
        Some(c) if c.opened + c.resolved + c.regressed > 0 => s.push_str(&format!(
            " Since the previous crawl: {} new, {} confirmed fixed, {} came back.",
            c.opened, c.resolved, c.regressed
        )),
        Some(_) => s.push_str(" Nothing changed since the previous crawl."),
    }
    if active_incidents > 0 {
        s.push_str(&format!(
            " {} currently open.",
            plural(active_incidents, "incident is", "incidents are")
        ));
    }
    s
}

pub fn basis_statement(crawl: Option<&Crawl>) -> String {
    match crawl {
        None => "No crawl has been analysed for this website yet.".into(),
        Some(c) => format!(
            "Based on the crawl that finished {} ({} fetched from {}), the findings still open from \
             earlier crawls, and the website's monitors. These are checks of what the crawler and \
             monitors observed, not ranking or traffic data.",
            c.finished_at.unwrap_or(c.created_at).format("%Y-%m-%d %H:%M UTC"),
            plural(i64::from(c.pages_crawled), "URL", "URLs"),
            c.start_url
        ),
    }
}

pub fn limitations(crawl: Option<&Crawl>) -> Vec<String> {
    let mut l = Vec::new();
    let Some(c) = crawl else {
        return l;
    };
    match c.stop_reason.as_deref() {
        None => {}
        Some("page_budget") => l.push(
            "The crawl stopped at the website's page budget, so some pages were not checked and site-wide \
             findings were not marked resolved. Raise max_pages to cover the whole site."
                .into(),
        ),
        Some("robots_unavailable") => l.push(
            "robots.txt could not be fetched (server error or no response), so the crawler did not crawl \
             the site, as RFC 9309 requires. Fix robots.txt availability first."
                .into(),
        ),
        Some("emergency_stop") => {
            l.push("The crawl was halted by an emergency stop before it finished.".into())
        }
        Some(other) => l.push(format!("The crawl did not finish normally (stop reason: {other}).")),
    }
    if c.config
        .get("check_external_links")
        .and_then(Value::as_bool)
        == Some(false)
    {
        l.push("Links to other websites were not checked (check_external_links is off).".into());
    }
    let robots_skipped = c.pages_skipped > 0;
    if robots_skipped {
        l.push(format!(
            "{} skipped (robots.txt rules, scope or crawl-trap protection) and not analysed.",
            plural(i64::from(c.pages_skipped), "URL was", "URLs were")
        ));
    }
    l.push(
        "Pages were analysed as served (raw HTML), without running JavaScript. Content added by scripts is \
         not seen; findings on pages that look script-built are marked with lower confidence and need a check \
         in a browser."
            .into(),
    );
    l.push(
        "\"Not indexable in this crawl\" describes what the crawler saw. It is not Google's index status, which \
         only Search Console can confirm."
            .into(),
    );
    l.push(
        "Server errors and timeouts are what the crawler met at crawl time, retried a few times within the \
         crawl. One crawl cannot show whether a problem is persistent; the same error in two or more crawls can."
            .into(),
    );
    l.push(
        "Response times are measured by the crawler for the raw HTML only. They are not Core Web Vitals and \
         not real-user (field) data, which this report does not have."
            .into(),
    );
    l.push(
        "Findings marked heuristic or experimental are inferences that can be wrong; review them before acting."
            .into(),
    );
    l
}

fn stat(stats: &Value, key: &str) -> Option<i64> {
    stats.get(key).and_then(Value::as_i64)
}

pub fn crawl_activity(c: &Crawl, html_ok: Option<i64>) -> CrawlActivity {
    let crawled = i64::from(c.pages_crawled);
    let failed = i64::from(c.pages_failed);
    CrawlActivity {
        urls_discovered: i64::from(c.pages_discovered),
        urls_requested: crawled + failed,
        responses_received: crawled,
        requests_failed: failed,
        html_pages_analysed: html_ok.unwrap_or(0),
        urls_skipped: i64::from(c.pages_skipped),
        retries: stat(&c.stats, "retries"),
        throttled_responses: stat(&c.stats, "throttled_responses"),
        recovered_after_retry: stat(&c.stats, "recovered_after_retry"),
        max_retries: stat(&c.stats, "max_retries"),
        rendering: c
            .stats
            .get("rendering")
            .and_then(Value::as_str)
            .unwrap_or("raw_html")
            .to_string(),
    }
}

/// Settings of the crawl itself (not website fixes) that limited this report.
pub fn tool_configuration(crawl: Option<&Crawl>, search_connected: bool) -> Vec<String> {
    let mut t = Vec::new();
    let Some(c) = crawl else {
        return t;
    };
    if c.stop_reason.as_deref() == Some("page_budget") {
        t.push("Raise the page limit (max_pages) so the next crawl covers the whole site.".into());
    }
    if c.config
        .get("check_external_links")
        .and_then(Value::as_bool)
        == Some(false)
    {
        t.push("Turn on check_external_links to check links to other websites.".into());
    }
    if stat(&c.stats, "max_retries") == Some(0) {
        t.push(
            "Retries are off (max_retries = 0), so a single slow or failed answer is reported as is. \
             Set max_retries to 2 to tell one-off errors from reproducible ones."
                .into(),
        );
    }
    if stat(&c.stats, "throttled_responses").unwrap_or(0) > 0 {
        t.push(
            "The site asked the crawler to slow down (HTTP 429 or 503). Lower the crawl speed \
             (requests per second) for the next crawl."
                .into(),
        );
    }
    if !search_connected {
        t.push(
            "Connect Google Search Console to see Google's own indexing and search data next to these findings."
                .into(),
        );
    }
    t
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn headline_without_crawl() {
        let h = headline(false, &SeverityTotals::default(), 0, 0, None, 0);
        assert!(h.starts_with("No crawl"));
    }

    #[test]
    fn headline_reports_only_observed_numbers() {
        let open = SeverityTotals {
            critical: 1,
            high: 3,
            medium: 4,
            low: 2,
            info: 9,
        };
        let h = headline(
            true,
            &open,
            40,
            5,
            Some(&ChangeCounts {
                opened: 2,
                resolved: 6,
                regressed: 1,
            }),
            1,
        );
        assert_eq!(
            h,
            "1 critical issue and 3 high-severity issues need attention, affecting 5 of the 40 pages checked; \
             6 issues of medium or low severity are also open. Since the previous crawl: 2 new, 6 confirmed \
             fixed, 1 came back. 1 incident is currently open."
        );
    }

    #[test]
    fn clean_site_headline() {
        let h = headline(
            true,
            &SeverityTotals::default(),
            1,
            0,
            Some(&ChangeCounts::default()),
            0,
        );
        assert_eq!(
            h,
            "No critical or high-severity issues are open across the 1 page checked. Nothing changed since \
             the previous crawl."
        );
    }

    #[test]
    fn first_crawl_is_a_baseline() {
        let open = SeverityTotals {
            high: 2,
            ..Default::default()
        };
        let h = headline(true, &open, 10, 2, None, 0);
        assert!(
            h.contains("first analysed crawl, so it is the baseline"),
            "{h}"
        );
        assert!(!h.contains("Since the previous crawl"), "{h}");
    }

    #[test]
    fn display_zone_parsing() {
        assert_eq!(DisplayZone::parse("+03:00").unwrap().offset_minutes, 180);
        assert_eq!(DisplayZone::parse("+03:00").unwrap().label, "UTC+03:00");
        assert_eq!(DisplayZone::parse("-0530").unwrap().offset_minutes, -330);
        assert_eq!(DisplayZone::parse("UTC").unwrap(), DisplayZone::default());
        assert!(DisplayZone::parse("+15:00").is_none());
        assert!(DisplayZone::parse("Africa/Dar_es_Salaam").is_none());
        let t = chrono::DateTime::parse_from_rfc3339("2026-12-12T18:04:00Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            DisplayZone::parse("+3").unwrap().format(t),
            "2026-12-12 21:04 UTC+03:00"
        );
    }

    #[test]
    fn severity_totals_from_json() {
        let t = SeverityTotals::from_json(&serde_json::json!({"critical": 2, "low": 1})).unwrap();
        assert_eq!(t.total(), 3);
        assert_eq!(t.critical, 2);
    }
}
