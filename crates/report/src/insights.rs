//! Plain-language notes that explain what the numbers mean, the way an
//! analyst would after reading the report: which counts are real but
//! inflated by a partial crawl, which practical fixes come first (from the
//! measurements, biggest first), how fast the check itself was, and whether a
//! bigger page limit is worth a new check.
//!
//! Every note is derived from stored data; a note whose data is missing is
//! left out rather than guessed.

use seo_db::crawls::Crawl;
use seo_db::findings::ActionItem;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::health::{fmt_int, max_pages, sitemap_urls, WHOLE_SITE_RULES};
use crate::Coverage;

/// Typical server response at or above this is called slow (ms). Google's
/// guidance for time to first byte is 0.8 s; the crawler measures the full
/// HTML response, so this sits a little higher.
pub const SLOW_P50_MS: f64 = 1000.0;
/// The slowest tenth at or above this is called slow (ms).
pub const SLOW_P90_MS: f64 = 3000.0;
/// HTML (uncompressed) is called heavy from this median or largest size.
pub const HEAVY_P50_BYTES: f64 = 150_000.0;
pub const HEAVY_MAX_BYTES: i32 = 400_000;
/// Page limit suggested for a re-run never goes below this.
pub const MIN_RERUN_PAGES: i64 = 1000;

#[derive(Debug, Clone, Default, Serialize, ToSchema)]
pub struct Insights {
    /// Counts that are real but inflated, with why.
    pub caveats: Vec<Note>,
    /// Practical fixes, biggest first.
    pub fixes: Vec<Fix>,
    /// How fast and how thorough the check itself was.
    pub tool_speed: Option<String>,
    /// A new check with a bigger page limit would cover more of the site.
    pub rerun: Option<Rerun>,
}

impl Insights {
    pub fn is_empty(&self) -> bool {
        self.caveats.is_empty()
            && self.fixes.is_empty()
            && self.tool_speed.is_none()
            && self.rerun.is_none()
    }
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Note {
    pub rule_id: String,
    pub title: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Fix {
    /// Short instruction, e.g. "Cache the pages".
    pub title: String,
    /// What was measured and what to do.
    pub text: String,
    /// The finding group to open for the affected pages, when there is one.
    pub rule_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct Rerun {
    pub text: String,
    pub current_limit: Option<i64>,
    pub sitemap_urls: Option<i64>,
    /// Page limit for the next check.
    pub suggested_max_pages: i64,
}

pub struct InsightInput<'a> {
    pub crawl: Option<&'a Crawl>,
    pub pages_checked: i64,
    pub coverage: Option<&'a Coverage>,
    pub groups: &'a [ActionItem],
}

fn current<'a>(groups: &'a [ActionItem], rule: &str) -> Option<&'a ActionItem> {
    groups
        .iter()
        .find(|g| g.rule_id == rule && g.observed_latest > 0)
}

fn seconds(ms: f64) -> String {
    format!("{:.1} s", ms / 1000.0)
}

fn kb(bytes: f64) -> String {
    format!("{} KB", fmt_int((bytes / 1000.0).round() as i64))
}

/// URL path for display: "/tours" instead of the full address.
fn path_of(url: &str) -> String {
    match url::Url::parse(url) {
        Ok(u) => {
            let mut p = u.path().to_string();
            if let Some(q) = u.query() {
                p.push('?');
                p.push_str(q);
            }
            p
        }
        Err(_) => url.to_string(),
    }
}

fn stat(c: &Crawl, key: &str) -> i64 {
    c.stats.get(key).and_then(Value::as_i64).unwrap_or(0)
}

pub fn compute(input: &InsightInput) -> Insights {
    let Some(crawl) = input.crawl else {
        return Insights::default();
    };
    if crawl.status != "completed" || crawl.analysis.is_none() || input.pages_checked <= 0 {
        return Insights::default();
    }
    Insights {
        caveats: caveats(input, crawl),
        fixes: fixes(input, crawl),
        tool_speed: tool_speed(input, crawl),
        rerun: rerun(crawl),
    }
}

