//! AI Answer Readiness: a separate, additive analysis of one crawl. Phase 1
//! (this module) covers access, raw-HTML content, the empty-page guard,
//! structured-data validity, About and Contact links, indexing signals and
//! llms.txt; phase 2 ([`crate::answer_content`]) reads page facts: questions,
//! business and author details, dates, structured-data contents, tour facts,
//! sources and languages.
//!
//! It checks whether the website has a strong foundation for being
//! understood and referenced by answer engines. It cannot guarantee AI
//! citations or search visibility, and it has no score.
//!
//! It reuses what the crawl already stored (pages, links, the saved
//! robots.txt text, structured-data types, render samples) and the findings
//! of the same crawl. It never adds, changes or removes findings, and the
//! SEO health score never reads it.
//!
//! Every check has a status ([`Status`]: passed, needs review, not checked,
//! not applicable), a confidence ([`Confidence`]: observed or heuristic),
//! evidence, a suggested action, the time of the observation, the method
//! (robots.txt rules, raw HTML, raw HTML plus a rendered sample, existing
//! findings) and the pages the crawl could not read, which the check does not
//! cover (`not_rechecked`).
//!
//! Robots.txt results state only what the saved file allows or blocks for a
//! user-agent name and a URL. They never say that a service visited, used or
//! cited the site.

use std::collections::{BTreeMap, HashMap, HashSet};

use seo_crawler::robots::{GroupMatch, Robots, RobotsPolicy};
use serde::Serialize;
use serde_json::{json, Value};
use url::Url;
use uuid::Uuid;

use crate::model::{Dataset, Issue, PageInput};
use crate::placeholder;
use crate::rules::rule_name;

/// Version of the stored JSON. Bump when a field changes meaning.
pub const VERSION: u32 = 2;
pub const NAME: &str = "AI Answer Readiness";
pub const EXPLANATION: &str = "This analysis checks whether your website has a strong foundation for being understood and referenced by answer engines. It cannot guarantee AI citations or search visibility.";
/// Fewest words of visible text in the raw HTML for a page to count as
/// readable without JavaScript.
pub const RAW_MIN_WORDS: u32 = 50;
/// URLs evaluated against robots.txt per user agent at most.
const MAX_ROBOTS_URLS: usize = 20_000;
/// Example URLs kept per list.
pub(crate) const EXAMPLES: usize = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Passed,
    NeedsReview,
    NotChecked,
    NotApplicable,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    /// Read directly from what the crawl stored.
    Observed,
    /// An inference from patterns; it can be wrong.
    Heuristic,
}

/// What a user agent is for, as its operator documents it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentKind {
    /// A search engine crawler.
    SearchEngine,
    /// Crawls to show and link pages in an AI search or answer product.
    AiSearch,
    /// Fetches a page when a person asks an assistant for it.
    UserFetch,
    /// Collects content that may be used to train AI models.
    Training,
    /// Not a crawler: a robots.txt token that controls how content another
    /// crawler collected may be used for AI.
    AiUseControl,
    /// Not in the built-in list.
    Unknown,
}

impl AgentKind {
    /// Search/retrieval access is kept apart from training-related controls.
    pub fn group(self) -> &'static str {
        match self {
            AgentKind::SearchEngine | AgentKind::AiSearch | AgentKind::UserFetch => {
                "search_retrieval"
            }
            AgentKind::Training | AgentKind::AiUseControl => "training_control",
            AgentKind::Unknown => "other",
        }
    }
}

/// One user agent of the built-in list.
pub struct Agent {
    pub token: &'static str,
    pub operator: &'static str,
    pub kind: AgentKind,
    pub description: &'static str,
    pub docs: Option<&'static str>,
}

const OPENAI: &str = "https://platform.openai.com/docs/bots";
const ANTHROPIC: &str = "https://support.anthropic.com/en/articles/8896518-does-anthropic-crawl-data-from-the-web-and-how-can-site-owners-block-the-crawler";
const PERPLEXITY: &str = "https://docs.perplexity.ai/guides/bots";
const GOOGLE: &str =
    "https://developers.google.com/search/docs/crawling-indexing/google-common-crawlers";

/// The user agents evaluated when the website configures none. Descriptions
/// summarise each operator's public documentation (December 2026); they can
/// change, so each links its source where one exists.
pub const AGENTS: &[Agent] = &[
    Agent { token: "Googlebot", operator: "Google", kind: AgentKind::SearchEngine,
        description: "Google Search's crawler. Google's AI features in Search (AI Overviews, AI Mode) use pages crawled by Googlebot; blocking it also removes pages from Google Search.",
        docs: Some(GOOGLE) },
    Agent { token: "Bingbot", operator: "Microsoft", kind: AgentKind::SearchEngine,
        description: "Bing's search crawler. Microsoft Copilot answers draw on Bing search results.",
        docs: Some("https://www.bing.com/webmasters/help/which-crawlers-does-bing-use-8c184ec0") },
    Agent { token: "Applebot", operator: "Apple", kind: AgentKind::SearchEngine,
        description: "Apple's crawler for Siri and Spotlight suggestions and other Apple search features.",
        docs: Some("https://support.apple.com/en-us/119829") },
    Agent { token: "DuckDuckBot", operator: "DuckDuckGo", kind: AgentKind::SearchEngine,
        description: "DuckDuckGo's search crawler.",
        docs: Some("https://duckduckgo.com/duckduckgo-help-pages/results/duckduckbot") },
    Agent { token: "OAI-SearchBot", operator: "OpenAI", kind: AgentKind::AiSearch,
        description: "Used to show and link websites in ChatGPT's search features. OpenAI says it is not used to train its models.",
        docs: Some(OPENAI) },
    Agent { token: "Claude-SearchBot", operator: "Anthropic", kind: AgentKind::AiSearch,
        description: "Indexes pages to improve search results for Claude users.",
        docs: Some(ANTHROPIC) },
    Agent { token: "PerplexityBot", operator: "Perplexity", kind: AgentKind::AiSearch,
        description: "Indexes pages to show and link them in Perplexity's answers. Perplexity says it is not used to train AI foundation models.",
        docs: Some(PERPLEXITY) },
    Agent { token: "DuckAssistBot", operator: "DuckDuckGo", kind: AgentKind::AiSearch,
        description: "Fetches pages for DuckDuckGo's AI-assisted answers.",
        docs: Some("https://duckduckgo.com/duckduckgo-help-pages/results/duckassistbot") },
    Agent { token: "ChatGPT-User", operator: "OpenAI", kind: AgentKind::UserFetch,
        description: "Fetches a page when a ChatGPT user or a custom GPT asks for it (user-initiated, not automatic crawling).",
        docs: Some(OPENAI) },
    Agent { token: "Claude-User", operator: "Anthropic", kind: AgentKind::UserFetch,
        description: "Fetches a page when a Claude user asks a question that needs it (user-initiated).",
        docs: Some(ANTHROPIC) },
    Agent { token: "Perplexity-User", operator: "Perplexity", kind: AgentKind::UserFetch,
        description: "Fetches a page when a Perplexity user asks a question that needs it (user-initiated).",
        docs: Some(PERPLEXITY) },
    Agent { token: "GPTBot", operator: "OpenAI", kind: AgentKind::Training,
        description: "Collects content that may be used to train OpenAI's generative AI models.",
        docs: Some(OPENAI) },
    Agent { token: "ClaudeBot", operator: "Anthropic", kind: AgentKind::Training,
        description: "Collects web content that may contribute to training Anthropic's AI models.",
        docs: Some(ANTHROPIC) },
    Agent { token: "anthropic-ai", operator: "Anthropic", kind: AgentKind::Training,
        description: "An older Anthropic token still found in many robots.txt files. Anthropic's current documentation names ClaudeBot, Claude-User and Claude-SearchBot.",
        docs: Some(ANTHROPIC) },
    Agent { token: "Google-Extended", operator: "Google", kind: AgentKind::AiUseControl,
        description: "Not a separate crawler: a robots.txt token that controls whether content Google crawls may be used to train Gemini models and to ground Gemini answers. It does not affect Google Search, including AI Overviews.",
        docs: Some(GOOGLE) },
    Agent { token: "Applebot-Extended", operator: "Apple", kind: AgentKind::AiUseControl,
        description: "Not a separate crawler: a robots.txt token that controls whether content crawled by Applebot may be used to train Apple's AI models.",
        docs: Some("https://support.apple.com/en-us/119829") },
    Agent { token: "CCBot", operator: "Common Crawl", kind: AgentKind::Training,
        description: "Builds the open Common Crawl web archive, which many organisations use to train AI models.",
        docs: Some("https://commoncrawl.org/ccbot") },
    Agent { token: "Amazonbot", operator: "Amazon", kind: AgentKind::Training,
        description: "Amazon's crawler. Amazon says the data improves its services and may be used to train its AI models.",
        docs: Some("https://developer.amazon.com/amazonbot") },
    Agent { token: "meta-externalagent", operator: "Meta", kind: AgentKind::Training,
        description: "Meta's crawler for uses such as training AI models or improving products by indexing content directly.",
        docs: Some("https://developers.facebook.com/docs/sharing/webmasters/web-crawlers") },
    Agent { token: "Bytespider", operator: "ByteDance", kind: AgentKind::Training,
        description: "ByteDance's crawler, generally associated with collecting data for its AI models. ByteDance publishes little documentation about it.",
        docs: None },
];

