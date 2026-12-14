//! Technical SEO Health: one 0-100 number that summarises the technical
//! findings observed in the latest analysed crawl, a badge, the crawl's
//! completeness shown beside it, and the factors that lowered it.
//!
//! It is a starting point for prioritising work, not an SEO standard and not
//! a Google score. It does not predict rankings or traffic, and a strong score
//! does not mean every page is healthy.
//!
//! # Formula
//!
//! The score starts at 100 points, divided between five areas ([`AREAS`]):
//! availability and indexing 45, internal links 25, content 15, performance
//! 10 and other checks (accessibility, security) 5. An area can never lose
//! more than its own points (its cap).
//!
//! Every kind of issue (rule) with findings observed in the latest crawl
//! costs:
//!
//! ```text
//! weight     = area points × severity factor × certainty factor
//! counted    = findings observed − related × (1 − DEPENDENT_FACTOR)
//! prevalence = counted ÷ findings observed             for a site-wide rule
//!            = clamp(√(counted ÷ pages checked), 0.1, 1)  per page rule
//!              (0 when nothing is left to count)
//! penalty    = weight × prevalence
//! ```
//!
//! * Severity factors ([`severity_factor`]): critical 1, high 0.7, medium
//!   0.4, low 0.15, note 0 (notes never lower the score).
//! * Certainty factors ([`certainty_factor`]): directly observed errors 1,
//!   best practice 0.8, heuristic ("likely problem") 0.5, experimental 0.25.
//!   In a partial crawl, rules that need the whole site to be judged
//!   ([`WHOLE_SITE_RULES`]: pages without incoming links, deep pages) count
//!   half again, because links on unchecked pages were not seen.
//! * The square root makes a problem on a few pages count, without letting a
//!   minor issue on every page dominate; the 0.1 floor keeps one confirmed
//!   problem on a large site visible.
//! * Related findings are charged once: a finding whose evidence relates it
//!   to another rule's current finding (a broken link, sitemap entry or
//!   regression on a URL that has its own availability finding, or a
//!   duplicate title on a possible placeholder page) counts at
//!   [`DEPENDENT_FACTOR`] (0), because the other finding already carries the
//!   cost. It stays listed. A shared URL or response is not claimed to be
//!   the cause.
//!
//! Penalties within one area combine like independent chances, so several
//! problems add up with diminishing returns and never pass the area's cap:
//! `area loss = points × (1 − Π(1 − penaltyᵢ ÷ points))`.
//! `score = round(100 − Σ area loss)`, then limited by the ceilings:
//!
//! * any critical, directly observed problem: at most 49;
//! * serious (high), directly observed availability or indexing problems on
//!   20% or more of checked pages: at most 49; on 5% or more: at most 79.
//!
//! Only findings observed in the latest crawl count. Older findings that the
//! crawl could not recheck are reported separately, never as current or
//! fixed. No score is given without an analysed, finished crawl with at least
//! one page that answered with readable HTML.
//!
//! All weights, factors, thresholds and ceilings are initial values chosen to
//! follow the order requested (availability and indexing first, then internal
//! links, content and performance); they are not a universal SEO standard.

use seo_db::crawls::Crawl;
use seo_db::findings::ActionItem;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

/// The five areas, their points (summing to 100) and the categories they
/// hold. Categories not listed fall into "other".
pub const AREAS: [(Area, f64); 5] = [
    (Area::AvailabilityIndexing, 45.0),
    (Area::InternalLinks, 25.0),
    (Area::Content, 15.0),
    (Area::Performance, 10.0),
    (Area::Other, 5.0),
];

/// Weight of a finding related to another current rule's finding (the
/// same failing URL or the same placeholder response): 0, so the shared
/// failure is charged once, with that rule.
pub const DEPENDENT_FACTOR: f64 = 0.0;
/// Smallest prevalence of a page rule with at least one current finding.
pub const MIN_PREVALENCE: f64 = 0.1;
/// Rules that can only be judged on the whole site.
pub const WHOLE_SITE_RULES: [&str; 2] = ["links.orphan", "links.click_depth"];
/// Extra factor for [`WHOLE_SITE_RULES`] in a partial crawl.
pub const PARTIAL_WHOLE_SITE_FACTOR: f64 = 0.5;
/// Badge thresholds: 80-100 strong foundation, 50-79 needs improvement.
pub const STRONG_FROM: u8 = 80;
pub const IMPROVE_FROM: u8 = 50;
/// Share of checked pages with serious confirmed availability or indexing
/// errors at which the score is capped below "strong" and below 50.
pub const SERIOUS_SHARE_IMPROVE: f64 = 0.05;
pub const SERIOUS_SHARE_ATTENTION: f64 = 0.20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    AvailabilityIndexing,
    InternalLinks,
    Content,
    Performance,
    Other,
}

