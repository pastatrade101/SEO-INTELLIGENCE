//! Inputs and outputs of the audit. The crawler builds a [`Dataset`] from
//! the database; the audit is a pure function of it.

use std::collections::HashMap;

use seo_crawler::html::PageData;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Clone, Debug, Default)]
pub struct Hop {
    pub url: String,
    pub status: u16,
}

/// One request made for a URL during the crawl.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Observation {
    /// RFC 3339 time the request started (UTC).
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub status: Option<u16>,
    /// Error class when no HTTP answer came back (timeout, connect, dns…).
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub ms: Option<u64>,
    /// A request/trace id header from the server, e.g. `cf-ray: 8a…`.
    #[serde(default)]
    pub request_id: Option<String>,
    #[serde(default)]
    pub retry_after_s: Option<u64>,
}

impl Observation {
    /// An answer that counts as a failure for availability purposes.
    pub fn failed(&self) -> bool {
        match self.status {
            Some(s) => s >= 400,
            None => self.error.is_some(),
        }
    }
}

/// The end-of-crawl sequential recheck of a page that failed during the
/// crawl: one request, made after every page was fetched, with at least the
/// crawl's page spacing (and any `Retry-After`) since the request before it.
/// It shows only what that one later request returned; it does not show why
/// the crawl's requests failed.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Recheck {
    /// RFC 3339 time the request started (UTC).
    #[serde(default)]
    pub at: Option<String>,
    #[serde(default)]
    pub status: Option<u16>,
    /// Error class when no HTTP answer came back (timeout, connect, dns…).
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub ms: Option<u64>,
    /// Time waited since the previous request to the site, ms.
    #[serde(default)]
    pub gap_ms: Option<u64>,
}

impl Recheck {
    /// The later request got a normal answer (2xx, or 3xx when redirects
    /// were not followed to the end).
    pub fn succeeded(&self) -> bool {
        matches!(self.status, Some(s) if s < 400)
    }

    /// Short description of the exact result, for titles and evidence.
    pub fn result_text(&self) -> String {
        match (self.status, self.error.as_deref()) {
            (Some(s), _) => format!("HTTP {s}"),
            (None, Some(e)) => format!("no answer ({e})"),
            _ => "no result recorded".into(),
        }
    }
}

/// How often an error was seen within one crawl. Whether it persists
/// across crawls is a separate question answered from the findings history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Persistence {
    /// One request, one failure (retries disabled or not attempted).
    ObservedOnce,
    /// Every attempt failed (2 or more attempts).
    Reproduced,
    /// Failed at least once, then succeeded on a retry.
    Intermittent,
    /// No failing attempt recorded.
    NotSeen,
}

impl Persistence {
    pub fn key(self) -> &'static str {
        match self {
            Persistence::ObservedOnce => "observed_once",
            Persistence::Reproduced => "reproduced",
            Persistence::Intermittent => "intermittent",
            Persistence::NotSeen => "not_seen",
        }
    }
    pub fn label(self, attempts: usize) -> String {
        match self {
            Persistence::ObservedOnce => "Observed once in this crawl (not retried)".into(),
            Persistence::Reproduced => {
                format!("Reproduced: all {attempts} attempts in this crawl failed")
            }
            Persistence::Intermittent => {
                "Intermittent: failed, then worked on a retry in this crawl".into()
            }
            Persistence::NotSeen => "No failure observed".into(),
        }
    }
}

/// Fields of the previous snapshot that changed in this crawl.
#[derive(Clone, Debug, Default)]
pub struct PreviousState {
    pub status: Option<u16>,
    pub noindex: bool,
    pub canonical: Option<String>,
    pub title: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct PageInput {
    pub page_id: Uuid,
    pub crawl_page_id: Uuid,
    pub url: String,
    /// `done`, `failed`, `skipped` (or `queued` when the crawl stopped early).
    pub state: String,
    pub skip_reason: Option<String>,
    pub depth: u32,
    pub in_sitemap: bool,
    pub status: Option<u16>,
    pub error_kind: Option<String>,
    pub final_url: Option<String>,
    pub redirects: Vec<Hop>,
    pub content_type: Option<String>,
    /// Lowercase header names.
    pub headers: HashMap<String, String>,
    pub x_robots_tag: Option<String>,
    /// Parsed HTML (only for successful HTML responses).
    pub html: Option<PageData>,
    /// Optional isolated-browser DOM. Raw HTML remains the indexing basis.
    pub rendered_html: Option<PageData>,
    /// Limits and request coverage of the browser comparison.
    pub render_info: Option<Value>,
    /// Canonical resolved to an absolute, normalised URL.
    pub canonical_abs: Option<String>,
    pub content_hash: Option<String>,
    pub simhash: Option<u64>,
    /// Present when the page changed since the previous crawl.
    pub previous: Option<PreviousState>,
    /// Sitemap file that listed the URL.
    pub sitemap_url: Option<String>,
    /// Requests made for the URL in this crawl, oldest first.
    pub observations: Vec<Observation>,
    /// One later request made after the page phase, one page at a time, for
    /// a page that failed during the crawl (see [`Recheck`]). Kept apart from
    /// `observations`: it never changes the crawl's own result.
    pub recheck: Option<Recheck>,
    /// When the URL was last fetched in this crawl (RFC 3339, UTC).
    pub fetched_at: Option<String>,
    /// Server response time of the final fetch, when measured.
    pub response_ms: Option<u32>,
}

impl PageInput {
    pub fn is_html_ok(&self) -> bool {
        self.state == "done" && self.status == Some(200) && self.html.is_some()
    }

