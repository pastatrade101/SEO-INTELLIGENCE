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

pub mod csv;
pub mod health;
pub mod html;
pub mod insights;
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
    /// Technical SEO Health: a 0-100 summary of the findings observed in the
    /// latest crawl, its badge, crawl completeness and the main factors.
    /// See [`health`] for the formula. Not a Google score.
    pub health: health::Health,
    /// Plain-language notes: counts inflated by a partial crawl, practical
    /// fixes from the measurements, the check's own speed and whether a
    /// bigger page limit is worth a new check.
    pub insights: insights::Insights,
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
    /// Link to the full findings online, printed in HTML, Markdown and PDF
    /// renderings when the caller passes one (http or https only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details_url: Option<String>,
    /// AI Answer Readiness of the latest analysed crawl (see
    /// `seo_audit::answer_readiness`): a separate analysis with its own
    /// checks and counts and no score. It never changes the findings or the
    /// health score above. Absent for crawls analysed before it existed.
    #[schema(value_type = Option<Object>)]
    pub answer_readiness: Option<Value>,
}

/// Drop development, private and malformed report links.
pub fn safe_link(input: &str) -> Option<String> {
    let input = input.trim();
    if input.len() > 2000
        || input
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '<' || c == '>')
    {
        return None;
    }
    let url = url::Url::parse(input).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return None;
    }
    match url.host()? {
        url::Host::Domain(domain) => {
            let domain = domain.trim_end_matches('.').to_ascii_lowercase();
            if !domain.contains('.')
                || domain.ends_with(".localhost")
                || domain.ends_with(".local")
                || domain.ends_with(".internal")
                || domain.ends_with(".test")
                || domain.ends_with(".invalid")
            {
                return None;
            }
        }
        url::Host::Ipv4(ip) => {
            if ip.is_private()
                || ip.is_loopback()
                || ip.is_link_local()
                || ip.is_unspecified()
                || ip.is_broadcast()
                || ip.is_documentation()
                || ip.is_multicast()
                || ip.octets()[0] == 0
            {
                return None;
            }
        }
        url::Host::Ipv6(ip) => {
            if ip.is_loopback()
                || ip.is_unspecified()
                || ip.is_unique_local()
                || ip.is_unicast_link_local()
                || ip.is_multicast()
                || ip.to_ipv4_mapped().is_some()
            {
                return None;
            }
        }
    }
    Some(input.to_string())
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
    /// Answers that asked the crawler to slow down (429, or 503 with a
    /// Retry-After header). A bare 503 is counted as a server error instead.
    pub throttled_responses: Option<i64>,
    /// URLs that failed first and then answered on a retry.
    pub recovered_after_retry: Option<i64>,
    /// Failed pages asked for once more after the crawl, one at a time
    /// (sequential recheck). `None` when the crawl made no recheck.
    pub rechecked: Option<i64>,
    /// Of those, pages that answered normally on the recheck.
    pub recheck_succeeded: Option<i64>,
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
    let answer_readiness = match &crawl {
        Some(c) => crawls::answer_readiness(tx.conn(), c.id).await?,
        None => None,
    };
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
            let changes = q::crawl_changes(tx, c.id, CHANGES_LISTED).await?;
            let counts = change_counts(&q::crawl_change_counts(tx, c.id).await?);
            let checked = q::pages_done(tx, c.id).await?;
            let serious = q::pages_with_serious_findings(tx, website_id, c.id).await?;
            let any = q::pages_with_open_findings(tx, website_id, c.id).await?;
            let top = q::top_pages(tx, c.id, 10).await?;
            (Some(cov), changes, counts, checked, serious, any, top)
        }
        None => (None, vec![], ChangeCounts::default(), 0, 0, 0, vec![]),
    };

    let mut report = assemble(Parts {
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
    });
    report.answer_readiness = answer_readiness;
    Ok(report)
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

    let health = health::compute(&health::HealthInput {
        crawl: p.crawl.as_ref(),
        pages_checked: p.pages_checked,
        html_ok: p.coverage.as_ref().map(|c| c.counts.html_ok),
        groups: &p.plan,
        search_connected: p.search.is_some(),
    });
    let insights = insights::compute(&insights::InsightInput {
        crawl: p.crawl.as_ref(),
        pages_checked: p.pages_checked,
        coverage: p.coverage.as_ref(),
        groups: &p.plan,
    });

    let mut suggestions = p.suggestions;
    suggestions.sort_by(|a, b| b.score.total_cmp(&a.score));
    suggestions.truncate(10);

    SiteReport {
        schema_version: SCHEMA_VERSION,
        generated_at: p.now,
        timezone: DisplayZone::default(),
        details_url: None,
        answer_readiness: None,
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
        health,
        insights,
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
            (
                "Failed pages rechecked one at a time after the crawl",
                opt(self.rechecked),
            ),
            (
                "Succeeded on that later recheck",
                opt(self.recheck_succeeded),
            ),
            (
                "Slow-down answers (429, or 503 with Retry-After)",
                opt(self.throttled_responses),
            ),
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
    /// Method used for this report, including any bounded browser sample.
    pub fn method_summary(&self) -> String {
        let rendering = self
            .basis
            .crawl_activity
            .as_ref()
            .map(|a| a.rendering.as_str())
            .unwrap_or("raw_html");
        if rendering == "raw_html" {
            "Raw HTML only; JavaScript was not executed. Links and sitemaps were followed within scope, respecting robots.txt.".into()
        } else {
            format!(
                "{rendering} Links and sitemaps were followed within scope, respecting robots.txt."
            )
        }
    }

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
/// How sure the engine is that an issue is real, as a word. The number
/// behind it is a fixed score each rule assigns from what it checked (for
/// example lower when a page looks script-built or a failure was seen only
/// once); it is not a statistical probability.
pub fn confidence_label(c: f64) -> &'static str {
    if c >= 0.95 {
        "confirmed"
    } else if c >= 0.75 {
        "likely"
    } else {
        "needs checking"
    }
}