/// Note shown with every user-initiated fetcher.
pub const USER_FETCH_NOTE: &str = "User-initiated fetchers act for a person. Operators document whether robots.txt applies to these requests, and some say it may not.";

/// What the crawl stored about its robots.txt request.
#[derive(Clone, Debug, Default)]
pub struct RobotsInput<'a> {
    /// `fetched`, `missing` (4xx), `unavailable` (5xx or no answer), or
    /// None when the crawl did not record it.
    pub status: Option<&'a str>,
    /// The saved body; None for crawls made before it was saved.
    pub body: Option<&'a str>,
    pub url: Option<&'a str>,
    pub fetched_at: Option<&'a str>,
}

/// Facts about the crawl itself.
#[derive(Clone, Debug, Default)]
pub struct CrawlFacts<'a> {
    pub crawl_id: Option<Uuid>,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub stop_reason: Option<&'a str>,
    pub stats: Option<&'a Value>,
    pub max_pages: Option<u64>,
}

/// Inputs of [`analyse`].
pub struct Input<'a> {
    pub ds: &'a Dataset,
    /// Findings of the same crawl, to link to instead of repeating them.
    pub issues: &'a [Issue],
    pub robots: RobotsInput<'a>,
    pub crawl: CrawlFacts<'a>,
    /// Product tokens to evaluate; empty uses [`AGENTS`].
    pub agents: &'a [String],
    /// RFC 3339 time of this analysis.
    pub now: &'a str,
}

#[derive(Clone, Debug, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub title: &'static str,
    pub status: Status,
    pub confidence: Confidence,
    pub summary: String,
    pub evidence: Value,
    pub suggested_action: String,
    /// When what the check reads was observed (RFC 3339).
    pub observed_at: Option<String>,
    /// `robots_txt_rules`, `raw_html`, `raw_html_and_rendered_sample`,
    /// `internal_links` or `existing_findings`.
    pub method: &'static str,
    /// Pages this check needed that the crawl could not read (an error, no
    /// answer, or not fetched). The check does not cover them: their current
    /// state is unknown. A later sequential recheck, when one was made, is
    /// reported with the page's own SEO finding; it stores no page content.
    pub not_rechecked: u64,
    /// Existing findings of this crawl to look at instead (rule, name, count).
    pub related_findings: Vec<Value>,
}

/// Counts of checks by status.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Counts {
    pub passed: u32,
    pub needs_review: u32,
    pub not_checked: u32,
    pub not_applicable: u32,
}

/// Runs every phase 1 and phase 2 check. Pure: no I/O.
pub fn analyse(input: &Input<'_>) -> Value {
    let ds = input.ds;
    let readable: Vec<&PageInput> = ds.pages.iter().filter(|p| p.is_html_ok()).collect();
    let not_readable: Vec<&PageInput> = ds
        .pages
        .iter()
        // Fetched, but no readable HTML (an error, a failure, not HTML).
        // URLs never fetched (queued, skipped) are counted on their own.
        .filter(|p| {
            !p.is_html_ok() && p.state != "skipped" && p.state != "queued" && !p.redirects_only()
        })
        .collect();
    let placeholders = placeholder::detect(ds);
    let finding_counts = finding_counts(input.issues);
    let rendered_pages = readable
        .iter()
        .filter(|p| p.rendered_html.is_some())
        .count();
    let crawl_time = input
        .crawl
        .finished_at
        .clone()
        .or_else(|| input.crawl.started_at.clone());

    let (agents, robots_checks) = robots_checks(input, &finding_counts);
    let mut checks = robots_checks;
    checks.push(raw_html_check(
        &readable,
        &not_readable,
        &placeholders,
        rendered_pages,
        crawl_time.clone(),
        &finding_counts,
    ));
    checks.push(placeholder_check(
        &placeholders,
        ds,
        not_readable.len() as u64,
        crawl_time.clone(),
        &finding_counts,
    ));
    checks.push(structured_data_check(
        &readable,
        &placeholders,
        ds,
        not_readable.len() as u64,
        crawl_time.clone(),
        &finding_counts,
    ));
    checks.push(about_contact_check(
        ds,
        &placeholders,
        crawl_complete(input),
        not_readable.len() as u64,
        crawl_time.clone(),
    ));
    checks.push(indexing_signals_check(
        &finding_counts,
        not_readable.len() as u64,
        crawl_time.clone(),
    ));
    checks.push(llms_txt_check(ds, crawl_time.clone()));
    let crawl_date = crawl_time
        .as_deref()
        .and_then(crate::answer_content::parse_date);
    checks.extend(crate::answer_content::checks(&crate::answer_content::Ctx {
        ds,
        readable: &readable,
        placeholders: &placeholders,
        not_readable: not_readable.len() as u64,
        observed_at: crawl_time.clone(),
        crawl_date,
        finding_counts: &finding_counts,
        crawl_complete: crawl_complete(input),
    }));

    let mut counts = Counts::default();
    for c in &checks {
        match c.status {
            Status::Passed => counts.passed += 1,
            Status::NeedsReview => counts.needs_review += 1,
            Status::NotChecked => counts.not_checked += 1,
            Status::NotApplicable => counts.not_applicable += 1,
        }
    }
    json!({
        "version": VERSION,
        "name": NAME,
        "explanation": EXPLANATION,
        "computed_at": input.now,
        "scored": false,
        "crawl": crawl_block(input, readable.len(), &not_readable, rendered_pages),
        "counts": counts,
        "checks": checks,
        "agents": agents,
        "limitations": limitations(input, rendered_pages),
    })
}