fn caveats(input: &InsightInput, crawl: &Crawl) -> Vec<Note> {
    if crawl.stop_reason.is_none() {
        return vec![];
    }
    let checked = fmt_int(input.pages_checked);
    let listed = sitemap_urls(crawl).filter(|n| *n > input.pages_checked);
    let mut out = Vec::new();
    for rule in WHOLE_SITE_RULES {
        let Some(g) = current(input.groups, rule) else {
            continue;
        };
        let them = if g.observed_latest == 1 { "it" } else { "them" };
        let n = if g.observed_latest == 1 {
            "1 page looks".to_string()
        } else {
            format!("{} pages look", fmt_int(g.observed_latest))
        };
        let text = match (rule, listed) {
            ("links.orphan", Some(l)) => format!(
                "{n} as if nothing links to {them}. Real, but likely inflated: only links on the {checked} checked pages were counted, and the sitemap lists {} pages, so many of these are probably linked from pages this check did not reach. Confirm with a check of the whole site before adding links.",
                fmt_int(l)
            ),
            ("links.orphan", None) => format!(
                "{n} as if nothing links to {them}. Real, but likely inflated: only links on the {checked} checked pages were counted, so some of these may be linked from pages this check did not reach. Confirm with a check of the whole site before adding links."
            ),
            (_, Some(l)) => format!(
                "{n} deep in the site (many clicks from the home page). Real, but likely inflated: the sitemap lists {} pages, and shorter paths through pages this check did not reach are not seen.",
                fmt_int(l)
            ),
            (_, None) => format!(
                "{n} deep in the site (many clicks from the home page). Real, but likely inflated: shorter paths through pages this check did not reach are not seen."
            ),
        };
        out.push(Note {
            rule_id: g.rule_id.clone(),
            title: g.title.clone(),
            text,
        });
    }
    out
}

fn fixes(input: &InsightInput, crawl: &Crawl) -> Vec<Fix> {
    let mut out = Vec::new();
    let timing = input.coverage.map(|c| &c.timing);

    // 1. Slow server answers: the biggest cause of slow pages and of slow
    // crawling, and usually fixed by caching whole pages.
    if let Some(t) = timing.filter(|t| t.samples > 0) {
        let p50 = t.p50_ms.unwrap_or(0.0);
        let p90 = t.p90_ms.unwrap_or(0.0);
        if p50 >= SLOW_P50_MS || p90 >= SLOW_P90_MS {
            let slow = current(input.groups, "performance.slow_server_response");
            let mut text = format!(
                "A typical page took {} to arrive and the slowest tenth {} or more (measured on {} pages downloaded in full).",
                seconds(p50),
                seconds(p90),
                fmt_int(t.samples)
            );
            if let Some(g) = slow {
                text.push_str(&format!(
                    " {} took longer than 3 s.",
                    plural(g.observed_latest, "page", "pages")
                ));
            }
            text.push_str(" Serve ready-made pages from a page cache or CDN so the server does not rebuild every page for every visit; aim for well under 1 second.");
            out.push(Fix {
                title: "Cache the pages so the server answers faster".into(),
                text,
                rule_id: slow.map(|g| g.rule_id.clone()),
            });
        }
    }

    // 2. Heavy HTML: slows every visit, especially on phones.
    if let Some(t) = timing {
        let p50 = t.html_p50_bytes.unwrap_or(0.0);
        let max = t.html_max_bytes.unwrap_or(0);
        if p50 >= HEAVY_P50_BYTES || max >= HEAVY_MAX_BYTES {
            let heaviest = t
                .heaviest_url
                .as_deref()
                .map(|u| format!(" ({})", path_of(u)))
                .unwrap_or_default();
            out.push(Fix {
                title: "Cut the data each page carries".into(),
                text: format!(
                    "The typical page's HTML is {}; the largest is {}{heaviest}. Large HTML usually comes from data embedded in the page (page-builder or app data, inline images or styles). Load only what the page shows, starting with the largest pages.",
                    kb(p50),
                    kb(f64::from(max))
                ),
                rule_id: None,
            });
        }
    }

    // 3. Images without reserved space make the page jump while loading.
    if let Some(g) = current(input.groups, "images.missing_dimensions") {
        out.push(Fix {
            title: "Give images a width and height".into(),
            text: format!(
                "Images on {} of the {} checked pages have no width and height, so the layout jumps as they load (a Core Web Vitals problem). Add width and height, or a CSS aspect ratio, to each image.",
                fmt_int(g.observed_latest),
                fmt_int(input.pages_checked)
            ),
            rule_id: Some(g.rule_id.clone()),
        });
    }

    // 4. Duplicate titles between language versions of the same page.
    if let Some(g) = current(input.groups, "title.duplicate") {
        let languages = g
            .example_evidence
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e.pointer("/evidence/hreflang").and_then(Value::as_array))
            .any(|h| h.len() > 1);
        if languages {
            out.push(Fix {
                title: "Give each language version its own title".into(),
                text: format!(
                    "{} share a title with another page, mostly translations of the same page that kept the original title. Translate the title (and description) with the page, so each language can be found in its own searches.",
                    plural(g.observed_latest, "page", "pages")
                ),
                rule_id: Some(g.rule_id.clone()),
            });
        }
    }

    // 5. The server turned the crawler away: it may do the same to search
    // engines.
    let throttled = stat(crawl, "throttled_responses");
    let limited = current(input.groups, "http.rate_limited")
        .or_else(|| current(input.groups, "http.rate_limit_recovered"));
    if throttled > 0 || limited.is_some() {
        let n = if throttled > 0 {
            throttled
        } else {
            limited.map_or(0, |g| g.observed_latest)
        };
        out.push(Fix {
            title: "Loosen the rate limit for search engine crawlers".into(),
            text: format!(
                "The server answered \"too many requests\" {} during this check, although it fetched at most a few pages at a time. Search engines may be slowed the same way; allow verified search engine crawlers a higher rate.",
                plural(n, "time", "times")
            ),
            rule_id: limited.map(|g| g.rule_id.clone()),
        });
    }
    out
}