/// Explains the confidence words, for legends and glossaries.
pub const CONFIDENCE_NOTE: &str = "Confidence: confirmed = the crawler saw it directly (for example every attempt \
     failed, or the tag is in the HTML); likely = seen, but something could explain it away (seen once, or the page \
     may build content with scripts); needs checking = an inference worth a manual look. These are rule-based \
     labels, not statistical probabilities.";

/// Most lines of evidence shown for one example.
const EVIDENCE_LINES: usize = 8;
/// Longest evidence line, in characters.
const EVIDENCE_CHARS: usize = 220;

fn ev_str(v: &Value) -> Option<String> {
    match v {
        Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(if *b { "yes" } else { "no" }.into()),
        _ => None,
    }
}

fn clip(s: &str) -> String {
    let clean: String = s
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if clean.chars().count() <= EVIDENCE_CHARS {
        clean
    } else {
        format!(
            "{}...",
            clean.chars().take(EVIDENCE_CHARS - 3).collect::<String>()
        )
    }
}

/// The answer one request got: status, or the network error.
fn answer(v: &Value) -> String {
    match (
        v.get("status").and_then(ev_str),
        v.get("error").and_then(ev_str),
    ) {
        (Some(st), _) => format!("HTTP {st}"),
        (None, Some(e)) => e.replace('_', " "),
        (None, None) => "no answer".into(),
    }
}

fn anchor_text(v: &Value) -> String {
    v.get("anchor")
        .and_then(ev_str)
        .map(|a| format!(", link text \"{a}\""))
        .unwrap_or_default()
}

fn humanise(key: &str) -> String {
    capitalise(&key.replace('_', " "))
}