impl Area {
    pub fn label(self) -> &'static str {
        match self {
            Area::AvailabilityIndexing => "Availability and indexing",
            Area::InternalLinks => "Internal links",
            Area::Content => "Content",
            Area::Performance => "Performance",
            Area::Other => "Other checks",
        }
    }

    pub fn points(self) -> f64 {
        AREAS
            .iter()
            .find(|(a, _)| *a == self)
            .map(|(_, p)| *p)
            .unwrap_or(0.0)
    }

    /// The area a finding category belongs to.
    pub fn of(category: &str) -> Area {
        match category {
            "availability" | "indexability" | "regressions" | "sitemaps" | "crawl_access"
            | "canonical" | "robots" => Area::AvailabilityIndexing,
            "links" | "redirects" | "crawl_efficiency" | "pagination" => Area::InternalLinks,
            "content" | "international" | "structured_data" | "rendering" => Area::Content,
            "performance" | "mobile" => Area::Performance,
            _ => Area::Other,
        }
    }
}

pub fn severity_factor(severity: &str) -> f64 {
    match severity {
        "critical" => 1.0,
        "high" => 0.7,
        "medium" => 0.4,
        "low" => 0.15,
        _ => 0.0,
    }
}

pub fn certainty_factor(classification: &str) -> f64 {
    match classification {
        "error" => 1.0,
        "best_practice" => 0.8,
        "heuristic" => 0.5,
        "experimental" => 0.25,
        _ => 0.5,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Band {
    StrongFoundation,
    NeedsImprovement,
    NeedsAttention,
}

impl Band {
    pub fn for_score(score: u8) -> Band {
        if score >= STRONG_FROM {
            Band::StrongFoundation
        } else if score >= IMPROVE_FROM {
            Band::NeedsImprovement
        } else {
            Band::NeedsAttention
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Band::StrongFoundation => "Strong foundation",
            Band::NeedsImprovement => "Needs improvement",
            Band::NeedsAttention => "Needs attention",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum CrawlStatus {
    Complete,
    Partial,
    Unavailable,
}

impl CrawlStatus {
    pub fn label(self) -> &'static str {
        match self {
            CrawlStatus::Complete => "Complete crawl",
            CrawlStatus::Partial => "Partial crawl",
            CrawlStatus::Unavailable => "Score unavailable",
        }
    }
}

/// One kind of issue that lowered the score.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct HealthFactor {
    pub rule_id: String,
    pub title: String,
    pub area: Area,
    pub area_label: String,
    /// Points this issue took off the score (its share of its area's loss).
    pub points: f64,
    /// Findings of the rule observed in the latest crawl.
    pub observed: i64,
    /// Some of its findings are related to another rule's findings and are
    /// charged with that rule instead (they stay listed).
    pub shares_root_cause: bool,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AreaLoss {
    pub area: Area,
    pub label: String,
    /// The area's share of the 100 points (its cap).
    pub points: f64,
    /// Points the area lost (0 to `points`).
    pub lost: f64,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Ceiling {
    pub max: u8,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Health {
    /// 0-100; absent when there is not enough data for a meaningful score.
    pub score: Option<u8>,
    pub band: Option<Band>,
    /// Badge text, or "Score unavailable".
    pub label: String,
    pub crawl_status: CrawlStatus,
    pub crawl_status_label: String,
    /// Why the crawl is complete or partial, or why there is no score.
    pub crawl_note: String,
    pub pages_checked: i64,
    /// Largest factors first (at most 5).
    pub factors: Vec<HealthFactor>,
    pub areas: Vec<AreaLoss>,
    /// Set when a ceiling lowered the score.
    pub ceiling: Option<Ceiling>,
    /// Older open findings that were not rechecked; not counted.
    pub not_rechecked: i64,
    /// What the score cannot see in this crawl.
    pub limitations: Vec<String>,
    /// "How this score works", one sentence per line.
    pub method: Vec<String>,
    pub disclaimer: String,
}

pub struct HealthInput<'a> {
    /// The latest analysed crawl.
    pub crawl: Option<&'a Crawl>,
    /// URLs that answered with any HTTP status in that crawl.
    pub pages_checked: i64,
    /// Of those, pages that answered 200 with readable HTML.
    pub html_ok: Option<i64>,
    /// Every open issue group of the website.
    pub groups: &'a [ActionItem],
    pub search_connected: bool,
}

pub const DISCLAIMER: &str = "Technical SEO Health is not a Google score. It does not predict \
     rankings or guarantee traffic, and a strong score does not mean every page is healthy.";

/// "How this score works", shared by the web page, PDF and Markdown.
pub fn method() -> Vec<String> {
    vec![
        "The score starts at 100. Points are split by area: availability and indexing 45, internal links 25, content 15, performance 10, other checks 5. An area can never lose more than its points.".into(),
        "Each kind of issue costs points by its severity, how certain the check is (confirmed problems count fully, likely problems half) and the share of checked pages it affects.".into(),
        "When one problem causes others, such as a page that fails and the links pointing to it, the follow-on findings count a quarter, so the same problem is not charged twice.".into(),
        "Only problems seen in this check count. Older findings that could not be rechecked are listed separately, not counted as current or fixed.".into(),
        "Serious confirmed problems cap the score: any critical problem, or serious availability or indexing errors on 20% or more of pages, keep it below 50; on 5% or more, below 80.".into(),
        "Bands: 80-100 Strong foundation, 50-79 Needs improvement, 0-49 Needs attention. These weights and thresholds are a starting point, not an SEO standard.".into(),
    ]
}

/// Thousands separators for counts printed in sentences.
pub fn fmt_int(n: i64) -> String {
    let s = n.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if n < 0 {
        format!("-{out}")
    } else {
        out
    }
}

/// URLs listed by the crawl's sitemaps, when known.
pub fn sitemap_urls(c: &Crawl) -> Option<i64> {
    let list = c.stats.get("sitemaps")?.as_array()?;
    Some(
        list.iter()
            .filter_map(|s| s.get("urls").and_then(Value::as_i64))
            .sum(),
    )
}

/// The crawl's page limit, when set.
pub fn max_pages(c: &Crawl) -> Option<i64> {
    c.config.get("max_pages").and_then(Value::as_i64)
}

fn stat(c: &Crawl, key: &str) -> i64 {
    c.stats.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn crawl_note(c: &Crawl) -> (CrawlStatus, String) {
    match c.stop_reason.as_deref() {
        None => (
            CrawlStatus::Complete,
            "The crawl finished within its configured scope. That does not prove every page of the website was found: pages that nothing links to and no sitemap lists cannot be discovered.".into(),
        ),
        Some("page_budget") => {
            let limit = max_pages(c).map_or_else(
                || "its page limit".to_string(),
                |m| format!("the {}-page limit", fmt_int(m)),
            );
            let crawled = i64::from(c.pages_crawled);
            let note = match sitemap_urls(c).filter(|n| *n > crawled) {
                Some(n) => format!(
                    "stopped at {limit}; about {} of the {} pages in the sitemap were not checked, so their problems are not counted.",
                    fmt_int(n - crawled),
                    fmt_int(n)
                ),
                None => format!(
                    "stopped at {limit}. Pages beyond the limit were not checked, so their problems are not counted."
                ),
            };
            (CrawlStatus::Partial, capitalise(&note))
        }
        Some("time_budget") => (
            CrawlStatus::Partial,
            "Stopped at the time limit before every page was checked. Unchecked pages are not counted.".into(),
        ),
        Some(other) => (
            CrawlStatus::Partial,
            format!(
                "Stopped early ({}). Unchecked pages are not counted.",
                other.replace('_', " ")
            ),
        ),
    }
}

fn limitations(input: &HealthInput, not_rechecked: i64) -> Vec<String> {
    let mut out = Vec::new();
    let Some(c) = input.crawl else {
        return out;
    };
    if c.stop_reason.is_some() {
        out.push(
            "Partial crawl: problems on pages that were not reached are missing from the score."
                .into(),
        );
    }
    if stat(c, "render_attempted") == 0 {
        out.push(
            "Pages were analysed as raw HTML; content added by JavaScript is not seen or scored."
                .into(),
        );
    }
    if c.pages_failed > 0 {
        out.push(format!(
            "{} could not be fetched; they count only through availability findings.",
            plural(i64::from(c.pages_failed), "page", "pages")
        ));
    }
    if not_rechecked > 0 {
        out.push(format!(
            "{} older {} not rechecked and {} not counted, neither as current nor as fixed.",
            fmt_int(not_rechecked),
            if not_rechecked == 1 {
                "finding was"
            } else {
                "findings were"
            },
            if not_rechecked == 1 { "is" } else { "are" },
        ));
    }
    if c.stats.get("resource_checks_stopped").is_some() {
        out.push("Checks of outbound links and images stopped at the time limit; some broken links may be missing.".into());
    }
    if c.config
        .get("check_external_links")
        .and_then(Value::as_bool)
        == Some(false)
    {
        out.push("Links to other websites were not checked.".into());
    }
    if !input.search_connected {
        out.push("No Google data is used (Search Console is not connected): the score covers technical checks only.".into());
    }
    out.push("Response times are the crawler's raw-HTML measurements, not Core Web Vitals or real-user data.".into());
    out
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{} {}", fmt_int(n), if n == 1 { one } else { many })
}

fn unavailable(input: &HealthInput, reason: &str, not_rechecked: i64) -> Health {
    Health {
        score: None,
        band: None,
        label: CrawlStatus::Unavailable.label().into(),
        crawl_status: CrawlStatus::Unavailable,
        crawl_status_label: CrawlStatus::Unavailable.label().into(),
        crawl_note: reason.into(),
        pages_checked: input.pages_checked.max(0),
        factors: vec![],
        areas: vec![],
        ceiling: None,
        not_rechecked,
        limitations: limitations(input, not_rechecked),
        method: method(),
        disclaimer: DISCLAIMER.into(),
    }
}

/// Why there is not enough data for a score, if so.
fn insufficient(input: &HealthInput) -> Option<&'static str> {
    let Some(c) = input.crawl else {
        return Some("No check has finished yet, so there is nothing to score.");
    };
    match c.status.as_str() {
        "completed" => {}
        "failed" => {
            return Some(
                "The check failed before it could analyse the website, so there is no score.",
            )
        }
        "cancelled" => {
            return Some("The check was stopped before it was analysed, so there is no score.")
        }
        _ => return Some("The check has not finished yet; the score appears once it is analysed."),
    }
    if c.analysis.is_none() {
        return Some("The check has not been analysed yet; the score appears once it is.");
    }
    if input.pages_checked <= 0 || input.html_ok == Some(0) {
        return Some("No page answered with readable HTML, so there is not enough data for a meaningful score.");
    }
    None
}

/// Computes Technical SEO Health. Deterministic: the same input always gives
/// the same output, whatever the order of `groups`.
pub fn compute(input: &HealthInput) -> Health {
    let not_rechecked: i64 = input.groups.iter().map(|g| g.not_rechecked.max(0)).sum();
    if let Some(reason) = insufficient(input) {
        return unavailable(input, reason, not_rechecked);
    }
    let Some(crawl) = input.crawl else {
        return unavailable(input, "No check has finished yet.", not_rechecked);
    };
    let partial = crawl.stop_reason.is_some();
    let pages = input.pages_checked.max(1) as f64;

    // Rules with current findings, in a fixed order.
    let mut current: Vec<&ActionItem> = input
        .groups
        .iter()
        .filter(|g| g.observed_latest > 0)
        .collect();
    current.sort_by(|a, b| a.rule_id.cmp(&b.rule_id));
    let is_current = |rule: &str| current.iter().any(|g| g.rule_id == rule);

    // (rule, area, penalty, shares root cause)
    let mut penalties: Vec<(&ActionItem, Area, f64, bool)> = Vec::new();
    for g in &current {
        let area = Area::of(&g.category);
        let mut certainty = certainty_factor(&g.classification);
        if partial && WHOLE_SITE_RULES.contains(&g.rule_id.as_str()) {
            certainty *= PARTIAL_WHOLE_SITE_FACTOR;
        }
        let weight = area.points() * severity_factor(&g.severity) * certainty;
        if weight <= 0.0 {
            continue;
        }
        // Findings related to another current rule's findings (the same
        // failing URL, or the same placeholder response) are charged with
        // that rule, so they count DEPENDENT_FACTOR each here.
        let related = g
            .related_rule
            .as_deref()
            .is_some_and(|other| other != g.rule_id && is_current(other))
            && g.related_latest > 0;
        let related_n = if related {
            g.related_latest.min(g.observed_latest)
        } else {
            0
        };
        let counted = (g.observed_latest - related_n) as f64 + related_n as f64 * DEPENDENT_FACTOR;
        let prevalence = if g.affected_pages > 0 {
            if counted <= 0.0 {
                0.0
            } else {
                (counted / pages).min(1.0).sqrt().clamp(MIN_PREVALENCE, 1.0)
            }
        } else {
            counted / g.observed_latest.max(1) as f64
        };
        penalties.push((g, area, weight * prevalence, related));
    }

    let mut areas = Vec::new();
    let mut factors: Vec<HealthFactor> = Vec::new();
    let mut total_loss = 0.0;
    for (area, points) in AREAS {
        let in_area: Vec<&(&ActionItem, Area, f64, bool)> =
            penalties.iter().filter(|p| p.1 == area).collect();
        let keep: f64 = in_area
            .iter()
            .map(|p| 1.0 - (p.2 / points).min(1.0))
            .product();
        let lost = points * (1.0 - keep);
        let raw_sum: f64 = in_area.iter().map(|p| p.2).sum();
        for p in &in_area {
            let share = if raw_sum > 0.0 { p.2 / raw_sum } else { 0.0 };
            factors.push(HealthFactor {
                rule_id: p.0.rule_id.clone(),
                title: p.0.title.clone(),
                area,
                area_label: area.label().into(),
                points: round1(lost * share),
                observed: p.0.observed_latest,
                shares_root_cause: p.3,
            });
        }
        total_loss += lost;
        areas.push(AreaLoss {
            area,
            label: area.label().into(),
            points,
            lost: round1(lost),
        });
    }
    factors.retain(|f| f.points > 0.0);
    factors.sort_by(|a, b| {
        b.points
            .total_cmp(&a.points)
            .then_with(|| a.rule_id.cmp(&b.rule_id))
    });
    factors.truncate(5);

    let raw = (100.0 - total_loss).round().clamp(0.0, 100.0) as u8;
    let ceiling = ceiling(&current, pages);
    let score = ceiling.as_ref().map_or(raw, |c| raw.min(c.max));
    let ceiling = ceiling.filter(|c| raw > c.max);
    let band = Band::for_score(score);
    let (status, note) = crawl_note(crawl);
    Health {
        score: Some(score),
        band: Some(band),
        label: band.label().into(),
        crawl_status: status,
        crawl_status_label: status.label().into(),
        crawl_note: note,
        pages_checked: input.pages_checked,
        factors,
        areas,
        ceiling,
        not_rechecked,
        limitations: limitations(input, not_rechecked),
        method: method(),
        disclaimer: DISCLAIMER.into(),
    }
}

fn ceiling(current: &[&ActionItem], pages: f64) -> Option<Ceiling> {
    let confirmed = |g: &&&ActionItem| g.classification == "error";
    if let Some(g) = current
        .iter()
        .filter(confirmed)
        .find(|g| g.severity == "critical")
    {
        return Some(Ceiling {
            max: IMPROVE_FROM - 1,
            reason: format!("A critical problem was confirmed: {}.", g.title),
        });
    }
    // Largest single rule, so overlapping rules on the same pages are not
    // added together.
    let worst = current
        .iter()
        .filter(confirmed)
        .filter(|g| g.severity == "high" && Area::of(&g.category) == Area::AvailabilityIndexing)
        .map(|g| {
            let n = if g.affected_pages > 0 {
                g.observed_latest as f64
            } else {
                pages
            };
            ((n / pages).min(1.0), g)
        })
        .max_by(|a, b| {
            a.0.total_cmp(&b.0)
                .then_with(|| b.1.rule_id.cmp(&a.1.rule_id))
        })?;
    let pct = (worst.0 * 100.0).round();
    if worst.0 >= SERIOUS_SHARE_ATTENTION {
        Some(Ceiling {
            max: IMPROVE_FROM - 1,
            reason: format!("{} affects {pct}% of checked pages.", worst.1.title),
        })
    } else if worst.0 >= SERIOUS_SHARE_IMPROVE {
        Some(Ceiling {
            max: STRONG_FROM - 1,
            reason: format!("{} affects {pct}% of checked pages.", worst.1.title),
        })
    } else {
        None
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