impl PageInput {
    /// A redirect: the destination is checked as its own URL.
    fn redirects_only(&self) -> bool {
        !self.redirects.is_empty()
    }
}

fn crawl_complete(input: &Input<'_>) -> bool {
    input.ds.site.complete && input.crawl.stop_reason.is_none()
}

fn finding_counts(issues: &[Issue]) -> BTreeMap<&'static str, u64> {
    let mut m = BTreeMap::new();
    for i in issues {
        *m.entry(i.rule_id).or_default() += 1;
    }
    m
}

/// `[{rule, name, count}]` for the rules that have findings in this crawl.
pub(crate) fn related(
    counts: &BTreeMap<&'static str, u64>,
    wanted: impl Fn(&str) -> bool,
) -> Vec<Value> {
    counts
        .iter()
        .filter(|(r, _)| wanted(r))
        .map(|(r, n)| json!({"rule": r, "name": rule_name(r).unwrap_or(r), "count": n}))
        .collect()
}

fn stat<'a>(input: &'a Input<'_>, key: &str) -> Option<&'a Value> {
    input.crawl.stats.and_then(|s| s.get(key))
}

fn crawl_block(
    input: &Input<'_>,
    readable: usize,
    not_readable: &[&PageInput],
    rendered: usize,
) -> Value {
    let ds = input.ds;
    let queued = ds.pages.iter().filter(|p| p.state == "queued").count();
    let skipped = ds.pages.iter().filter(|p| p.state == "skipped").count();
    let complete = crawl_complete(input);
    let render_attempted = stat(input, "render_attempted").and_then(Value::as_u64);
    json!({
        "id": input.crawl.crawl_id,
        "started_at": input.crawl.started_at,
        "finished_at": input.crawl.finished_at,
        "complete": complete,
        "stop_reason": input.crawl.stop_reason,
        "max_pages": input.crawl.max_pages,
        "urls_known": ds.pages.len(),
        "pages_readable": readable,
        "pages_not_readable": not_readable.len(),
        "not_readable_examples": not_readable.iter().take(EXAMPLES).map(|p| json!({
            "url": p.url, "status": p.status, "error": p.error_kind, "checked_at": p.fetched_at,
        })).collect::<Vec<_>>(),
        "urls_skipped": skipped,
        "urls_not_fetched": queued,
        "completeness_note": if complete {
            "The crawl visited every URL it found within its limits.".to_string()
        } else {
            format!(
                "The crawl was partial ({}): pages it did not reach were not checked, so a missing item may exist elsewhere on the site.",
                input.crawl.stop_reason.unwrap_or("not every URL was visited")
            )
        },
        "rendering": {
            "performed": rendered > 0,
            "pages_rendered": rendered,
            "render_attempted": render_attempted,
            "limit": stat(input, "render_page_limit"),
            "note": if rendered > 0 {
                format!("JavaScript was rendered for {rendered} page(s) in an isolated browser; every other page was read as raw HTML only.")
            } else {
                "No page was rendered in this crawl: every check reads the raw HTML as served, without running JavaScript.".to_string()
            },
        },
        "recheck": stat(input, "recheck").map(|r| json!({
            "sampled": r.get("sampled"), "succeeded": r.get("succeeded"),
            "still_failing": r.get("still_failing"), "finished_at": r.get("finished_at"),
        })),
        "robots": {
            "status": input.robots.status,
            "url": input.robots.url,
            "fetched_at": input.robots.fetched_at,
            "text_saved": input.robots.body.is_some(),
        },
    })
}

// ------------------------------------------------------------ robots.txt

/// A user agent to evaluate: from the built-in list, or configured.
struct Target {
    token: String,
    operator: Option<&'static str>,
    kind: AgentKind,
    description: Option<&'static str>,
    docs: Option<&'static str>,
}

fn targets(configured: &[String]) -> Vec<Target> {
    let known = |t: &str| AGENTS.iter().find(|a| a.token.eq_ignore_ascii_case(t));
    let from = |a: &Agent| Target {
        token: a.token.to_string(),
        operator: Some(a.operator),
        kind: a.kind,
        description: Some(a.description),
        docs: a.docs,
    };
    if configured.is_empty() {
        return AGENTS.iter().map(from).collect();
    }
    let mut seen = HashSet::new();
    configured
        .iter()
        .filter(|t| seen.insert(t.to_ascii_lowercase()))
        .map(|t| match known(t) {
            Some(a) => from(a),
            None => Target {
                token: t.clone(),
                operator: None,
                kind: AgentKind::Unknown,
                description: None,
                docs: None,
            },
        })
        .collect()
}

fn path_of(url: &str) -> Option<String> {
    Url::parse(url)
        .ok()
        .map(|u| seo_crawler::urls::robots_path(&u))
}