/// What a finding's evidence shows, as short plain lines (at most four).
/// Crawled text in it is untrusted: callers escape it for their format.
pub fn evidence_lines(rule_id: &str, ev: &Value) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let Some(o) = ev.as_object() else {
        return out;
    };
    let mut used: Vec<&str> = vec![
        "depends_on",
        "root_cause",
        "destination_failure",
        "cause",
        "persistence",
        "source",
        "rendered_checked",
        "server_error_targets",
        "source_page",
        "checked_url",
        "page",
        "count",
        "method",
        "scope_note",
    ];
    if rule_id == "javascript.rendered_difference" {
        if let Some(changes) = o.get("changes").and_then(Value::as_array) {
            let names: Vec<String> = changes.iter().filter_map(ev_str).collect();
            if !names.is_empty() {
                out.push(format!("Changed after JavaScript: {}", names.join(", ")));
            }
        }
        for (label, raw_key, rendered_key) in [
            ("Title", "raw_title", "rendered_title"),
            ("Description", "raw_description", "rendered_description"),
            ("H1", "raw_h1", "rendered_h1"),
            ("Canonical", "raw_canonicals", "rendered_canonicals"),
            ("Robots", "raw_robots", "rendered_robots"),
            ("Word count", "raw_word_count", "rendered_word_count"),
            ("Link count", "raw_link_count", "rendered_link_count"),
        ] {
            let (a, b) = (
                o.get(raw_key).unwrap_or(&Value::Null),
                o.get(rendered_key).unwrap_or(&Value::Null),
            );
            if a != b {
                let display = |v: &Value| -> String {
                    if let Some(items) = v.as_array() {
                        let values: Vec<String> = items.iter().filter_map(ev_str).collect();
                        if values.is_empty() {
                            "none".into()
                        } else {
                            values.join(", ")
                        }
                    } else {
                        ev_str(v).unwrap_or_else(|| "none".into())
                    }
                };
                out.push(format!(
                    "{label}: raw = {}; rendered = {}",
                    display(a),
                    display(b)
                ));
            }
            used.extend([raw_key, rendered_key]);
        }
        used.push("changes");
    }
    // Group values and site-level evidence must precede URL lists; otherwise
    // the line limit hides the actual reason for the finding.
    if let Some(value) = o.get("value").and_then(ev_str) {
        let label = match rule_id {
            "title.duplicate" => "Shared title",
            "meta_description.duplicate" => "Shared description",
            _ => "Shared value",
        };
        out.push(format!("{label}: \"{value}\""));
        used.push("value");
    }
    if let Some(url) = o.get("checked_url").and_then(ev_str) {
        out.push(format!("Checked URL: {url}"));
    }
    if matches!(rule_id, "title.duplicate" | "meta_description.duplicate") {
        if let Some(language) = o.get("language").and_then(ev_str) {
            out.push(format!("Language: {language}"));
        }
        if let Some(canonical) = o.get("canonical").and_then(ev_str) {
            out.push(format!("Canonical: {canonical}"));
        }
        if let Some(alternates) = o.get("hreflang").and_then(Value::as_array) {
            let items: Vec<String> = alternates
                .iter()
                .take(6)
                .filter_map(|a| {
                    Some(format!(
                        "{}: {}",
                        a.get("lang").and_then(ev_str)?,
                        a.get("href").and_then(ev_str)?
                    ))
                })
                .collect();
            if !items.is_empty() {
                out.push(format!("hreflang alternatives: {}", items.join("; ")));
            }
        }
        used.extend(["language", "canonical", "hreflang"]);
    }
    // Requests made for the URL itself (availability rules).
    if let Some(a) = o.get("attempts").and_then(Value::as_array) {
        let parts: Vec<String> = a
            .iter()
            .take(3)
            .map(|x| {
                let mut t = answer(x);
                if let Some(ms) = x.get("ms").and_then(Value::as_u64) {
                    t.push_str(&format!(" after {ms} ms"));
                }
                if let Some(at) = x.get("at").and_then(Value::as_str) {
                    t.push_str(&format!(" at {at}"));
                }
                if let Some(id) = x.get("request_id").and_then(ev_str) {
                    t.push_str(&format!(" (request id {id})"));
                }
                t
            })
            .collect();
        if !parts.is_empty() {
            out.push(format!("Attempts: {}", parts.join("; ")));
        }
        used.extend(["attempts", "status", "error", "retry_after_s"]);
    }
    if let Some(l) = o.get("persistence_label").and_then(ev_str) {
        if rule_id == "http.rate_limit_recovered" {
            out.push("Rate-limited by the server; a later retry succeeded.".into());
        } else {
            out.push(capitalise(&l));
        }
        used.push("persistence_label");
    }
    // The later sequential recheck of a page that failed during the crawl.
    if let Some(r) = o.get("recheck").filter(|r| r.is_object()) {
        let mut t = format!("Later sequential recheck: {}", answer(r));
        if let Some(at) = r.get("at").and_then(Value::as_str) {
            t.push_str(&format!(" at {at}"));
        }
        if let Some(g) = r.get("gap_ms").and_then(Value::as_u64) {
            t.push_str(&format!(
                ", {:.1} s after the previous request",
                g as f64 / 1000.0
            ));
        }
        if r.get("succeeded").and_then(Value::as_bool) == Some(true) {
            t.push_str(". It failed during the crawl and succeeded on this later recheck; the cause is not known.");
        } else {
            t.push_str(". The cause is not known.");
        }
        out.push(t);
        used.push("recheck");
    }
    // Findings related to another finding (same URL or same response).
    if let Some(r) = o.get("related").filter(|r| r.is_object()) {
        let name = |v: &Value| {
            v.get("rule_name")
                .and_then(ev_str)
                .or_else(|| v.get("rule").and_then(ev_str))
                .unwrap_or_default()
        };
        let line = match r.get("relation").and_then(Value::as_str) {
            Some("same_placeholder_response") => format!(
                "Related: this page is one of {} possible empty or placeholder pages (\"{}\"). Counted once in the health score; not a confirmed cause.",
                r.get("group_size").and_then(Value::as_u64).unwrap_or(0),
                name(r)
            ),
            _ if r.get("rules").is_some() => {
                let names: Vec<String> = r["rules"]
                    .as_array()
                    .map(|a| a.iter().map(|x| format!("\"{}\"", name(x))).collect())
                    .unwrap_or_default();
                format!(
                    "Related: {} of {} broken links point at URLs that have their own finding ({}). Counted once in the health score; not a confirmed cause.",
                    r.get("related_links").and_then(Value::as_u64).unwrap_or(0),
                    r.get("of").and_then(Value::as_u64).unwrap_or(0),
                    names.join(", ")
                )
            }
            _ => format!(
                "Related: the same URL also has the \"{}\" finding. Counted once in the health score; not a confirmed cause.",
                name(r)
            ),
        };
        out.push(line);
        used.push("related");
    }
    if rule_id == "content.possible_placeholder" {
        let headings: Vec<String> = o
            .get("headings")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(ev_str).take(6).collect())
            .unwrap_or_default();
        out.push(if headings.is_empty() {
            "No headings and no H1 on the page".into()
        } else {
            format!(
                "No H1; every heading is part of the site template: {}",
                headings.join(", ")
            )
        });
        if let Some(urls) = o.get("urls").and_then(Value::as_array) {
            let n = o.get("group_size").and_then(Value::as_u64).unwrap_or(0);
            let list: Vec<String> = urls.iter().filter_map(ev_str).take(3).collect();
            out.push(format!(
                "Same text on {n} pages, for example {}",
                list.join(", ")
            ));
        }
        if o.get("verdict").and_then(Value::as_str) == Some("needs_review_javascript") {
            out.push("The page may build its content with JavaScript; it was not rendered in this check.".into());
        } else if o.get("rendered_also_empty").and_then(Value::as_bool) == Some(true) {
            out.push("The rendered page (after JavaScript) was also empty.".into());
        }
        used.extend([
            "verdict",
            "group_id",
            "group_size",
            "urls",
            "match",
            "headings",
            "h1_count",
            "template_headings",
            "readable_pages",
            "rules",
            "rendered_also_empty",
            "js_dependent",
            "word_count",
            "response_ms",
            "checked_at",
            "status",
        ]);
    }
    // Broken links on a page: where each one points and what it answered.
    if let Some(items) = o.get("items").and_then(Value::as_array) {
        for it in items.iter().take(3) {
            if let Some(u) = it.get("url").and_then(ev_str) {
                let mut t = format!("Link to {u}: {}{}", answer(it), anchor_text(it));
                if let Some(f) = it.get("final_url").and_then(ev_str) {
                    t.push_str(&format!(", ends at {f}"));
                }
                out.push(t);
            }
        }
        if items.len() > 3 {
            out.push(format!("and {} more on this page", items.len() - 3));
        }
        used.extend(["items", "check_note"]);
    }
    if let Some(m) = o.get("missing").and_then(Value::as_array) {
        let names: Vec<String> = m.iter().filter_map(ev_str).collect();
        if !names.is_empty() {
            out.push(format!("Missing headers: {}", names.join(", ")));
        }
        used.push("missing");
    }
    let meta_robots = o.get("meta_robots").and_then(|v| {
        v.as_array()
            .map(|a| a.iter().filter_map(ev_str).collect::<Vec<_>>().join(", "))
            .filter(|s| !s.is_empty())
            .or_else(|| ev_str(v))
    });
    match (meta_robots, o.get("x_robots_tag").and_then(ev_str)) {
        (None, None) => {}
        (m, x) => {
            if let Some(m) = m {
                out.push(format!("Robots meta tag in the HTML: \"{m}\""));
            }
            if let Some(x) = x {
                out.push(format!("X-Robots-Tag header: \"{x}\""));
            }
        }
    }
    used.extend(["meta_robots", "x_robots_tag"]);
    if let Some(t) = o.get("title").and_then(ev_str) {
        let len = o
            .get("length")
            .and_then(Value::as_u64)
            .map(|n| format!(" ({n} characters)"))
            .unwrap_or_default();
        out.push(format!("Title: \"{t}\"{len}"));
        used.extend(["title", "length", "max", "min"]);
    }
    if let Some(r) = o.get("reason").and_then(ev_str) {
        let sm = o
            .get("sitemap")
            .and_then(ev_str)
            .map(|s| format!(", listed in {s}"))
            .unwrap_or_default();
        out.push(format!("Reason: {}{sm}", r.replace('_', " ")));
        used.extend(["reason", "sitemap"]);
    }
    if let Some(l) = o.get("linked_from").and_then(Value::as_array) {
        for x in l.iter().take(2) {
            if let Some(u) = x.get("url").and_then(ev_str) {
                out.push(format!("Linked from {u}{}", anchor_text(x)));
            }
        }
        used.push("linked_from");
    }
    if let Some(imgs) = o.get("images").and_then(Value::as_array) {
        let names: Vec<String> = imgs
            .iter()
            .take(3)
            .filter_map(|i| {
                ev_str(i).or_else(|| i.get("src").or_else(|| i.get("url")).and_then(ev_str))
            })
            .collect();
        if !names.is_empty() {
            out.push(format!("Images: {}", names.join(", ")));
        }
        used.push("images");
    }
    if let Some(ps) = o.get("params").and_then(Value::as_array) {
        let names: Vec<String> = ps
            .iter()
            .take(5)
            .filter_map(|p| {
                let k = p.get("param").and_then(ev_str)?;
                Some(match p.get("occurrences").and_then(Value::as_u64) {
                    Some(n) => format!("{k} ({n} URLs)"),
                    None => k,
                })
            })
            .collect();
        if !names.is_empty() {
            out.push(format!("Parameters: {}", names.join(", ")));
        }
        used.push("params");
    }
    // Anything else: plain fields, and lists as a count.
    for (k, v) in o {
        if used.contains(&k.as_str()) || out.len() >= EVIDENCE_LINES {
            continue;
        }
        if k == "note" || k == "check_note" {
            if let Some(n) = ev_str(v) {
                out.push(n);
            }
        } else if let Some(x) = ev_str(v) {
            out.push(format!("{}: {x}", humanise(k)));
        } else if let Some(a) = v.as_array() {
            let firsts: Vec<String> = a
                .iter()
                .take(3)
                .filter_map(|x| ev_str(x).or_else(|| x.get("url").and_then(ev_str)))
                .collect();
            if !firsts.is_empty() {
                out.push(format!("{}: {}", humanise(k), firsts.join(", ")));
            }
        }
    }
    let _ = rule_id;
    out.truncate(EVIDENCE_LINES);
    out.iter().map(|l| clip(l)).collect()
}