    pub fn noindex(&self) -> bool {
        let header = self
            .x_robots_tag
            .as_deref()
            .map(|h| {
                let h = h.to_ascii_lowercase();
                h.contains("noindex") || h.split(',').any(|d| d.trim() == "none")
            })
            .unwrap_or(false);
        header || self.html.as_ref().map(PageData::noindex).unwrap_or(false)
    }

    /// The canonical points somewhere else.
    pub fn canonicalised_away(&self) -> bool {
        match &self.canonical_abs {
            Some(c) => c != &self.url && Some(c) != self.final_url.as_ref(),
            None => false,
        }
    }

    /// 200 HTML, not noindex, not canonicalised to another URL.
    pub fn indexable(&self) -> bool {
        self.is_html_ok() && !self.noindex() && !self.canonicalised_away()
    }

    /// Whether a failure was seen once, reproduced or recovered in this crawl.
    pub fn persistence(&self) -> Persistence {
        let failed = self.observations.iter().filter(|o| o.failed()).count();
        let last_failed = self.observations.last().map(Observation::failed);
        match (failed, last_failed) {
            (0, _) if self.observations.is_empty() => {
                // No observations stored (older crawls): judge from the status.
                if self.status.map(|s| s >= 400).unwrap_or(false)
                    || (self.status.is_none() && self.error_kind.is_some())
                {
                    Persistence::ObservedOnce
                } else {
                    Persistence::NotSeen
                }
            }
            (0, _) => Persistence::NotSeen,
            (_, Some(false)) => Persistence::Intermittent,
            (1, _) => Persistence::ObservedOnce,
            _ => Persistence::Reproduced,
        }
    }

    /// The page HTML looks like a JavaScript shell (see
    /// [`PageData::js_dependent`]).
    pub fn js_dependent(&self) -> bool {
        self.html
            .as_ref()
            .map(PageData::js_dependent)
            .unwrap_or(false)
    }
}

#[derive(Clone, Debug)]
pub struct LinkInput {
    pub from: Uuid,
    pub to_url: String,
    pub to_page: Option<Uuid>,
    /// `link` or `image`.
    pub kind: String,
    pub internal: bool,
    pub nofollow: bool,
    pub anchor: Option<String>,
}

#[derive(Clone, Debug)]
pub struct ResourceInput {
    pub url: String,
    /// `image` or `external_link`.
    pub kind: String,
    pub internal: bool,
    pub checked: bool,
    pub status: Option<u16>,
    pub error_kind: Option<String>,
}

#[derive(Clone, Debug, Default)]
pub struct SitemapStatus {
    pub url: String,
    pub ok: bool,
    pub error: Option<String>,
    pub urls: u32,
}

#[derive(Clone, Debug, Default)]
pub struct SiteInput {
    pub start_url: String,
    /// `fetched`, `missing` (4xx) or `unavailable` (5xx / network).
    pub robots_status: String,
    pub robots_blocks_start: bool,
    pub sitemaps: Vec<SitemapStatus>,
    /// Result of requesting the `http://` form of the start URL:
    /// Some(true) when it redirects to https.
    pub http_redirects_to_https: Option<bool>,
    /// Query parameter name → number of URLs where it was dropped.
    pub dropped_params: HashMap<String, u64>,
    pub trap_skips: u64,
    /// The crawl visited every discovered URL (no budget/stop cut-off).
    pub complete: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Dataset {
    pub site: SiteInput,
    pub pages: Vec<PageInput>,
    pub links: Vec<LinkInput>,
    pub resources: Vec<ResourceInput>,
}

/// One detected issue.
#[derive(Clone, Debug, Serialize)]
pub struct Issue {
    pub rule_id: &'static str,
    /// Identity within the rule (URL, or a site-level key).
    pub fingerprint: String,
    pub page_id: Option<Uuid>,
    pub url: Option<String>,
    pub category: &'static str,
    pub severity: &'static str,
    pub confidence: f32,
    pub classification: &'static str,
    pub title: String,
    pub evidence: Value,
    pub recommendation: &'static str,
    pub effort: &'static str,
    pub impact: &'static str,
}

#[derive(Clone, Debug, Serialize)]
pub struct GraphMetrics {
    pub crawl_page_id: Uuid,
    pub page_id: Uuid,
    pub inlinks: u32,
    pub pagerank: f64,
}

#[derive(Clone, Debug, Serialize)]
pub struct Opportunity {
    pub source_page_id: Uuid,
    pub target_page_id: Uuid,
    pub source_url: String,
    pub target_url: String,
    pub anchor_text: String,
    pub context: String,
    pub score: f32,
    pub reason: Value,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct AuditResult {
    pub issues: Vec<Issue>,
    pub graph: Vec<GraphMetrics>,
    pub opportunities: Vec<Opportunity>,
    pub summary: Value,
}