fn tool_speed(input: &InsightInput, crawl: &Crawl) -> Option<String> {
    let seconds_taken = crawl
        .started_at
        .zip(crawl.finished_at)
        .map(|(s, f)| (f - s).num_seconds())?;
    let mut text = format!(
        "This check took {} for {}.",
        duration(seconds_taken),
        plural(input.pages_checked, "page", "pages")
    );
    let unchanged = i64::from(crawl.pages_not_modified);
    if unchanged > 0 {
        text.push_str(&format!(
            " {} had not changed since the last check, so the server only confirmed that (no full download).",
            plural(unchanged, "page", "pages")
        ));
    }
    if let Some(t) = input.coverage.map(|c| &c.timing).filter(|t| t.samples > 0) {
        text.push_str(&format!(
            " Response times come from the {} downloaded in full.",
            plural(t.samples, "page", "pages")
        ));
    }
    let throttled = stat(crawl, "throttled_responses");
    if throttled > 0 {
        text.push_str(" Most of the waiting was the website's own slowness and its rate limit, not the checker.");
    }
    Some(text)
}

fn rerun(crawl: &Crawl) -> Option<Rerun> {
    if crawl.stop_reason.as_deref() != Some("page_budget") {
        return None;
    }
    let limit = max_pages(crawl);
    let listed = sitemap_urls(crawl);
    let crawled = i64::from(crawl.pages_crawled);
    let base = listed.unwrap_or(0).max(limit.unwrap_or(crawled) * 2);
    // Room for pages the sitemap leaves out, rounded up to a round number.
    let wanted = (base + base / 4).max(MIN_RERUN_PAGES);
    let suggested = ((wanted + 499) / 500) * 500;
    let mut text = match limit {
        Some(l) => format!("This check stopped at its {}-page limit", fmt_int(l)),
        None => "This check stopped at its page limit".to_string(),
    };
    match listed.filter(|n| *n > crawled) {
        Some(n) => text.push_str(&format!(
            ", but the sitemap lists {} pages: about {} were not checked.",
            fmt_int(n),
            fmt_int(n - crawled)
        )),
        None => text.push_str(", so some pages were not checked."),
    }
    text.push_str(&format!(
        " Check again with a page limit of at least {} to cover the whole site and confirm the counts marked as inflated.",
        fmt_int(suggested)
    ));
    Some(Rerun {
        text,
        current_limit: limit,
        sitemap_urls: listed,
        suggested_max_pages: suggested,
    })
}

fn plural(n: i64, one: &str, many: &str) -> String {
    format!("{} {}", fmt_int(n), if n == 1 { one } else { many })
}

fn duration(s: i64) -> String {
    match s {
        s if s < 60 => format!("{s} seconds"),
        s if s < 3600 => {
            let (m, r) = (s / 60, s % 60);
            if r == 0 {
                format!("{m} min")
            } else {
                format!("{m} min {r} s")
            }
        }
        s => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}