/// The examples of an issue group with what was seen at each, in the order
/// of `example_urls`.
pub fn example_evidence(i: &ActionItem) -> Vec<(Option<String>, Vec<String>)> {
    i.example_evidence
        .as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    (x.get("url").and_then(ev_str), {
                        let mut lines = Vec::new();
                        if let Some(at) = x.get("last_observed_at").and_then(ev_str) {
                            let state = if x.get("observed_latest").and_then(Value::as_bool)
                                == Some(true)
                            {
                                "Observed in latest crawl"
                            } else {
                                "Open, not rechecked in latest crawl"
                            };
                            lines.push(format!("{state}; last observed {at}"));
                            let crawl_status = x
                                .get("latest_crawl_status")
                                .and_then(Value::as_str)
                                .unwrap_or("not reached");
                            let http = x
                                .get("latest_http_status")
                                .and_then(Value::as_i64)
                                .map(|n| format!(", HTTP {n}"))
                                .unwrap_or_default();
                            let cached = x
                                .get("cached_http_status")
                                .and_then(Value::as_i64)
                                .map(|n| format!("; reused cached HTTP {n} content"))
                                .unwrap_or_default();
                            lines.push(format!("Latest crawl: {crawl_status}{http}{cached}"));
                        } else if let Some(at) = x.get("last_processed_at").and_then(ev_str) {
                            lines.push(format!(
                                "Observation time unavailable; finding processed {at}"
                            ));
                        }
                        let stored = x
                            .get("evidence")
                            .map(|e| evidence_lines(&i.rule_id, e))
                            .unwrap_or_default();
                        if stored.is_empty() {
                            lines.push("Evidence unavailable".into());
                        } else {
                            lines.extend(stored);
                        }
                        lines
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Evidence lines for one example URL of a group (empty when none stored).
pub fn evidence_for(i: &ActionItem, url: &str) -> Vec<String> {
    example_evidence(i)
        .into_iter()
        .find(|(u, _)| u.as_deref() == Some(url))
        .map(|(_, l)| l)
        .unwrap_or_else(|| vec!["Evidence unavailable".into()])
}

/// Most changes listed in a report (the JSON keeps this many).
pub const CHANGES_LISTED: i64 = 50;

/// How the listed changes were picked and what "fixed" means, for a list
/// that shows `shown` of them.
pub fn changes_note(c: &ChangeCounts, shown: usize, details: bool) -> String {
    let total = c.opened + c.resolved + c.regressed;
    let mut t = String::from(
        "\"Fixed\" means the crawler checked that page again and did not see that specific finding any more; \
         it does not prove the page is healthy. Findings on pages this crawl could not read (server errors, \
         timeouts, pages not reached) stay open as not rechecked; they are never counted as fixed."
    );
    if (shown as i64) < total {
        t.push_str(&format!(
            " This crawl had {total} changes; the list shows {shown} of them, picked by severity (most severe \
             first) and, within a severity, new, then came back, then fixed. {}",
            if details { "See the linked findings view for the complete list." } else { "Ask the report provider for the complete stored history." }
        ));
    }
    t
}

/// One plain sentence group on how the crawled URLs answered and how many
/// of the pages that loaded are indexable. The numbers add up to the status
/// breakdown: loaded pages + error pages + redirects + no answer.
pub fn coverage_text(k: &CoverageCounts) -> String {
    let mut t = format!(
        "{} pages loaded as HTML (2xx). Of these, {} were indexable in this crawl and {} were not \
         (noindex, or a canonical pointing to another URL).",
        k.html_ok, k.indexable, k.non_indexable
    );
    let mut other = Vec::new();
    if k.error_pages > 0 {
        other.push(format!(
            "{} answered with an error (4xx or 5xx)",
            plural(k.error_pages, "URL", "URLs")
        ));
    }
    if k.redirects > 0 {
        other.push(format!("{} redirected", plural(k.redirects, "URL", "URLs")));
    }
    if k.no_answer > 0 {
        other.push(format!(
            "{} gave no answer",
            plural(k.no_answer, "URL", "URLs")
        ));
    }
    if !other.is_empty() {
        t.push_str(&format!(
            " {}; these are not counted as pages above.",
            capitalise(&join_and(&other))
        ));
    }
    t.push_str(&format!(
        " {} of the checked URLs are listed in a sitemap, and {} indexable {} in no sitemap. \
         \"Indexable in this crawl\" is what the crawler saw, not Google's index.",
        k.in_sitemap,
        k.indexable_not_in_sitemap,
        if k.indexable_not_in_sitemap == 1 {
            "page is"
        } else {
            "pages are"
        }
    ));
    t
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

fn join_and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} and {b}"),
        [rest @ .., last] => format!("{}, and {last}", rest.join(", ")),
    }
}

pub fn scope_text(i: &ActionItem) -> String {
    let mut s = if i.affected_pages > 0 {
        plural(i.affected_pages, "page", "pages")
    } else {
        plural(i.affected, "site-wide finding", "site-wide findings")
    };
    if i.affected_pages > 0 && i.affected != i.affected_pages {
        s.push_str(&format!(" ({} findings)", i.affected));
    }
    s.push_str(&format!(
        "; {} observed in latest crawl, {} open but not rechecked",
        i.observed_latest, i.not_rechecked
    ));
    s
}

/// The "related findings" sentence, when most of an issue's findings are
/// related to another issue's findings (same failing URL, or the same
/// placeholder response). It never claims a confirmed cause.
pub fn root_cause_text(i: &ActionItem) -> Option<String> {
    let dep = i.depends_on.as_deref()?;
    let name = seo_audit::rules::rule_name(dep).unwrap_or(dep);
    Some(if dep == "content.possible_placeholder" {
        format!(
            "{} of {} findings are on possible empty or placeholder pages. They are likely the same symptom: check those pages first. Counted once in the health score; not a confirmed cause.",
            i.dependent, i.affected
        )
    } else {
        format!(
            "{} of {} findings involve URLs that also have their own \"{name}\" finding (the same failing destination). Fixing that may clear many of these. Counted once in the health score; not a confirmed cause.",
            i.dependent, i.affected
        )
    })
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
            "No critical or high-severity findings are open in this tool; the latest crawl checked {}",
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
            "{} remain open across all crawls; the latest crawl observed serious issues on {} of the {} checked",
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
        Some(_) => s.push_str(" No findings were recorded as new, fixed or returned in this crawl."),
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
        Some("time_budget") => l.push(format!(
            "The crawl reached its time limit ({} minutes) and stopped, so some pages were not checked and \
             site-wide findings were not marked resolved. A slow site or many failing pages make crawls longer; \
             raise max_crawl_minutes or fix the slow pages first.",
            c.config
                .get("max_crawl_minutes")
                .and_then(Value::as_u64)
                .unwrap_or(60)
        )),
        Some("engine_error") => l.push(
            "The crawl stopped after repeated internal errors in this tool, not because of the website. Pages \
             checked before that are included; start a new crawl to complete the check."
                .into(),
        ),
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
    if c.config.get("render_javascript").and_then(Value::as_bool) == Some(true) {
        let attempted = stat(&c.stats, "render_attempted").unwrap_or(0);
        let success = stat(&c.stats, "render_success").unwrap_or(0);
        let failed = stat(&c.stats, "render_failed").unwrap_or(0);
        l.push(format!("Raw HTML remains the basis of crawl and indexing findings. JavaScript was checked on {success} of {attempted} attempted pages (maximum 20); {failed} renders failed. The isolated browser blocks third-party requests, images, frames and non-GET requests, so results can be incomplete. Rendered links are compared but are not crawled."));
    } else {
        l.push("Pages were analysed as served (raw HTML), without running JavaScript. Content added by scripts is not seen; findings on script-built pages need a browser check.".into());
    }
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
    if let Some(r) = crawl.and_then(|c| recheck_sentence(&c.stats)) {
        l.push(r);
    }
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

/// A counter of the sequential recheck, only when it asked for any page.
fn recheck_stat(stats: &Value, key: &str) -> Option<i64> {
    let r = stats.get("recheck")?;
    if r.get("sampled").and_then(Value::as_i64).unwrap_or(0) == 0 {
        return None;
    }
    r.get(key).and_then(Value::as_i64)
}

/// One sentence on the sequential recheck, when it asked for any page.
pub fn recheck_sentence(stats: &Value) -> Option<String> {
    let sampled = recheck_stat(stats, "sampled")?;
    let ok = recheck_stat(stats, "succeeded").unwrap_or(0);
    let candidates = stats
        .get("recheck")
        .and_then(|r| r.get("candidates"))
        .and_then(Value::as_i64)
        .unwrap_or(sampled);
    let mut s = format!(
        "After the crawl, {sampled} of the {candidates} failed page(s) were asked for once more, one at a time: \
         {ok} answered normally and {} still failed.",
        sampled - ok
    );
    if ok > 0 {
        s.push_str(
            " A page that answered normally failed during the crawl and succeeded on this later recheck.",
        );
    }
    s.push_str(" The cause of the failures is not known.");
    Some(s)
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
        rechecked: recheck_stat(&c.stats, "sampled"),
        recheck_succeeded: recheck_stat(&c.stats, "succeeded"),
        max_retries: stat(&c.stats, "max_retries"),
        rendering: if c.stats.get("rendering").and_then(Value::as_str)
            == Some("raw_html_with_rendered_sample")
        {
            format!("Raw HTML plus isolated JavaScript comparison: {} of {} attempted pages rendered (maximum 20).", stat(&c.stats, "render_success").unwrap_or(0), stat(&c.stats, "render_attempted").unwrap_or(0))
        } else {
            "raw_html".to_string()
        },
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
    if c.stop_reason.as_deref() == Some("time_budget") {
        t.push(
            "Raise the time limit (max_crawl_minutes), or lower the page limit, so the next crawl can finish."
                .into(),
        );
    }
    let throttled = stat(&c.stats, "throttled_responses").unwrap_or(0);
    let struggling = stat(&c.stats, "retries_reduced_hosts").unwrap_or(0) > 0;
    if throttled > 0 || struggling {
        t.push(format!(
            "{} This does not prove the site is down for visitors, and it does not show the cause.{} Recheck \
             some of the affected URLs yourself and compare with the server's own logs before treating them as \
             outages; a lower speed (fewer parallel requests, longer delay) can show whether the speed matters.",
            if throttled > 0 {
                "The site asked the crawler to slow down (HTTP 429, or 503 with Retry-After)."
            } else {
                "Many pages failed in a row, so the crawler slowed down and retried less."
            },
            recheck_sentence(&c.stats)
                .map(|r| format!(" {r}"))
                .unwrap_or_default()
        ));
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
    #[test]
    fn duplicate_values_headers_and_attempt_times_remain_visible() {
        let duplicate = super::evidence_lines(
            "title.duplicate",
            &serde_json::json!({"value":"Shared title", "urls":["https://example.com/a"], "group_size":2}),
        );
        assert!(duplicate
            .iter()
            .any(|line| line.contains("Shared title: \"Shared title\"")));
        let headers = super::evidence_lines(
            "security.headers",
            &serde_json::json!({"checked_url":"https://example.com/", "missing":["Strict-Transport-Security", "X-Content-Type-Options"]}),
        );
        assert!(headers
            .iter()
            .any(|line| line.contains("Strict-Transport-Security")));
        let attempt = super::evidence_lines(
            "http.server_error",
            &serde_json::json!({"attempts":[{"status":503,"at":"2026-12-12T20:50:12Z"}]}),
        );
        assert!(attempt
            .iter()
            .any(|line| line.contains("2026-12-12T20:50:12Z")));
    }

    #[test]
    fn report_links_reject_development_hosts() {
        for u in [
            "http://localhost:8000/report",
            "http://127.0.0.1/x",
            "http://[::1]/",
            "http://10.0.0.2/",
            "https://host.internal/x",
            "https://user:pass@example.com/",
        ] {
            assert!(super::safe_link(u).is_none(), "{u}");
        }
        assert!(super::safe_link("https://pastatrade101.com/").is_some());
    }

    use super::*;

    #[test]
    fn evidence_reads_as_plain_lines() {
        let broken = serde_json::json!({"count": 1, "items": [
            {"url": "https://e.test/a", "status": 404, "anchor": "Tours"}]});
        assert_eq!(
            evidence_lines("links.broken_internal", &broken),
            vec!["Link to https://e.test/a: HTTP 404, link text \"Tours\"".to_string()]
        );
        let noindex = serde_json::json!({"inlinks": 12, "depth": 1, "in_sitemap": true,
            "meta_robots": "noindex, follow", "x_robots_tag": null});
        let l = evidence_lines("indexability.noindex_linked", &noindex);
        assert_eq!(l[0], "Robots meta tag in the HTML: \"noindex, follow\"");
        assert!(l.contains(&"Inlinks: 12".to_string()), "{l:?}");
        let headers = serde_json::json!({"missing": ["Strict-Transport-Security", "X-Frame-Options"], "checked_url": "https://e.test/"});
        assert_eq!(
            evidence_lines("security.headers", &headers),
            vec![
                "Checked URL: https://e.test/".to_string(),
                "Missing headers: Strict-Transport-Security, X-Frame-Options".to_string()
            ]
        );
        let down = serde_json::json!({"status": 503, "attempts": [
            {"at": "2026-12-12T09:00:00Z", "status": 503, "ms": 3000, "request_id": "r1"},
            {"at": "2026-12-12T09:00:03Z", "error": "timeout"}],
            "persistence_label": "failed on every attempt in this crawl",
            "linked_from": [{"url": "https://e.test/", "anchor": "Home"}]});
        let l = evidence_lines("http.server_error", &down);
        assert_eq!(
            l[0],
            "Attempts: HTTP 503 after 3000 ms at 2026-12-12T09:00:00Z (request id r1); timeout at 2026-12-12T09:00:03Z"
        );
        assert_eq!(l[1], "Failed on every attempt in this crawl");
        assert_eq!(l[2], "Linked from https://e.test/, link text \"Home\"");
        assert!(evidence_lines("x", &serde_json::json!("not an object")).is_empty());
    }

    #[test]
    fn confidence_is_a_word_not_a_probability() {
        assert_eq!(confidence_label(1.0), "confirmed");
        assert_eq!(confidence_label(0.9), "likely");
        assert_eq!(confidence_label(0.4), "needs checking");
    }

    #[test]
    fn coverage_counts_add_up_to_the_status_breakdown() {
        // The emneladventures crawl: 245 URLs = 227 that loaded + 18 errors.
        let k = CoverageCounts {
            html_ok: 227,
            indexable: 220,
            non_indexable: 7,
            in_sitemap: 200,
            indexable_not_in_sitemap: 25,
            error_pages: 18,
            ..Default::default()
        };
        let t = coverage_text(&k);
        assert!(t.starts_with("227 pages loaded as HTML (2xx)"), "{t}");
        assert!(
            t.contains("220 were indexable in this crawl and 7 were not"),
            "{t}"
        );
        assert!(
            t.contains("18 URLs answered with an error (4xx or 5xx); these are not counted"),
            "{t}"
        );
        assert!(!t.contains("245"), "{t}");
        let k = CoverageCounts {
            error_pages: 1,
            redirects: 2,
            no_answer: 3,
            ..Default::default()
        };
        let t = coverage_text(&k);
        assert!(
            t.contains("1 URL answered with an error (4xx or 5xx), 2 URLs redirected, and 3 URLs gave no answer"),
            "{t}"
        );
    }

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
            "1 critical issue and 3 high-severity issues remain open across all crawls; the latest crawl observed serious issues on 5 of the 40 pages checked; \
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
            "No critical or high-severity findings are open in this tool; the latest crawl checked 1 page. No findings were recorded as new, fixed or returned in this crawl."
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