/// Evaluates every target against the saved robots.txt, then builds the two
/// robots checks (search/retrieval access, training-related controls).
fn robots_checks(
    input: &Input<'_>,
    counts: &BTreeMap<&'static str, u64>,
) -> (Vec<Value>, Vec<Check>) {
    let targets = targets(input.agents);
    let robots_rel = related(counts, |r| r.starts_with("robots."));
    let observed_at = input.robots.fetched_at.map(str::to_string);
    let start = input.ds.site.start_url.as_str();
    let start_path = path_of(start).unwrap_or_else(|| "/".into());
    // URLs known to the crawl (fetched, failed, skipped or queued): a rule
    // can be evaluated for a path without fetching it.
    let mut urls: Vec<&str> = Vec::new();
    let mut seen = HashSet::new();
    for p in &input.ds.pages {
        if seen.insert(p.url.as_str()) {
            urls.push(p.url.as_str());
        }
        if urls.len() >= MAX_ROBOTS_URLS {
            break;
        }
    }
    let paths: Vec<(&str, String)> = urls
        .iter()
        .filter_map(|u| path_of(u).map(|p| (*u, p)))
        .collect();

    // Which policy applies, or why none can be evaluated.
    enum Source {
        Rules(Robots),
        AllowAll,
        Unavailable,
        NotSaved,
    }
    let source = match (input.robots.status, input.robots.body) {
        (Some("fetched"), Some(body)) => Source::Rules(Robots::parse(body)),
        (Some("fetched"), None) | (None, _) => Source::NotSaved,
        (Some("missing"), _) => Source::AllowAll,
        _ => Source::Unavailable,
    };

    let mut agents_out: Vec<Value> = Vec::new();
    // (token, group, start allowed, pages blocked)
    let mut results: Vec<(String, &'static str, Option<bool>, usize)> = Vec::new();
    for t in &targets {
        let mut out = json!({
            "token": t.token,
            "operator": t.operator,
            "kind": t.kind,
            "group": t.kind.group(),
            "description": t.description,
            "docs": t.docs,
        });
        if t.kind == AgentKind::UserFetch {
            out["note"] = json!(USER_FETCH_NOTE);
        }
        let robots = match &source {
            Source::Rules(r) => {
                let (policy, how): (RobotsPolicy, GroupMatch) = r.policy_for_agent(&t.token);
                let (start_ok, start_rule) = policy.decision(&start_path);
                let mut blocked: Vec<Value> = Vec::new();
                let mut n_blocked = 0usize;
                for (u, p) in &paths {
                    let (ok, rule) = policy.decision(p);
                    if !ok {
                        n_blocked += 1;
                        if blocked.len() < EXAMPLES {
                            blocked.push(json!({"url": u, "rule": rule}));
                        }
                    }
                }
                let status = if !start_ok && n_blocked >= paths.len() {
                    "blocked"
                } else if !start_ok || n_blocked > 0 {
                    "partly_blocked"
                } else {
                    "allowed"
                };
                results.push((t.token.clone(), t.kind.group(), Some(start_ok), n_blocked));
                json!({
                    "status": status,
                    "group_match": how.key(),
                    "start_url": {"url": start, "allowed": start_ok, "rule": start_rule},
                    "urls_checked": paths.len(),
                    "urls_blocked": n_blocked,
                    "blocked_examples": blocked,
                    "statement": statement(&t.token, status, how, start_ok, start_rule.as_deref(), n_blocked, paths.len()),
                })
            }
            Source::AllowAll => {
                results.push((t.token.clone(), t.kind.group(), Some(true), 0));
                json!({
                    "status": "allowed",
                    "group_match": "no_robots_txt",
                    "start_url": {"url": start, "allowed": true, "rule": Value::Null},
                    "urls_checked": paths.len(),
                    "urls_blocked": 0,
                    "blocked_examples": [],
                    "statement": format!("No robots.txt (it answered 4xx), so no rule restricts {}.", t.token),
                })
            }
            Source::Unavailable => {
                results.push((t.token.clone(), t.kind.group(), None, 0));
                json!({
                    "status": "not_checked",
                    "statement": "robots.txt answered with a server error or not at all. Under RFC 9309 crawlers treat that as \"do not crawl\" until it answers again.",
                })
            }
            Source::NotSaved => {
                results.push((t.token.clone(), t.kind.group(), None, 0));
                json!({
                    "status": "not_checked",
                    "statement": "The robots.txt text was not saved for this crawl (crawls before this analysis existed). Run a new check.",
                })
            }
        };
        out["robots"] = robots;
        agents_out.push(out);
    }

    let method = "robots_txt_rules";
    let base_evidence = json!({
        "robots_status": input.robots.status,
        "robots_url": input.robots.url,
        "urls_checked": paths.len(),
        "matching": "RFC 9309: the groups whose user-agent token equals the agent's product token (case-insensitive, version ignored) apply together; otherwise the * group. The longest matching rule wins; Allow wins a tie.",
    });
    let mut checks = Vec::new();

    // Search and retrieval access.
    let search: Vec<&(String, &'static str, Option<bool>, usize)> = results
        .iter()
        .filter(|r| r.1 == "search_retrieval")
        .collect();
    let blocked_start: Vec<&str> = search
        .iter()
        .filter(|r| r.2 == Some(false))
        .map(|r| r.0.as_str())
        .collect();
    let blocked_some: Vec<String> = search
        .iter()
        .filter(|r| r.2 == Some(true) && r.3 > 0)
        .map(|r| format!("{} ({} URL(s))", r.0, r.3))
        .collect();
    let (status, summary, action) = match &source {
        Source::NotSaved | Source::Unavailable => (
            Status::NotChecked,
            match source {
                Source::Unavailable => "robots.txt did not answer normally in this crawl, so access could not be evaluated.".to_string(),
                _ => "The robots.txt text was not saved for this crawl, so access could not be evaluated.".to_string(),
            },
            "Run a new check. If robots.txt keeps failing, fix it first: crawlers treat a failing robots.txt as \"do not crawl\".".to_string(),
        ),
        _ if search.is_empty() => (
            Status::NotApplicable,
            "No search or retrieval user agent is configured for this website.".to_string(),
            "Add search or retrieval user agents to the configured list to evaluate them.".to_string(),
        ),
        _ if blocked_start.is_empty() && blocked_some.is_empty() => (
            Status::Passed,
            format!(
                "robots.txt allows all {} search and retrieval user agents checked to fetch the start page and every URL the crawl found.",
                search.len()
            ),
            "Nothing to change. This shows the robots.txt rules only; it does not show that any service visited or cited the site.".to_string(),
        ),
        _ => {
            let mut parts = Vec::new();
            if !blocked_start.is_empty() {
                parts.push(format!("blocks the start page for {}", blocked_start.join(", ")));
            }
            if !blocked_some.is_empty() {
                parts.push(format!("blocks some URLs for {}", blocked_some.join(", ")));
            }
            (
                Status::NeedsReview,
                format!("robots.txt {}.", parts.join("; ")),
                "If these blocks are intended, nothing to change. If you want these services to be able to show or link your pages, allow their user agents in robots.txt (see the rule listed for each).".to_string(),
            )
        }
    };
    let mut ev = base_evidence.clone();
    ev["agents"] = json!(search.iter().map(|r| r.0.clone()).collect::<Vec<_>>());
    ev["blocked_start_page"] = json!(blocked_start);
    ev["blocked_some_urls"] = json!(blocked_some);
    checks.push(Check {
        id: "search_retrieval_access",
        title: "Search and AI retrieval crawlers in robots.txt",
        status,
        confidence: Confidence::Observed,
        summary,
        evidence: ev,
        suggested_action: action,
        observed_at: observed_at.clone(),
        method,
        not_rechecked: 0,
        related_findings: robots_rel.clone(),
    });

    // Training-related controls: a policy choice, reported, never judged.
    let training: Vec<&(String, &'static str, Option<bool>, usize)> = results
        .iter()
        .filter(|r| r.1 == "training_control")
        .collect();
    let blocked: Vec<&str> = training
        .iter()
        .filter(|r| r.2 == Some(false))
        .map(|r| r.0.as_str())
        .collect();
    let partly: Vec<&str> = training
        .iter()
        .filter(|r| r.2 == Some(true) && r.3 > 0)
        .map(|r| r.0.as_str())
        .collect();
    let allowed: Vec<&str> = training
        .iter()
        .filter(|r| r.2 == Some(true) && r.3 == 0)
        .map(|r| r.0.as_str())
        .collect();
    let (status, summary) = match &source {
        Source::NotSaved | Source::Unavailable => (
            Status::NotChecked,
            "robots.txt could not be evaluated for this crawl.".to_string(),
        ),
        _ => (
            Status::NotApplicable,
            format!(
                "robots.txt blocks the start page for {} and allows it for {} training-related user agent(s){}. This is a policy choice, not a problem, and it is not judged here.",
                blocked.len(),
                allowed.len() + partly.len(),
                if partly.is_empty() { String::new() } else { format!(" ({} of them blocked on some URLs)", partly.len()) }
            ),
        ),
    };
    let mut ev = base_evidence;
    ev["blocked"] = json!(blocked);
    ev["allowed"] = json!(allowed);
    ev["partly_blocked"] = json!(partly);
    checks.push(Check {
        id: "training_controls",
        title: "Training-related controls in robots.txt",
        status,
        confidence: Confidence::Observed,
        summary,
        evidence: ev,
        suggested_action: "Decide whether your content may be used for AI training, and set these user agents in robots.txt to match. Blocking them does not affect search or retrieval crawlers listed separately.".to_string(),
        observed_at,
        method,
        not_rechecked: 0,
        related_findings: vec![],
    });
    (agents_out, checks)
}

fn statement(
    token: &str,
    status: &str,
    how: GroupMatch,
    start_ok: bool,
    start_rule: Option<&str>,
    blocked: usize,
    checked: usize,
) -> String {
    let group = match how {
        GroupMatch::Named => format!("its own group (User-agent: {token})"),
        GroupMatch::Star => "the * group (no group names it)".to_string(),
        GroupMatch::NoGroup => "no group (none names it and there is no * group)".to_string(),
    };
    let rule = start_rule
        .map(|r| format!(" by \"{r}\""))
        .unwrap_or_else(|| " (no rule matches)".into());
    let start = if start_ok {
        format!("allows the start page{rule}")
    } else {
        format!("blocks the start page{rule}")
    };
    match status {
        "allowed" => format!("robots.txt applies {group} to {token}: it {start} and every URL the crawl found."),
        "blocked" => format!("robots.txt applies {group} to {token}: it {start} and every URL the crawl found."),
        _ => format!("robots.txt applies {group} to {token}: it {start}; {blocked} of {checked} URLs found are blocked."),
    }
}

// --------------------------------------------------------------- raw HTML

fn method_for(rendered_pages: usize) -> &'static str {
    if rendered_pages > 0 {
        "raw_html_and_rendered_sample"
    } else {
        "raw_html"
    }
}

fn raw_html_check(
    readable: &[&PageInput],
    not_readable: &[&PageInput],
    placeholders: &placeholder::Detection,
    rendered_pages: usize,
    observed_at: Option<String>,
    counts: &BTreeMap<&'static str, u64>,
) -> Check {
    let mut ok = 0usize;
    let mut js: Vec<Value> = Vec::new();
    let mut little: Vec<Value> = Vec::new();
    let mut empty = 0usize;
    let mut no_h1 = 0usize;
    let mut more_after_render: Vec<Value> = Vec::new();
    for p in readable {
        let h = p.html.as_ref().expect("readable pages have html");
        if more_after_render.len() < EXAMPLES
            && p.rendered_html.as_ref().is_some_and(|r| {
                r.word_count >= RAW_MIN_WORDS && r.word_count > h.word_count.saturating_mul(2)
            })
        {
            more_after_render.push(json!({
                "url": p.url, "raw_words": h.word_count,
                "rendered_words": p.rendered_html.as_ref().map(|r| r.word_count),
                "checked_at": p.fetched_at,
            }));
        }
        if placeholders.flagged.contains_key(&p.page_id) {
            empty += 1;
            continue;
        }
        if p.js_dependent() {
            if js.len() < EXAMPLES {
                js.push(json!({"url": p.url, "words": h.word_count, "rendered_checked": p.rendered_html.is_some(), "checked_at": p.fetched_at}));
            }
            continue;
        }
        if h.word_count < RAW_MIN_WORDS {
            if little.len() < EXAMPLES {
                little
                    .push(json!({"url": p.url, "words": h.word_count, "checked_at": p.fetched_at}));
            }
            continue;
        }
        if h.h1s().all(|t| t.trim().is_empty()) {
            no_h1 += 1;
        }
        ok += 1;
    }
    let js_n = readable
        .iter()
        .filter(|p| !placeholders.flagged.contains_key(&p.page_id) && p.js_dependent())
        .count();
    let little_n = readable.len() - ok - js_n - empty;
    let status = if readable.is_empty() {
        Status::NotChecked
    } else if ok == readable.len() {
        Status::Passed
    } else {
        Status::NeedsReview
    };
    let summary = if readable.is_empty() {
        "No page returned readable HTML in this crawl.".to_string()
    } else {
        format!(
            "{ok} of {} readable pages carry their text in the raw HTML ({RAW_MIN_WORDS}+ words, not a JavaScript shell). {js_n} look like JavaScript shells, {little_n} have little text and {empty} look like possible placeholders.",
            readable.len()
        )
    };
    Check {
        id: "raw_html_content",
        title: "Content readable in the raw HTML",
        status,
        confidence: if js_n > 0 || empty > 0 {
            Confidence::Heuristic
        } else {
            Confidence::Observed
        },
        summary,
        evidence: json!({
            "pages_readable": readable.len(),
            "pages_with_text": ok,
            "pages_with_text_without_h1": no_h1,
            "javascript_shells": js_n,
            "javascript_shell_examples": js,
            "little_text": little_n,
            "little_text_examples": little,
            "possible_placeholders": empty,
            "min_words": RAW_MIN_WORDS,
            "rendered_pages": rendered_pages,
            "more_text_after_rendering_examples": more_after_render,
            "note": if rendered_pages > 0 {
                "Rendered comparisons are used only for the pages this crawl rendered."
            } else {
                "No page was rendered in this crawl; pages that build their text with JavaScript may look emptier here than in a browser."
            },
        }),
        suggested_action: "Where important pages are JavaScript shells or carry little text in the raw HTML, consider sending the main text, title and headings in the initial HTML (server-side or static rendering). Short pages can be fine: review before changing.".to_string(),
        observed_at,
        method: method_for(rendered_pages),
        not_rechecked: not_readable.len() as u64,
        related_findings: related(counts, |r| {
            matches!(
                r,
                "javascript.rendered_difference" | "content.thin" | "headings.h1_missing"
            )
        }),
    }
}

fn placeholder_check(
    d: &placeholder::Detection,
    ds: &Dataset,
    not_rechecked: u64,
    observed_at: Option<String>,
    counts: &BTreeMap<&'static str, u64>,
) -> Check {
    let by_id: HashMap<Uuid, &PageInput> = ds.pages.iter().map(|p| (p.page_id, p)).collect();
    let mut groups: BTreeMap<Uuid, Vec<&str>> = BTreeMap::new();
    let mut js = 0usize;
    for (id, f) in &d.flagged {
        if f.verdict == placeholder::Verdict::NeedsReviewJavaScript {
            js += 1;
        }
        if let Some(p) = by_id.get(id) {
            groups.entry(f.group_id).or_default().push(p.url.as_str());
        }
    }
    for urls in groups.values_mut() {
        urls.sort();
        urls.truncate(EXAMPLES);
    }
    let (status, summary) = if d.readable_pages < placeholder::MIN_READABLE_PAGES {
        (
            Status::NotChecked,
            format!(
                "Only {} readable page(s): at least {} are needed to tell the shared template apart.",
                d.readable_pages,
                placeholder::MIN_READABLE_PAGES
            ),
        )
    } else if d.flagged.is_empty() {
        (
            Status::Passed,
            "No page looks like an empty or placeholder response under the documented rules."
                .to_string(),
        )
    } else {
        (
            Status::NeedsReview,
            format!(
                "{} page(s) answered 200 but show only the site template, in {} group(s) of identical or nearly identical text{}.",
                d.flagged.len(),
                groups.len(),
                if js > 0 { format!("; {js} of them may be built by JavaScript and were not rendered") } else { String::new() }
            ),
        )
    };
    Check {
        id: "empty_page_guard",
        title: "Possible empty or placeholder responses",
        status,
        confidence: Confidence::Heuristic,
        summary,
        evidence: json!({
            "pages_flagged": d.flagged.len(),
            "needs_review_javascript": js,
            "groups": groups.iter().map(|(g, urls)| json!({"group_id": g, "example_urls": urls})).collect::<Vec<_>>(),
            "readable_pages": d.readable_pages,
            "rules": "HTTP 200 with readable HTML; no H1 and only headings found on 60%+ of pages (the template); the same or nearly the same text as another such page. Pages with any heading of their own, or text no other page shares, are never flagged.",
        }),
        suggested_action: "Open the listed URLs in a browser more than once. If they are empty, fix what serves them; if they show content now, check the server logs at the listed times.".to_string(),
        observed_at,
        method: "raw_html",
        not_rechecked,
        related_findings: related(counts, |r| r == "content.possible_placeholder"),
    }
}

/// Schema.org types that identify who is behind a site.
pub(crate) const IDENTITY_TYPES: &[&str] = &[
    "Organization",
    "LocalBusiness",
    "Corporation",
    "TravelAgency",
    "Person",
    "WebSite",
    "NGO",
    "EducationalOrganization",
    "GovernmentOrganization",
    "Store",
    "ProfessionalService",
];

fn structured_data_check(
    readable: &[&PageInput],
    placeholders: &placeholder::Detection,
    ds: &Dataset,
    not_rechecked: u64,
    observed_at: Option<String>,
    counts: &BTreeMap<&'static str, u64>,
) -> Check {
    let mut types: BTreeMap<String, usize> = BTreeMap::new();
    let mut with_sd = 0usize;
    let mut invalid_pages: Vec<Value> = Vec::new();
    let mut invalid_n = 0usize;
    let mut rendered_only = 0usize;
    let mut start_types: Vec<String> = Vec::new();
    let start = ds.site.start_url.as_str();
    for p in readable
        .iter()
        .filter(|p| !placeholders.flagged.contains_key(&p.page_id))
    {
        let h = p.html.as_ref().expect("html");
        if !h.structured_data.is_empty() {
            with_sd += 1;
        }
        let mut page_types: HashSet<&str> = HashSet::new();
        let mut bad = false;
        for sd in &h.structured_data {
            if sd.valid {
                for t in &sd.types {
                    page_types.insert(t.as_str());
                }
            } else {
                bad = true;
            }
        }
        if bad {
            invalid_n += 1;
            if invalid_pages.len() < EXAMPLES {
                invalid_pages.push(json!({"url": p.url, "checked_at": p.fetched_at}));
            }
        }
        if h.structured_data.is_empty()
            && p.rendered_html
                .as_ref()
                .is_some_and(|r| !r.structured_data.is_empty())
        {
            rendered_only += 1;
        }
        if p.url == start || p.final_url.as_deref() == Some(start) {
            start_types = page_types.iter().map(|t| t.to_string()).collect();
            start_types.sort();
        }
        for t in page_types {
            *types.entry(t.to_string()).or_default() += 1;
        }
    }
    let identity: Vec<&str> = IDENTITY_TYPES
        .iter()
        .copied()
        .filter(|t| types.contains_key(*t))
        .collect();
    let checked = readable.len() - placeholders.flagged.len().min(readable.len());
    let (status, summary) = if checked == 0 {
        (Status::NotChecked, "No readable page to check.".to_string())
    } else if with_sd == 0 {
        (
            Status::NeedsReview,
            format!("No JSON-LD structured data found on the {checked} readable page(s) checked."),
        )
    } else if invalid_n > 0 {
        (
            Status::NeedsReview,
            format!(
                "JSON-LD on {with_sd} of {checked} pages; {invalid_n} page(s) have a block that could not be parsed. Types found: {}.",
                types.keys().take(8).cloned().collect::<Vec<_>>().join(", ")
            ),
        )
    } else {
        (
            Status::Passed,
            format!(
                "Valid JSON-LD on {with_sd} of {checked} pages. Types found: {}.",
                types.keys().take(8).cloned().collect::<Vec<_>>().join(", ")
            ),
        )
    };
    let mut type_list: Vec<(String, usize)> = types.into_iter().collect();
    type_list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Check {
        id: "structured_data",
        title: "Structured data (JSON-LD) validity and types",
        status,
        confidence: Confidence::Observed,
        summary,
        evidence: json!({
            "pages_checked": checked,
            "pages_with_json_ld": with_sd,
            "pages_with_invalid_block": invalid_n,
            "invalid_examples": invalid_pages,
            "types": type_list.iter().take(30).map(|(t, n)| json!({"type": t, "pages": n})).collect::<Vec<_>>(),
            "identity_types_found": identity,
            "start_page_types": start_types,
            "json_ld_only_after_rendering": rendered_only,
            "scope": "Only whether each JSON-LD block parses and its @type values were stored and checked. Property values (names, addresses, prices, dates, reviews) were not checked, and microdata or RDFa are not read.",
        }),
        suggested_action: "Fix blocks that do not parse. Where it fits the page, describe who runs the site (for example Organization or LocalBusiness) and what the page is about, and keep the values in step with the visible text.".to_string(),
        observed_at,
        method: "raw_html",
        not_rechecked,
        related_findings: related(counts, |r| r.starts_with("structured_data.")),
    }
}

// ------------------------------------------------------- About / Contact

/// Link texts and URL path segments that name an About page (several
/// languages, compared lower-case after trimming).
const ABOUT_TEXT: &[&str] = &[
    "about",
    "about us",
    "who we are",
    "our story",
    "our team",
    "meet the team",
    "über uns",
    "uber uns",
    "à propos",
    "a propos",
    "qui sommes-nous",
    "sobre nosotros",
    "quiénes somos",
    "quienes somos",
    "chi siamo",
    "over ons",
    "kuhusu",
    "kuhusu sisi",
];
const ABOUT_PATH: &[&str] = &[
    "about",
    "about-us",
    "aboutus",
    "who-we-are",
    "our-story",
    "our-team",
    "ueber-uns",
    "uber-uns",
    "a-propos",
    "qui-sommes-nous",
    "sobre-nosotros",
    "quienes-somos",
    "chi-siamo",
    "over-ons",
    "kuhusu",
    "kuhusu-sisi",
];
const CONTACT_TEXT: &[&str] = &[
    "contact",
    "contact us",
    "get in touch",
    "kontakt",
    "contacto",
    "contatti",
    "contactez-nous",
    "nous contacter",
    "wasiliana",
    "wasiliana nasi",
];
const CONTACT_PATH: &[&str] = &[
    "contact",
    "contact-us",
    "contactus",
    "kontakt",
    "contacto",
    "contatti",
    "contactez-nous",
    "nous-contacter",
    "wasiliana",
    "wasiliana-nasi",
];

fn matches_page(url: &str, anchor: Option<&str>, texts: &[&str], paths: &[&str]) -> bool {
    let by_text = anchor
        .map(|a| {
            a.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        })
        .is_some_and(|a| texts.contains(&a.as_str()));
    let by_path = Url::parse(url).ok().is_some_and(|u| {
        u.path_segments().is_some_and(|mut segs| {
            segs.any(|s| {
                let s = s.to_lowercase();
                let s = s.trim_end_matches(".html").trim_end_matches(".php");
                paths.contains(&s)
            })
        })
    });
    by_text || by_path
}

/// Pages linking to a target, one link text, and the target page if crawled.
type LinkTarget<'a> = (HashSet<Uuid>, Option<&'a str>, Option<&'a PageInput>);

fn find_page(
    ds: &Dataset,
    placeholders: &placeholder::Detection,
    texts: &[&str],
    paths: &[&str],
) -> Option<Value> {
    let by_id: HashMap<Uuid, &PageInput> = ds.pages.iter().map(|p| (p.page_id, p)).collect();
    // target url -> (sources, a link text, page)
    let mut found: HashMap<&str, LinkTarget<'_>> = HashMap::new();
    for l in ds.links.iter().filter(|l| l.internal && l.kind == "link") {
        if !matches_page(&l.to_url, l.anchor.as_deref(), texts, paths) {
            continue;
        }
        let e = found.entry(l.to_url.as_str()).or_insert_with(|| {
            (
                HashSet::new(),
                None,
                l.to_page.and_then(|t| by_id.get(&t).copied()),
            )
        });
        e.0.insert(l.from);
        if e.1.is_none() {
            e.1 = l.anchor.as_deref().filter(|a| !a.trim().is_empty());
        }
    }
    let start = ds.site.start_url.as_str();
    let start_id = ds.pages.iter().find(|p| p.url == start).map(|p| p.page_id);
    let best = found
        .into_iter()
        .max_by(|a, b| a.1 .0.len().cmp(&b.1 .0.len()).then_with(|| b.0.cmp(a.0)))?;
    let (url, (sources, text, page)) = best;
    // Follow one redirect to the page that answered.
    let target = page.and_then(|p| {
        if p.redirects.is_empty() {
            Some(p)
        } else {
            p.final_url
                .as_deref()
                .and_then(|f| ds.pages.iter().find(|x| x.url == f))
        }
    });
    let state = match target {
        None => "not_crawled",
        Some(t) if placeholders.flagged.contains_key(&t.page_id) => "possible_placeholder",
        Some(t) if t.is_html_ok() => "readable",
        Some(t) if t.state == "queued" => "not_crawled",
        Some(t) if t.state == "skipped" => "skipped",
        Some(_) => "failed",
    };
    let regions = link_regions(&by_id, &sources, url);
    let site_wide = ["nav", "header", "footer"]
        .iter()
        .map(|r| regions.get(*r).copied().unwrap_or(0))
        .max()
        .unwrap_or(0);
    Some(json!({
        "url": url,
        "link_text": text,
        "linked_from_pages": sources.len(),
        "linked_from_regions": regions,
        "site_wide_link_pages": site_wide,
        "linked_from_start_page": start_id.is_some_and(|s| sources.contains(&s)),
        "target_state": state,
        "target_status": target.and_then(|t| t.status),
        "checked_at": target.and_then(|t| t.fetched_at.clone()),
    }))
}

/// For the pages that link to `target`: how many link from each page region
/// (`nav`, `header`, `footer`, `aside`, `main`, `other`), read from the
/// stored links of parser version 2. A page counts once per region.
fn link_regions(
    by_id: &HashMap<Uuid, &PageInput>,
    sources: &HashSet<Uuid>,
    target: &str,
) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    let strip = |u: &str| {
        u.split('#')
            .next()
            .unwrap_or_default()
            .trim_end_matches('/')
            .to_string()
    };
    let target = strip(target);
    for id in sources {
        let Some(p) = by_id.get(id) else { continue };
        let Some(h) = p
            .html
            .as_ref()
            .filter(|h| h.parser_version >= seo_crawler::html::PARSER_VERSION)
        else {
            continue;
        };
        let Ok(base) = Url::parse(p.final_url.as_deref().unwrap_or(&p.url)) else {
            continue;
        };
        let mut seen: HashSet<&str> = HashSet::new();
        for l in &h.links {
            let Ok(u) = base.join(&l.href) else { continue };
            if strip(u.as_str()) == target {
                seen.insert(l.region.as_deref().unwrap_or("other"));
            }
        }
        for r in seen {
            *out.entry(r.to_string()).or_default() += 1;
        }
    }
    out
}

fn about_contact_check(
    ds: &Dataset,
    placeholders: &placeholder::Detection,
    complete: bool,
    not_rechecked: u64,
    observed_at: Option<String>,
) -> Check {
    let about = find_page(ds, placeholders, ABOUT_TEXT, ABOUT_PATH);
    let contact = find_page(ds, placeholders, CONTACT_TEXT, CONTACT_PATH);
    let ok = |v: &Option<Value>| v.as_ref().is_some_and(|v| v["target_state"] == "readable");
    let describe = |name: &str, v: &Option<Value>| -> String {
        match v {
            None if complete => format!("no link to an {name} page was found"),
            None => format!(
                "no link to an {name} page was found on the pages checked (the crawl was partial)"
            ),
            Some(v) => match v["target_state"].as_str() {
                Some("readable") => format!(
                    "{name} page linked from {} page(s){}: {}",
                    v["linked_from_pages"],
                    match v["site_wide_link_pages"].as_u64() {
                        Some(n) if n > 0 => format!(" ({n} from the navigation, header or footer)"),
                        _ => String::new(),
                    },
                    v["url"].as_str().unwrap_or_default()
                ),
                Some(s) => format!(
                    "{name} page linked ({}), but {}",
                    v["url"].as_str().unwrap_or_default(),
                    match s {
                        "possible_placeholder" => "it looked like a possible placeholder",
                        "failed" => "it could not be read in this crawl",
                        "skipped" => "it was not crawled (robots.txt or scope)",
                        _ => "it was not crawled",
                    }
                ),
                None => String::new(),
            },
        }
    };
    let status = if ok(&about) && ok(&contact) {
        Status::Passed
    } else {
        Status::NeedsReview
    };
    Check {
        id: "about_contact",
        title: "About and Contact pages linked within the crawl scope",
        status,
        confidence: Confidence::Heuristic,
        summary: format!(
            "{}; {}.",
            capitalise(&describe("About", &about)),
            describe("Contact", &contact)
        ),
        evidence: json!({
            "about": about,
            "contact": contact,
            "crawl_complete": complete,
            "method": "Internal links whose text or URL path names an About or Contact page (English, German, French, Spanish, Italian, Dutch and Swahili words). A page named differently is not recognised.",
        }),
        suggested_action: "Make it easy to see who runs the site and how to reach them: link an About page and a Contact page from the navigation or footer, and keep both reachable without JavaScript.".to_string(),
        observed_at,
        method: "internal_links",
        not_rechecked,
        related_findings: vec![],
    }
}

fn capitalise(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

// --------------------------------------------------- existing findings

/// Rules about whether pages can be found and indexed, owned by the main
/// SEO findings. Phase 1 links to them instead of repeating them.
fn indexing_rule(r: &str) -> bool {
    r.starts_with("robots.")
        || r.starts_with("indexability.")
        || r.starts_with("canonical.")
        || r.starts_with("hreflang.")
        || matches!(
            r,
            "regression.noindex_added" | "regression.canonical_changed"
        )
}

fn indexing_signals_check(
    counts: &BTreeMap<&'static str, u64>,
    not_rechecked: u64,
    observed_at: Option<String>,
) -> Check {
    let rel = related(counts, indexing_rule);
    let total: u64 = rel.iter().filter_map(|r| r["count"].as_u64()).sum();
    Check {
        id: "indexing_signals",
        title: "Robots, noindex, canonical and hreflang findings",
        status: if total == 0 {
            Status::Passed
        } else {
            Status::NeedsReview
        },
        confidence: Confidence::Observed,
        summary: if total == 0 {
            "This crawl found no robots, noindex, canonical or hreflang problems.".to_string()
        } else {
            format!(
                "{total} finding(s) in this crawl about robots rules, noindex, canonical or hreflang. They are listed in the SEO findings, not repeated here."
            )
        },
        evidence: json!({"findings": total}),
        suggested_action: "Open the related findings in the SEO results and fix them there."
            .to_string(),
        observed_at,
        method: "existing_findings",
        not_rechecked,
        related_findings: rel,
    }
}

fn llms_txt_check(ds: &Dataset, observed_at: Option<String>) -> Check {
    let seen = ds.pages.iter().find(|p| {
        Url::parse(&p.url)
            .ok()
            .is_some_and(|u| u.path() == "/llms.txt")
    });
    let (summary, evidence, at) = match seen {
        Some(p) => (
            format!(
                "The crawl found /llms.txt through a link and it answered {}. llms.txt is optional; it is shown for information only.",
                p.status.map(|s| format!("HTTP {s}")).or_else(|| p.error_kind.clone()).unwrap_or_else(|| "nothing".into())
            ),
            json!({"requested": true, "url": p.url, "status": p.status, "error": p.error_kind}),
            p.fetched_at.clone(),
        ),
        None => (
            "Not requested: llms.txt is optional, and this check makes no extra request for it. Having or not having one is not judged.".to_string(),
            json!({"requested": false}),
            observed_at,
        ),
    };
    Check {
        id: "llms_txt",
        title: "llms.txt (optional, information only)",
        status: Status::NotApplicable,
        confidence: Confidence::Observed,
        summary,
        evidence,
        suggested_action: "Nothing required. llms.txt is a proposed convention; no penalty applies when it is missing.".to_string(),
        observed_at: at,
        method: "raw_html",
        not_rechecked: 0,
        related_findings: vec![],
    }
}

fn limitations(input: &Input<'_>, rendered: usize) -> Vec<String> {
    let mut l = vec![
        "Robots.txt results show only what the saved file allows or blocks for each user-agent name and URL. They do not show whether any service visited, used or cited this site; services can also use other sources and controls.".to_string(),
        "User agent descriptions summarise each operator's public documentation (December 2026) and can change; check the linked pages.".to_string(),
        "No score: these checks are separate from the SEO health score and findings, and do not change them.".to_string(),
    ];
    if !crawl_complete(input) {
        l.push("The crawl was partial: pages it did not reach were not checked.".to_string());
    }
    if rendered == 0 {
        l.push(
            "No JavaScript rendering was performed; every page was read as raw HTML only."
                .to_string(),
        );
    } else {
        l.push(format!("JavaScript was rendered for {rendered} page(s) only; rendered comparisons apply to those pages alone."));
    }
    l.push("Findings from earlier crawls that this crawl could not recheck are in the SEO results, marked as not rechecked.".to_string());
    l
}
