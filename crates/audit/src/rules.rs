//! Technical SEO rules.
//!
//! Each rule states how sure it is (`confidence`) and what kind of claim it
//! makes (`classification`): `error` for confirmed problems (a 404, a
//! redirect loop), `best_practice` for widely accepted conventions that are
//! not ranking requirements, `heuristic` for pattern-based guesses that a
//! person should confirm, and `experimental` for opportunities.
//! Thresholds are documented next to each rule in `docs/audit-rules.md`.

use std::collections::{HashMap, HashSet};

use serde_json::{json, Value};
use uuid::Uuid;

use crate::graph::Graph;
use crate::model::{Dataset, Issue, PageInput, Persistence, Recheck};
use crate::placeholder;

/// Click depth above which a page counts as hard to reach.
pub const MAX_CLICK_DEPTH: u32 = 3;
pub const TITLE_MAX_CHARS: usize = 60;
pub const TITLE_MIN_CHARS: usize = 10;
pub const META_DESCRIPTION_MAX_CHARS: usize = 160;
pub const THIN_CONTENT_WORDS: u32 = 100;
pub const NEAR_DUPLICATE_BITS: u32 = 3;
const EXAMPLES: usize = 10;
/// URLs listed in a duplicate group's evidence.
const GROUP_URLS: usize = 100;
/// Server response time above which a page is reported as slow.
pub const SLOW_RESPONSE_MS: u32 = 3_000;
/// Shown with findings about missing content on pages that look like
/// JavaScript shells.
const JS_NOTE: &str = "This check reads the raw HTML only. The page appears to build its content with JavaScript, so the element may exist after rendering. Verify with a rendered view (for example URL Inspection in Search Console) before changing anything.";

struct Rule {
    id: &'static str,
    category: &'static str,
    severity: &'static str,
    confidence: f32,
    classification: &'static str,
    recommendation: &'static str,
    effort: &'static str,
    impact: &'static str,
}

macro_rules! rule {
    ($name:ident, $id:expr, $cat:expr, $sev:expr, $conf:expr, $class:expr, $effort:expr, $impact:expr, $rec:expr) => {
        const $name: Rule = Rule {
            id: $id,
            category: $cat,
            severity: $sev,
            confidence: $conf,
            classification: $class,
            recommendation: $rec,
            effort: $effort,
            impact: $impact,
        };
    };
}

rule!(JS_RENDER_DIFFERENCE, "javascript.rendered_difference", "rendering", "low", 0.7, "heuristic", "medium",
    "JavaScript changed SEO-relevant content after the initial HTML response. The isolated render is a limited sample, not proof of what Google indexes.",
    "Compare the raw and rendered values. Consider sending important titles, headings, directives and links in the initial HTML; check blocked resources before drawing conclusions.");

rule!(HTTP_4XX, "http.client_error", "availability", "high", 1.0, "error", "low",
    "Visitors and search engines that reach this URL get an error page instead of content, and links pointing here lose their value.",
    "If the page moved, redirect the URL (301) to the closest equivalent page; if it is gone on purpose, keep the 404/410 and update the internal links that point here (listed in the evidence).");
rule!(HTTP_5XX, "http.server_error", "availability", "high", 0.95, "error", "medium",
    "Visitors and search engines that request this page get an error. Search engines usually retry brief errors; errors that persist reduce crawling and can lead to the page being dropped from results.",
    "Look in the server or application logs at the times listed in the evidence (request ids help find the entries) and fix the cause. Keep the URL in the sitemap while you fix it: removing a page that should work only hides the symptom.");
rule!(HTTP_INTERMITTENT, "http.intermittent_error", "availability", "low", 0.8, "heuristic", "medium",
    "The page failed on a first request and worked on a retry a few seconds later. Occasional errors are common. These requests alone do not show the cause.",
    "Check server or application logs around the times listed. If this keeps appearing across crawls, add uptime monitoring for the URL.");
rule!(HTTP_RATE_LIMITED, "http.rate_limited", "crawl_access", "medium", 0.7, "heuristic", "low",
    "The server answered 429 (too many requests) even after waiting. This crawler was slowed down; search engine crawlers may be rate-limited by the same rules.",
    "Check rate-limit or bot-protection rules at the server or CDN so verified search engine crawlers are not limited. For this tool, lower the crawl speed (concurrency or delay) and crawl again.");
rule!(RATE_LIMIT_RECOVERED, "http.rate_limit_recovered", "crawl_access", "low", 0.9, "heuristic", "low",
    "The server asked this crawler to slow down and a later attempt succeeded. This does not show that ordinary visitors experienced an outage.",
    "Reduce crawl concurrency or increase the delay; recheck a small sample and compare server logs before drawing conclusions.");
rule!(FETCH_FAILED, "http.fetch_failed", "availability", "medium", 0.6, "heuristic", "medium",
    "The page could not be fetched at all (timeout or connection failure), even after retrying; it may be unavailable to visitors too.",
    "Open the URL yourself. If it is slow or unreachable, check the hosting, firewalls or bot protection that may block legitimate crawlers.");
rule!(
    BROKEN_INTERNAL,
    "links.broken_internal",
    "links",
    "medium",
    1.0,
    "error",
    "low",
    "Links on this page lead visitors to error pages.",
    "Edit the links listed in the evidence so they point to working pages. Where the target returns a server error (shown in the evidence), fix that page first: the links will work again once it does."
);
rule!(BROKEN_EXTERNAL, "links.broken_external", "links", "low", 0.8, "heuristic", "low",
    "Links to dead external pages hurt user trust. Some sites block or time out automated checks, so a failure here is not proof the page is gone.",
    "Open each listed external link in a browser; update or remove only the ones that are really gone.");
rule!(
    BROKEN_IMAGE,
    "images.broken",
    "images",
    "medium",
    0.9,
    "error",
    "low",
    "Images that fail to load look broken to visitors and cannot appear in image search.",
    "Fix the image URLs listed in the evidence or upload the missing files."
);
rule!(REDIRECT_CHAIN, "redirects.chain", "redirects", "low", 1.0, "best_practice", "low",
    "Each extra redirect hop slows the page down and can lose link signals.",
    "Redirect the first URL directly to the final destination, and update internal links to the final URL.");
rule!(
    REDIRECT_LOOP,
    "redirects.loop",
    "redirects",
    "high",
    1.0,
    "error",
    "low",
    "A redirect loop makes the URL unreachable for everyone.",
    "Fix the redirect rules so the URL ends at a page that returns 200."
);
rule!(
    LINK_TO_REDIRECT,
    "links.to_redirect",
    "links",
    "info",
    1.0,
    "best_practice",
    "low",
    "Internal links that go through redirects waste crawl budget and slow navigation slightly.",
    "Update the listed links to point straight at the final URL."
);
rule!(
    TITLE_MISSING,
    "title.missing",
    "content",
    "high",
    1.0,
    "error",
    "low",
    "Without a title, search engines invent one and the page is less likely to be clicked.",
    "Add a unique, descriptive <title> that says what the page offers."
);
rule!(
    TITLE_DUPLICATE,
    "title.duplicate",
    "content",
    "medium",
    0.9,
    "best_practice",
    "low",
    "Pages sharing a title are hard to tell apart in search results and in browser tabs.",
    "Compare the page purpose, language, canonical and hreflang relationships. A shared property or brand name across translations can be appropriate; change titles only where the language or page purpose needs clarification."
);
rule!(TITLE_LENGTH, "title.length", "content", "low", 0.6, "heuristic", "low",
    "Search engines shorten long titles in results (by pixel width, not a fixed character count), and very short ones rarely describe the page well.",
    "Put the main topic first and keep the title descriptive. Around 30-60 characters is a common guide, not a search engine requirement.");
rule!(
    TITLE_MULTIPLE,
    "title.multiple",
    "content",
    "low",
    1.0,
    "best_practice",
    "low",
    "Several <title> elements make it unclear which one is used.",
    "Keep a single <title> element in the page head."
);
rule!(META_DESC_MISSING, "meta_description.missing", "content", "low", 1.0, "best_practice", "low",
    "Search engines then always pick a snippet from the page. They often do that even when a description exists, so this is a minor improvement.",
    "If the page matters in search, write a short description that summarises it. Search engines may still show their own snippet.");
rule!(
    META_DESC_DUPLICATE,
    "meta_description.duplicate",
    "content",
    "low",
    0.9,
    "best_practice",
    "low",
    "Identical descriptions make different pages look the same in results, when search engines use them.",
    "Compare each page’s language and purpose, including canonical and hreflang relationships. Adjust descriptions where they are not appropriate for that language or page; matching names alone do not require a rewrite."
);
rule!(
    META_DESC_LONG,
    "meta_description.length",
    "content",
    "info",
    0.5,
    "heuristic",
    "low",
    "Long descriptions are usually truncated in results.",
    "Keep the key message within the first ~160 characters."
);
rule!(
    H1_MISSING,
    "headings.h1_missing",
    "content",
    "medium",
    0.9,
    "best_practice",
    "low",
    "A main heading tells visitors and assistive technology what the page is about, and helps search engines understand the page.",
    "Add one <h1> that states the page's main topic. If the page builds its content with JavaScript, check the rendered page first: the heading may already be there."
);
rule!(
    H1_MULTIPLE,
    "headings.h1_multiple",
    "content",
    "info",
    0.5,
    "heuristic",
    "low",
    "Several H1 headings are allowed but can blur the page's main topic.",
    "Consider keeping one H1 and turning the others into H2 subheadings."
);
rule!(HEADING_SKIP, "headings.skipped_level", "accessibility", "low", 0.8, "best_practice", "low",
    "Skipping heading levels (for example H1 to H3) makes the page structure harder to follow, especially with screen readers.",
    "Use heading levels in order (H1, then H2, then H3).");
rule!(NOINDEX_SUSPECT, "indexability.noindex_linked", "indexability", "high", 0.6, "heuristic", "low",
    "This page is marked noindex but looks important (well linked or close to the homepage). If unintended, it will disappear from search.",
    "Confirm the page should be hidden from search. If not, remove the noindex meta tag or X-Robots-Tag header.");
rule!(NOINDEX_HOME, "indexability.homepage_noindex", "indexability", "critical", 0.95, "error", "low",
    "The homepage is marked noindex: the site's main entry point is excluded from search results.",
    "Remove the noindex directive from the homepage immediately unless the whole site is meant to be hidden.");
rule!(ROBOTS_BLOCKED_LINKED, "robots.blocked_linked", "indexability", "low", 0.7, "heuristic", "low",
    "robots.txt blocks URLs that the site links to. Blocked pages can still appear in results without a description.",
    "Check that the blocked URLs listed are meant to be private; otherwise relax the robots.txt rule.");
rule!(
    ROBOTS_BLOCKS_SITE,
    "robots.blocks_start",
    "indexability",
    "critical",
    0.9,
    "error",
    "low",
    "robots.txt blocks the start page for crawlers: the site cannot be crawled.",
    "Remove or narrow the Disallow rule in robots.txt (unless this is a private staging site)."
);
rule!(ROBOTS_UNAVAILABLE, "robots.unavailable", "indexability", "critical", 0.9, "error", "medium",
    "robots.txt returned a server error or could not be reached. Search engines then treat the whole site as off-limits.",
    "Make /robots.txt return 200 (or 404 if you have no rules).");
rule!(
    CANONICAL_MULTIPLE,
    "canonical.conflict",
    "indexability",
    "medium",
    1.0,
    "error",
    "low",
    "The page declares several different canonical URLs, so search engines may ignore all of them.",
    "Keep exactly one rel=canonical link."
);
rule!(
    CANONICAL_INVALID,
    "canonical.invalid_target",
    "indexability",
    "high",
    1.0,
    "error",
    "low",
    "The canonical URL points to a page that is not indexable (error, redirect or noindex).",
    "Point the canonical at the final, indexable version of the page."
);
rule!(
    DUPLICATE_CONTENT,
    "content.duplicate",
    "content",
    "medium",
    0.9,
    "best_practice",
    "medium",
    "These URLs show identical visible text. Search engines usually pick one version to show and may leave the others out.",
    "First check why the URLs match (tracking parameters, print versions, a template showing the same placeholder text). Then either make each page distinct, or pick the preferred URL and point the others to it with a redirect or rel=canonical. Do not merge pages before confirming which one visitors should get."
);
rule!(
    NEAR_DUPLICATE,
    "content.near_duplicate",
    "content",
    "low",
    0.6,
    "heuristic",
    "medium",
    "These pages are nearly identical by a text-similarity estimate, which can split visibility between them.",
    "Compare the pages side by side. If they serve the same purpose, consider consolidating them; if they serve different purposes, make the difference clear in the text. The similarity estimate can be wrong for short or template-heavy pages."
);
rule!(THIN_CONTENT, "content.thin", "content", "info", 0.4, "heuristic", "medium",
    "The page has little visible text in its HTML. Word count alone does not make a page thin: contact, booking and gallery pages are short by design.",
    "Check whether the page answers what a visitor comes for. Only if it should rank and lacks substance, add specific, useful information.");
rule!(PLACEHOLDER, "content.possible_placeholder", "content", "medium", 0.6, "heuristic", "low",
    "The page answered normally (HTTP 200) but its HTML shows only the site's shared template: no H1, no heading of its own, and the same text as other such pages. Visitors and search engines may be getting an empty page. Duplicate titles, descriptions and content on these pages are likely the same symptom.",
    "Open the URLs listed in the evidence in a browser, more than once. If they show real content now, check the server or application logs at the times listed for what was served instead. If they are empty, fix the route or template that serves them. These rules can be wrong: a page that is meant to be short is never flagged unless several pages share its exact text, but check before changing anything.");
rule!(
    SOFT_404,
    "content.soft_404",
    "availability",
    "medium",
    0.6,
    "heuristic",
    "low",
    "The page answers 200 OK but looks like an error page.",
    "Return a real 404 or 410 status for missing content, or redirect to a relevant page."
);
rule!(ORPHAN, "links.orphan", "links", "medium", 0.7, "heuristic", "low",
    "The page is in the sitemap, but no page this crawl reached links to it. Links outside the crawl scope or added by JavaScript are not seen, so this is not proof the page is unlinked.",
    "Check whether visitors can reach the page by browsing. If not, link to it from relevant pages; if it is obsolete, remove it from the sitemap.");
rule!(DEEP_PAGE, "links.click_depth", "links", "low", 0.7, "best_practice", "medium",
    "The page is many clicks away from the start page, which reduces how often it is crawled and found.",
    "Link to it from higher-level pages (category, hub or homepage).");
rule!(
    NOFOLLOW_INTERNAL,
    "links.nofollow_internal",
    "links",
    "low",
    0.8,
    "best_practice",
    "low",
    "Internal links marked nofollow stop search engines from following your own navigation.",
    "Remove rel=nofollow from internal links unless the target should not be crawled."
);
rule!(HREFLANG_INVALID, "hreflang.invalid_code", "international", "medium", 1.0, "error", "low",
    "Search engines ignore hreflang annotations with invalid language or region codes.",
    "Use ISO 639-1 language codes, optionally with an ISO 3166-1 region (for example en, en-gb, sw-tz) or x-default.");
rule!(
    HREFLANG_RETURN,
    "hreflang.missing_return",
    "international",
    "medium",
    0.9,
    "error",
    "medium",
    "hreflang links must be reciprocal; one-way references are ignored.",
    "Add the return hreflang link on each listed alternate page."
);
rule!(
    HREFLANG_SELF,
    "hreflang.missing_self",
    "international",
    "low",
    0.9,
    "best_practice",
    "low",
    "A page using hreflang should list itself among the alternates.",
    "Add an hreflang link pointing to this page for its own language."
);
rule!(
    HREFLANG_TARGET,
    "hreflang.target_not_indexable",
    "international",
    "medium",
    1.0,
    "error",
    "low",
    "hreflang points to pages that are not indexable.",
    "Point hreflang links at the final, indexable URLs of each language version."
);
rule!(
    MIXED_CONTENT,
    "security.mixed_content",
    "security",
    "medium",
    1.0,
    "error",
    "low",
    "An HTTPS page loads resources over plain HTTP. Browsers block or warn about them.",
    "Load the listed resources over https:// (or remove them)."
);
rule!(SECURITY_HEADERS, "security.headers", "security", "low", 0.9, "best_practice", "low",
    "Security hardening, not a search ranking factor: missing headers make some attacks easier (clickjacking, MIME sniffing, protocol downgrade).",
    "Add the missing headers listed in the evidence at the web server or CDN, testing that the site still works.");
rule!(HTTP_NOT_REDIRECTED, "security.http_not_redirected", "security", "medium", 0.9, "error", "low",
    "The http:// version of the site does not redirect to https://, so two versions exist and visitors may use the insecure one.",
    "Redirect all http:// requests to https:// with a 301.");
rule!(
    SD_INVALID,
    "structured_data.invalid",
    "structured_data",
    "medium",
    1.0,
    "error",
    "low",
    "A JSON-LD block cannot be parsed, so search engines ignore it.",
    "Fix the JSON syntax of the structured data block (the evidence shows the parser error)."
);
rule!(SD_SITE_IDENTITY, "structured_data.missing_site_identity", "structured_data", "info", 0.5, "experimental", "low",
    "The homepage has no Organization or WebSite structured data, which helps search engines understand the brand.",
    "Consider adding Organization (and WebSite) JSON-LD to the homepage.");
rule!(
    VIEWPORT_MISSING,
    "mobile.viewport_missing",
    "mobile",
    "medium",
    0.9,
    "best_practice",
    "low",
    "Without a viewport meta tag, mobile browsers render the desktop layout zoomed out.",
    "Add <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">."
);
rule!(
    VIEWPORT_ZOOM,
    "mobile.zoom_disabled",
    "accessibility",
    "low",
    0.9,
    "best_practice",
    "low",
    "The viewport prevents zooming, which hurts visitors who need larger text.",
    "Remove user-scalable=no and maximum-scale=1 from the viewport meta tag."
);
rule!(IMG_ALT, "images.missing_alt", "accessibility", "low", 0.8, "best_practice", "low",
    "Images without an alt attribute are invisible to screen readers and image search. Decorative images should use alt=\"\".",
    "Add a short description in the alt attribute of each listed image (or alt=\"\" if purely decorative).");
rule!(
    IMG_DIMENSIONS,
    "images.missing_dimensions",
    "performance",
    "low",
    0.7,
    "best_practice",
    "low",
    "Images without a reserved size can make the layout jump while they load (Cumulative Layout Shift). Stylesheet rules were not checked, so some listed images may already have space reserved.",
    "Set width and height attributes (or CSS aspect-ratio) on the listed images, or confirm a stylesheet already reserves their space."
);
rule!(HTML_LANG, "html.lang_missing", "international", "low", 0.9, "best_practice", "low",
    "The page does not declare its language, which helps browsers, screen readers and search engines.",
    "Add a lang attribute to the <html> element, for example <html lang=\"en\">.");
rule!(
    PAGINATION,
    "pagination.broken",
    "links",
    "low",
    0.9,
    "error",
    "low",
    "rel=next/prev points to pages that do not load.",
    "Fix or remove the pagination links listed."
);
rule!(SITEMAP_MISSING, "sitemap.missing", "sitemaps", "low", 0.8, "best_practice", "low",
    "No XML sitemap was found in robots.txt or at /sitemap.xml. Sitemaps help search engines find new pages.",
    "Publish an XML sitemap listing your indexable pages and reference it in robots.txt.");
rule!(
    SITEMAP_ERROR,
    "sitemap.fetch_error",
    "sitemaps",
    "medium",
    0.9,
    "error",
    "low",
    "A declared sitemap could not be loaded or parsed.",
    "Make sure the sitemap URL returns 200 with valid XML."
);
rule!(SITEMAP_NON_INDEXABLE, "sitemap.non_indexable_url", "sitemaps", "medium", 1.0, "error", "low",
    "The sitemap lists a URL that is not indexable in this crawl (error, redirect, noindex or canonicalised elsewhere). Sitemaps should list the URLs you want indexed; mixed signals make them less useful. On a small site this is mainly a quality issue, not a crawl-budget problem.",
    "If the URL returns a server error, fix the page first and keep it in the sitemap. For URLs that redirect, are noindex or canonicalised elsewhere on purpose, list the final indexable URL instead.");
rule!(PARAM_DUPLICATION, "urls.parameter_duplication", "crawl_efficiency", "info", 0.6, "heuristic", "medium",
    "Links carry query parameters that create many URL variants of the same content.",
    "Use clean URLs in internal links. If a parameter does change the content, add it to the website's keep_query_params setting so it is crawled.");
rule!(BUDGET_WASTE, "crawl.budget_waste", "crawl_efficiency", "medium", 0.7, "heuristic", "medium",
    "A large share of crawled URLs are redirects, errors or non-indexable pages. Crawl budget rarely limits small sites; the useful part is the list of URLs to clean up.",
    "Fix internal links that point to redirects and errors, and keep non-indexable URLs out of navigation and sitemaps.");
rule!(TRAPS, "crawl.trap_suspected", "crawl_efficiency", "info", 0.6, "heuristic", "medium",
    "Some links look like crawl traps (endless calendars, repeated path segments) and were skipped.",
    "Check the example URLs; add nofollow or robots.txt rules for endless URL spaces.");
rule!(REGRESSION_NOINDEX, "regression.noindex_added", "regressions", "critical", 0.9, "error", "low",
    "This page was indexable in the previous crawl and is now marked noindex.",
    "If this was not intended (for example a staging setting deployed to production), remove the noindex directive.");
rule!(
    REGRESSION_STATUS,
    "regression.page_broken",
    "regressions",
    "high",
    0.9,
    "error",
    "medium",
    "This page returned 200 in the previous crawl and now returns an error.",
    "Check the most recent deployment or content change affecting this URL."
);
rule!(SLOW_RESPONSE, "performance.slow_server_response", "performance", "low", 0.6, "heuristic", "medium",
    "The server took a long time to answer this crawler. This is server response time from one location, not Core Web Vitals or real-user data.",
    "If it is slow for visitors too, look at server caching, database queries and hosting capacity. Field data (Chrome UX Report or Search Console Core Web Vitals) shows what real visitors experience.");
rule!(
    REGRESSION_CANONICAL,
    "regression.canonical_changed",
    "regressions",
    "medium",
    0.8,
    "heuristic",
    "low",
    "The page's canonical URL changed since the previous crawl.",
    "Confirm the new canonical is intentional."
);

struct Ctx<'a> {
    ds: &'a Dataset,
    by_id: HashMap<Uuid, &'a PageInput>,
    by_url: HashMap<&'a str, &'a PageInput>,
    /// Internal followed+nofollow link sources per target page: (from url, anchor).
    linked_from: HashMap<Uuid, Vec<(&'a str, &'a str)>>,
    graph: &'a Graph,
    issues: Vec<Issue>,
}

impl<'a> Ctx<'a> {
    fn push(
        &mut self,
        r: &Rule,
        page: Option<&PageInput>,
        fingerprint: String,
        title: String,
        mut evidence: Value,
    ) {
        if let (Some(p), Value::Object(m)) = (page, &mut evidence) {
            if let Some(t) = &p.fetched_at {
                m.entry("checked_at").or_insert_with(|| json!(t));
            }
        }
        self.issues.push(Issue {
            rule_id: r.id,
            fingerprint,
            page_id: page.map(|p| p.page_id),
            url: page.map(|p| p.url.clone()),
            category: r.category,
            severity: r.severity,
            confidence: r.confidence,
            classification: r.classification,
            title,
            evidence,
            recommendation: r.recommendation,
            effort: r.effort,
            impact: r.impact,
        });
    }

    fn page(&mut self, r: &Rule, p: &PageInput, title: impl Into<String>, evidence: Value) {
        self.push(r, Some(p), p.url.clone(), title.into(), evidence);
    }

    fn page_sev(
        &mut self,
        r: &Rule,
        severity: &'static str,
        p: &PageInput,
        title: impl Into<String>,
        evidence: Value,
    ) {
        self.page(r, p, title, evidence);
        if let Some(last) = self.issues.last_mut() {
            last.severity = severity;
        }
    }

    /// Changes the severity of the last finding.
    fn page_sev_last(&mut self, severity: &'static str) {
        if let Some(last) = self.issues.last_mut() {
            last.severity = severity;
        }
    }

    /// Lowers (or raises) the confidence and classification of the last
    /// issue, for rules whose certainty depends on the evidence.
    fn tune(&mut self, confidence: f32, classification: &'static str) {
        if let Some(last) = self.issues.last_mut() {
            last.confidence = confidence;
            last.classification = classification;
        }
    }

    fn site(&mut self, r: &Rule, key: &str, title: impl Into<String>, evidence: Value) {
        self.push(r, None, format!("site:{key}"), title.into(), evidence);
    }

    fn sources(&self, page: Uuid) -> Value {
        let list: Vec<Value> = self
            .linked_from
            .get(&page)
            .map(|v| {
                v.iter()
                    .take(EXAMPLES)
                    .map(|(u, a)| json!({"url": u, "anchor": a}))
                    .collect()
            })
            .unwrap_or_default();
        Value::Array(list)
    }

    fn is_start(&self, p: &PageInput) -> bool {
        p.url == self.ds.site.start_url || p.depth == 0
    }
}

pub fn run(ds: &Dataset, graph: &Graph) -> Vec<Issue> {
    let by_id: HashMap<Uuid, &PageInput> = ds.pages.iter().map(|p| (p.page_id, p)).collect();
    let by_url: HashMap<&str, &PageInput> = ds.pages.iter().map(|p| (p.url.as_str(), p)).collect();
    let mut linked_from: HashMap<Uuid, Vec<(&str, &str)>> = HashMap::new();
    for l in &ds.links {
        if !l.internal || l.kind != "link" {
            continue;
        }
        if let (Some(to), Some(from)) = (l.to_page, by_id.get(&l.from)) {
            if to != l.from {
                linked_from
                    .entry(to)
                    .or_default()
                    .push((from.url.as_str(), l.anchor.as_deref().unwrap_or("")));
            }
        }
    }
    let mut cx = Ctx {
        ds,
        by_id,
        by_url,
        linked_from,
        graph,
        issues: Vec::new(),
    };
    let placeholders = placeholder::detect(ds);
    availability(&mut cx);
    links(&mut cx);
    redirects(&mut cx);
    content(&mut cx);
    rendered_comparisons(&mut cx);
    duplicates(&mut cx);
    indexability(&mut cx);
    hreflang(&mut cx);
    page_level(&mut cx);
    site_level(&mut cx);
    regressions(&mut cx);
    placeholder_pages(&mut cx, &placeholders);
    cx.issues
}

/// Findings that a placeholder response explains on the same page.
pub const PLACEHOLDER_SYMPTOMS: [&str; 8] = [
    "title.duplicate",
    "title.missing",
    "meta_description.duplicate",
    "meta_description.missing",
    "content.duplicate",
    "content.near_duplicate",
    "content.thin",
    "headings.h1_missing",
];

/// Said with every finding grouped under a possible placeholder.
pub const PLACEHOLDER_RELATED_NOTE: &str = "This page looks like a possible empty or placeholder response (see that finding). This finding is likely the same symptom: it stays listed with its own evidence, and the health score counts the group once. It is not a confirmed cause.";

/// One finding per possible placeholder page (see [`placeholder`]), then the
/// symptom findings on the same pages are marked as related to it.
fn placeholder_pages(cx: &mut Ctx<'_>, d: &placeholder::Detection) {
    let mut flagged: Vec<(&Uuid, &placeholder::Flagged)> = d.flagged.iter().collect();
    flagged.sort_by_key(|(id, _)| **id);
    let template: Vec<Value> = d
        .template_headings
        .iter()
        .take(EXAMPLES)
        .map(|(t, share)| json!({"heading": t, "share_of_pages": (share * 100.0).round() / 100.0}))
        .collect();
    for (id, f) in flagged {
        let Some(p) = cx.by_id.get(id).copied() else {
            continue;
        };
        let h = p.html.as_ref();
        let urls: Vec<&str> = f
            .group
            .iter()
            .filter_map(|g| cx.by_id.get(g))
            .take(GROUP_URLS)
            .map(|o| o.url.as_str())
            .collect();
        let others = f.group.len() - 1;
        let mut ev = json!({
            "verdict": f.verdict.key(),
            "group_id": f.group_id,
            "group_size": f.group.len(),
            "urls": urls,
            "match": f.match_kind,
            "title": h.and_then(|h| h.title.as_deref()),
            "word_count": h.map(|h| h.word_count),
            "headings": f.headings,
            "h1_count": 0,
            "template_headings": template,
            "readable_pages": d.readable_pages,
            "status": p.status,
            "response_ms": p.response_ms,
            "checked_at": p.fetched_at,
            "source": "raw_html",
            "js_dependent": p.js_dependent(),
            "rendered_checked": p.rendered_html.is_some(),
            "rendered_also_empty": f.rendered_also_empty,
            "cause": "unknown",
            "rules": [
                "Answered HTTP 200 with readable HTML; canonical does not point elsewhere",
                format!("At least {} readable HTML pages in the crawl", placeholder::MIN_READABLE_PAGES),
                format!("No H1, and every heading also appears on {:.0}% or more of readable pages (template)", placeholder::TEMPLATE_SHARE * 100.0),
                format!("Same or nearly the same text (SimHash within {} bits) as {others} other such page(s)", placeholder::NEAR_BITS),
            ],
        });
        let title = match f.verdict {
            placeholder::Verdict::PossiblePlaceholder => format!(
                "Possible empty or placeholder page: only the site template, same text as {others} other page(s)"
            ),
            placeholder::Verdict::NeedsReviewJavaScript => {
                ev["note"] = json!(JS_NOTE);
                format!(
                    "Possible empty page, or content built by JavaScript (not rendered in this check); same text as {others} other page(s)"
                )
            }
        };
        cx.page(&PLACEHOLDER, p, title, ev);
        if f.verdict == placeholder::Verdict::NeedsReviewJavaScript {
            cx.page_sev_last("low");
            cx.tune(0.3, "heuristic");
        }
    }
    if d.flagged.is_empty() {
        return;
    }
    for i in cx.issues.iter_mut() {
        if !PLACEHOLDER_SYMPTOMS.contains(&i.rule_id) {
            continue;
        }
        let Some(f) = i.page_id.and_then(|p| d.flagged.get(&p)) else {
            continue;
        };
        i.evidence["related"] = json!({
            "relation": "same_placeholder_response",
            "rule": PLACEHOLDER.id,
            "rule_name": rule_name(PLACEHOLDER.id),
            "group_id": f.group_id,
            "group_size": f.group.len(),
            "confirmed_cause": false,
            "note": PLACEHOLDER_RELATED_NOTE,
        });
        if i.evidence.get("depends_on").is_none() {
            i.evidence["depends_on"] = json!(PLACEHOLDER.id);
        }
    }
}

fn attempts_evidence(p: &PageInput) -> Value {
    let pers = p.persistence();
    json!({
        "attempts": p.observations,
        "persistence": pers.key(),
        "persistence_label": pers.label(p.observations.len().max(1)),
    })
}

/// Said with every page that failed during the crawl and answered normally
/// on the later sequential recheck.
pub const RECHECK_RECOVERED_NOTE: &str = "It failed during the crawl and succeeded on a later recheck. The recheck was one request made after the crawl, one page at a time. The cause of the failures is not known: these requests alone cannot show whether it was load, rate limiting, a deployment or something else.";

/// Evidence for the end-of-crawl recheck of a failed page, when one was made.
fn recheck_evidence(p: &PageInput) -> Option<Value> {
    let r = p.recheck.as_ref()?;
    Some(json!({
        "mode": "sequential",
        "at": r.at,
        "status": r.status,
        "error": r.error,
        "ms": r.ms,
        "gap_ms": r.gap_ms,
        "result": r.result_text(),
        "succeeded": r.succeeded(),
    }))
}

/// Title ending for a page that failed during the crawl and was rechecked.
fn recheck_suffix(r: &Recheck) -> String {
    if r.succeeded() {
        format!(" and succeeded on a later recheck ({})", r.result_text())
    } else if r.status.is_some_and(|s| s < 500) {
        format!("; a later recheck returned {}", r.result_text())
    } else {
        format!("; a later recheck also failed ({})", r.result_text())
    }
}

fn merge(mut a: Value, b: Value) -> Value {
    if let (Value::Object(m), Value::Object(extra)) = (&mut a, b) {
        for (k, v) in extra {
            m.insert(k, v);
        }
    }
    a
}

fn availability(cx: &mut Ctx<'_>) {
    let pages: Vec<&PageInput> = cx.ds.pages.iter().collect();
    for p in pages {
        if p.state == "skipped" || p.state == "queued" {
            continue;
        }
        let pers = p.persistence();
        let attempts = p.observations.len().max(1);
        let common = merge(
            attempts_evidence(p),
            json!({"linked_from": cx.sources(p.page_id), "in_sitemap": p.in_sitemap, "sitemap": p.sitemap_url}),
        );
        match (p.status, p.error_kind.as_deref()) {
            (Some(429), _) => {
                let ev = merge(common, json!({"status": 429}));
                cx.page(
                    &HTTP_RATE_LIMITED,
                    p,
                    format!("Server rate-limited the crawler (HTTP 429 on {attempts} attempt(s))"),
                    ev,
                );
            }
            (Some(s), _) if (400..500).contains(&s) => {
                if matches!(s, 401 | 403) {
                    let ev = merge(
                        common,
                        json!({"status": s, "note": "Access was refused. This can be bot protection or a login wall rather than a missing page; open the URL in a browser to confirm."}),
                    );
                    cx.page(&HTTP_4XX, p, format!("Page refused access (HTTP {s})"), ev);
                    cx.tune(0.6, "heuristic");
                } else {
                    let ev = merge(common, json!({"status": s}));
                    cx.page(&HTTP_4XX, p, format!("Page returns HTTP {s}"), ev);
                }
            }
            (Some(s), _) if s >= 500 => {
                let reproduced = pers == Persistence::Reproduced;
                let recovered = p.recheck.as_ref().is_some_and(Recheck::succeeded);
                let sev = match (cx.is_start(p), reproduced && !recovered) {
                    (true, true) => "critical",
                    (true, false) | (false, true) => "high",
                    (false, false) => "medium",
                };
                let mut title = match (&p.recheck, reproduced) {
                    (Some(_), true) => {
                        format!("Page returned HTTP {s} during the crawl (all {attempts} attempts)")
                    }
                    (Some(_), false) => format!("Page returned HTTP {s} during the crawl"),
                    (None, true) => {
                        format!("Page returns HTTP {s} (failed on all {attempts} attempts)")
                    }
                    (None, false) => format!("Page returned HTTP {s} (seen once, not retried)"),
                };
                let mut ev = merge(common, json!({"status": s}));
                if let Some(r) = &p.recheck {
                    title.push_str(&recheck_suffix(r));
                    ev["recheck"] = recheck_evidence(p).unwrap_or(Value::Null);
                    ev["cause"] = json!("unknown");
                    if recovered {
                        ev["persistence"] = json!("recovered_on_recheck");
                        ev["persistence_label"] =
                            json!("Failed during the crawl, succeeded on a later recheck");
                        ev["note"] = json!(RECHECK_RECOVERED_NOTE);
                    }
                }
                cx.page_sev(&HTTP_5XX, sev, p, title, ev);
                if !reproduced || recovered {
                    cx.tune(0.6, "error");
                }
            }
            (None, Some(kind))
                if kind != "redirect_loop" && kind != "too_many_redirects" && kind != "blocked" =>
            {
                let mut ev = merge(common, json!({"error": kind}));
                let mut title =
                    format!("Page could not be fetched ({kind}, {attempts} attempt(s))");
                if let Some(r) = &p.recheck {
                    title = format!(
                        "Page could not be fetched during the crawl ({kind}, {attempts} attempt(s))"
                    );
                    title.push_str(&recheck_suffix(r));
                    ev["recheck"] = recheck_evidence(p).unwrap_or(Value::Null);
                    ev["cause"] = json!("unknown");
                    if r.succeeded() {
                        ev["persistence"] = json!("recovered_on_recheck");
                        ev["persistence_label"] =
                            json!("Failed during the crawl, succeeded on a later recheck");
                        ev["note"] = json!(RECHECK_RECOVERED_NOTE);
                    }
                }
                cx.page(&FETCH_FAILED, p, title, ev);
                if p.recheck.as_ref().is_some_and(Recheck::succeeded) {
                    cx.tune(0.5, "heuristic");
                }
            }
            _ => {}
        }
        if pers == Persistence::Intermittent && p.state == "done" {
            let only_rate_limited = p
                .observations
                .iter()
                .filter(|o| o.failed())
                .all(|o| o.status == Some(429));
            if only_rate_limited {
                let mut evidence = attempts_evidence(p);
                evidence["persistence_label"] =
                    json!("Crawler rate-limited, then a retry succeeded");
                evidence["note"] =
                    json!("A crawler throttle is not evidence of an outage for ordinary visitors.");
                cx.page(
                    &RATE_LIMIT_RECOVERED,
                    p,
                    "Crawler rate-limited, then recovered",
                    evidence,
                );
            } else {
                let failed: Vec<String> = p
                    .observations
                    .iter()
                    .filter(|o| o.failed())
                    .map(|o| {
                        o.status
                            .map(|s| format!("HTTP {s}"))
                            .or_else(|| o.error.clone())
                            .unwrap_or_default()
                    })
                    .collect();
                cx.page(
                    &HTTP_INTERMITTENT,
                    p,
                    format!("Failed first ({}), worked on retry", failed.join(", ")),
                    attempts_evidence(p),
                );
            }
        }
        if p.state == "done" && p.status == Some(200) {
            if let Some(ms) = p.response_ms.filter(|ms| *ms > SLOW_RESPONSE_MS) {
                cx.page(
                    &SLOW_RESPONSE,
                    p,
                    format!("Slow server response ({:.1} s)", f64::from(ms) / 1000.0),
                    json!({
                        "response_ms": ms,
                        "threshold_ms": SLOW_RESPONSE_MS,
                        "measure": "Time to receive the full HTML response by this crawler (one sample). Not Core Web Vitals and not real-user data.",
                    }),
                );
            }
        }
    }
}

fn is_broken(status: Option<u16>, error_kind: Option<&str>) -> bool {
    match status {
        // 401/403/429/999 usually mean "bots not welcome", not "missing".
        Some(401 | 403 | 405 | 429 | 999) => false,
        Some(s) => s >= 400,
        None => matches!(error_kind, Some("dns" | "connect" | "redirect_loop")),
    }
}

fn links(cx: &mut Ctx<'_>) {
    // Availability findings already recorded: a broken link whose target has
    // one is related to that same failing destination.
    let failed = failed_destinations(cx);
    // Broken internal targets per source page.
    let mut broken_internal: HashMap<Uuid, Vec<Value>> = HashMap::new();
    let mut to_redirects: HashMap<Uuid, Vec<Value>> = HashMap::new();
    let mut nofollow: HashMap<Uuid, Vec<Value>> = HashMap::new();
    let mut ext_status: HashMap<&str, (Option<u16>, Option<&str>)> = HashMap::new();
    let mut img_status: HashMap<&str, (Option<u16>, Option<&str>)> = HashMap::new();
    for r in &cx.ds.resources {
        if !r.checked {
            continue;
        }
        let m = if r.kind == "image" {
            &mut img_status
        } else {
            &mut ext_status
        };
        m.insert(r.url.as_str(), (r.status, r.error_kind.as_deref()));
    }
    let mut broken_ext: HashMap<Uuid, Vec<Value>> = HashMap::new();
    let mut broken_img: HashMap<Uuid, Vec<Value>> = HashMap::new();
    for l in &cx.ds.links {
        if l.kind == "image" {
            let st = if l.internal {
                l.to_page
                    .and_then(|t| cx.by_id.get(&t))
                    .map(|t| (t.status, t.error_kind.as_deref()))
                    .or_else(|| img_status.get(l.to_url.as_str()).copied())
            } else {
                img_status.get(l.to_url.as_str()).copied()
            };
            if let Some((s, e)) = st {
                if is_broken(s, e) {
                    broken_img
                        .entry(l.from)
                        .or_default()
                        .push(json!({"url": l.to_url, "status": s, "error": e}));
                }
            }
            continue;
        }
        if l.internal {
            if l.nofollow {
                nofollow.entry(l.from).or_default().push(json!(l.to_url));
            }
            let Some(t) = l.to_page.and_then(|t| cx.by_id.get(&t)).copied() else {
                continue;
            };
            if t.state == "skipped" || t.state == "queued" {
                continue;
            }
            if is_broken(t.status, t.error_kind.as_deref()) {
                broken_internal
                    .entry(l.from)
                    .or_default()
                    .push(broken_target(
                        t,
                        t,
                        l.anchor.as_deref(),
                        failed.get(&t.page_id),
                    ));
            } else if !t.redirects.is_empty() {
                // Follow the redirect to its destination, crawled as its own URL.
                let dest = t
                    .final_url
                    .as_deref()
                    .and_then(|u| cx.by_url.get(u))
                    .copied()
                    .filter(|d| d.state == "done" || d.state == "failed");
                match dest {
                    Some(d) if is_broken(d.status, d.error_kind.as_deref()) => {
                        broken_internal
                            .entry(l.from)
                            .or_default()
                            .push(broken_target(
                                t,
                                d,
                                l.anchor.as_deref(),
                                failed.get(&d.page_id),
                            ));
                    }
                    _ => to_redirects
                        .entry(l.from)
                        .or_default()
                        .push(json!({"url": t.url, "redirects_to": t.final_url})),
                }
            }
        } else if let Some((s, e)) = ext_status.get(l.to_url.as_str()) {
            if is_broken(*s, *e) {
                broken_ext
                    .entry(l.from)
                    .or_default()
                    .push(json!({"url": l.to_url, "status": s, "error": e, "anchor": l.anchor}));
            }
        }
    }
    let emit = |cx: &mut Ctx<'_>,
                map: HashMap<Uuid, Vec<Value>>,
                rule: &Rule,
                what: &str,
                note: Option<&str>| {
        let mut entries: Vec<(Uuid, Vec<Value>)> = map.into_iter().collect();
        entries.sort_by_key(|(id, _)| *id);
        for (from, mut list) in entries {
            list.dedup();
            let Some(p) = cx.by_id.get(&from).copied() else {
                continue;
            };
            let n = list.len();
            let server_errors = list
                .iter()
                .filter(|i| i["destination_failure"] == "server_error")
                .count();
            let mut related: HashMap<&str, usize> = HashMap::new();
            for i in &list {
                if let Some(r) = i["related_finding"].as_str() {
                    *related.entry(r).or_default() += 1;
                }
            }
            let related: Vec<(String, usize)> = related
                .into_iter()
                .map(|(r, c)| (r.to_string(), c))
                .collect();
            list.truncate(25);
            let mut ev = json!({"count": n, "items": list, "source_page": p.url});
            if server_errors > 0 {
                ev["server_error_targets"] = json!(server_errors);
            }
            relate_links(&mut ev, &related, n);
            if let Some(note) = note {
                ev["check_note"] = json!(note);
            }
            cx.page(rule, p, format!("{n} {what}"), ev);
        }
    };
    emit(
        cx,
        broken_internal,
        &BROKEN_INTERNAL,
        "broken internal link(s) on this page",
        None,
    );
    emit(
        cx,
        broken_ext,
        &BROKEN_EXTERNAL,
        "broken external link(s) on this page",
        Some("Checked with HEAD (GET when HEAD is refused) and retried once after 429, 5xx or a timeout. 401, 403, 429 and 999 answers are not counted because many sites refuse automated checks; other failures can still be bot protection, so confirm in a browser."),
    );
    emit(
        cx,
        broken_img,
        &BROKEN_IMAGE,
        "broken image(s) on this page",
        None,
    );
    emit(
        cx,
        to_redirects,
        &LINK_TO_REDIRECT,
        "internal link(s) pointing at redirects",
        None,
    );
    emit(
        cx,
        nofollow,
        &NOFOLLOW_INTERNAL,
        "internal link(s) marked nofollow",
        None,
    );
}

/// Evidence for one broken internal link: `linked` is the URL in the link,
/// `dest` the page that failed (the same, or the end of its redirects), and
/// `related` the availability finding recorded for `dest`, if any.
fn broken_target(
    linked: &PageInput,
    dest: &PageInput,
    anchor: Option<&str>,
    related: Option<&&'static str>,
) -> Value {
    let failure = match (dest.status, dest.error_kind.as_deref()) {
        (Some(s), _) if s >= 500 => Some("server_error"),
        (Some(_), _) => None,
        (None, Some(_)) => Some("fetch_failed"),
        _ => None,
    };
    let mut chain: Vec<Value> = linked
        .redirects
        .iter()
        .map(|h| json!({"url": h.url, "status": h.status}))
        .collect();
    if !chain.is_empty() {
        chain.push(json!({"url": dest.url, "status": dest.status}));
    }
    let mut v = json!({
        "url": linked.url,
        "status": dest.status,
        "error": dest.error_kind,
        "anchor": anchor,
        "checked_at": dest.fetched_at,
    });
    if !chain.is_empty() {
        v["redirect_chain"] = json!(chain);
        v["final_url"] = json!(dest.url);
    }
    if let Some(f) = failure {
        v["destination_failure"] = json!(f);
        v["persistence"] = json!(dest.persistence().key());
    }
    if let Some(r) = recheck_evidence(dest) {
        v["recheck"] = r;
    }
    if let Some(rule) = related {
        v["related_finding"] = json!(rule);
    }
    v
}

/// Availability findings so far, by page: the page itself failed.
fn failed_destinations(cx: &Ctx<'_>) -> HashMap<Uuid, &'static str> {
    cx.issues
        .iter()
        .filter(|i| DESTINATION_RULES.contains(&i.rule_id))
        .filter_map(|i| i.page_id.map(|p| (p, i.rule_id)))
        .collect()
}

/// Findings on a page that record that the page itself failed.
pub const DESTINATION_RULES: [&str; 3] = [
    "http.server_error",
    "http.client_error",
    "http.fetch_failed",
];

/// Said with every finding related to a failing destination.
pub const RELATED_NOTE: &str = "Related to the same failing destination: that URL also has its own finding. They share a URL; this does not confirm a cause. Each finding stays listed, and the health score charges the failure once, with the destination's finding.";

/// Marks a finding as related to the failing destination's own finding:
/// `related` evidence for people, and `depends_on`, which the health score
/// uses to charge the failure once.
fn relate_to(ev: &mut Value, rule: &str, url: &str) {
    ev["related"] = json!({
        "relation": "same_failing_destination",
        "rule": rule,
        "rule_name": rule_name(rule),
        "url": url,
        "confirmed_cause": false,
        "note": RELATED_NOTE,
    });
    ev["depends_on"] = json!(rule);
}

/// Link findings: `related` lists which destination findings the broken
/// links share. `depends_on` (charged once) only when every broken link on
/// the page points at a destination with its own finding.
fn relate_links(ev: &mut Value, related: &[(String, usize)], total: usize) {
    let linked: usize = related.iter().map(|(_, c)| c).sum();
    if linked == 0 {
        return;
    }
    let mut rules: Vec<&(String, usize)> = related.iter().collect();
    rules.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    ev["related"] = json!({
        "relation": "same_failing_destination",
        "rules": rules.iter().map(|(r, c)| json!({"rule": r, "rule_name": rule_name(r), "links": c})).collect::<Vec<_>>(),
        "related_links": linked,
        "of": total,
        "confirmed_cause": false,
        "note": RELATED_NOTE,
    });
    if linked == total {
        ev["depends_on"] = json!(rules[0].0);
    }
}

fn redirects(cx: &mut Ctx<'_>) {
    let pages: Vec<&PageInput> = cx.ds.pages.iter().collect();
    for p in pages {
        if p.error_kind.as_deref() == Some("redirect_loop")
            || p.error_kind.as_deref() == Some("too_many_redirects")
        {
            let hops: Vec<Value> = p
                .redirects
                .iter()
                .map(|h| json!({"url": h.url, "status": h.status}))
                .collect();
            cx.page(
                &REDIRECT_LOOP,
                p,
                "Redirect loop",
                json!({"hops": hops, "error": p.error_kind}),
            );
        } else if p.redirects.len() >= 2 {
            let hops: Vec<Value> = p
                .redirects
                .iter()
                .map(|h| json!({"url": h.url, "status": h.status}))
                .collect();
            cx.page(
                &REDIRECT_CHAIN,
                p,
                format!("Redirect chain with {} hops", p.redirects.len()),
                json!({"hops": hops, "final_url": p.final_url}),
            );
        }
    }
}

fn content(cx: &mut Ctx<'_>) {
    let pages: Vec<&PageInput> = cx.ds.pages.iter().filter(|p| p.is_html_ok()).collect();
    for p in pages {
        let Some(h) = p.html.as_ref() else { continue };
        let indexable = p.indexable();
        let js = p.js_dependent();
        let raw = |extra: Value| {
            let mut v = merge(
                json!({"source": "raw_html", "rendered_checked": p.rendered_html.is_some(), "js_dependent": js}),
                extra,
            );
            if js && p.rendered_html.is_none() {
                v["note"] = json!(JS_NOTE);
            }
            v
        };
        match h.title.as_deref().map(str::trim) {
            None | Some("")
                if indexable
                    && p.rendered_html
                        .as_ref()
                        .and_then(|r| r.title.as_deref())
                        .is_none_or(|t| t.trim().is_empty()) =>
            {
                cx.page(&TITLE_MISSING, p, "Missing page title", raw(json!({})));
                if js {
                    cx.tune(0.5, "heuristic");
                }
            }
            Some(t) if indexable => {
                let n = t.chars().count();
                if n > TITLE_MAX_CHARS {
                    cx.page(
                        &TITLE_LENGTH,
                        p,
                        format!("Title is long ({n} characters)"),
                        json!({"title": t, "length": n, "max": TITLE_MAX_CHARS}),
                    );
                } else if n < TITLE_MIN_CHARS {
                    cx.page(
                        &TITLE_LENGTH,
                        p,
                        format!("Title is short ({n} characters)"),
                        json!({"title": t, "length": n, "min": TITLE_MIN_CHARS}),
                    );
                }
            }
            _ => {}
        }
        if h.title_count > 1 {
            cx.page(
                &TITLE_MULTIPLE,
                p,
                format!("{} title elements", h.title_count),
                json!({"count": h.title_count}),
            );
        }
        if indexable {
            match h.meta_description.as_deref().map(str::trim) {
                None | Some("")
                    if p.rendered_html
                        .as_ref()
                        .and_then(|r| r.meta_description.as_deref())
                        .is_none_or(|d| d.trim().is_empty()) =>
                {
                    cx.page(
                        &META_DESC_MISSING,
                        p,
                        "Missing meta description",
                        raw(json!({})),
                    )
                }
                Some(d) if d.chars().count() > META_DESCRIPTION_MAX_CHARS => {
                    let n = d.chars().count();
                    cx.page(
                        &META_DESC_LONG,
                        p,
                        format!("Meta description is long ({n} characters)"),
                        json!({"length": n}),
                    );
                }
                _ => {}
            }
            let h1: Vec<&str> = h.h1s().collect();
            if h1.iter().all(|t| t.is_empty())
                && p.rendered_html
                    .as_ref()
                    .is_none_or(|r| r.h1s().all(|t| t.trim().is_empty()))
            {
                let title = if js {
                    "No H1 heading in the raw HTML (page appears to rely on JavaScript)"
                } else {
                    "Missing H1 heading"
                };
                cx.page(&H1_MISSING, p, title, raw(json!({"h1_count": h1.len()})));
                if js {
                    cx.tune(0.4, "heuristic");
                }
            } else if h1.len() > 1 {
                cx.page(
                    &H1_MULTIPLE,
                    p,
                    format!("{} H1 headings", h1.len()),
                    json!({"h1": h1}),
                );
            }
            if p.html.as_ref().map(|h| h.word_count).unwrap_or(0) < THIN_CONTENT_WORDS
                && p.rendered_html
                    .as_ref()
                    .is_none_or(|r| r.word_count < THIN_CONTENT_WORDS)
                && !cx.is_start(p)
            {
                let title = if js {
                    format!(
                        "Little text in the raw HTML ({} words; page appears to rely on JavaScript)",
                        h.word_count
                    )
                } else {
                    format!("Little text on the page ({} words)", h.word_count)
                };
                cx.page(
                    &THIN_CONTENT,
                    p,
                    title,
                    raw(json!({"word_count": h.word_count, "threshold": THIN_CONTENT_WORDS, "method": "Visible words in the raw HTML body. A low count alone is not proof of a problem."})),
                );
                if js {
                    cx.tune(0.25, "heuristic");
                }
            }
        }
        let mut prev = 0u8;
        for (level, text) in &h.headings {
            if prev > 0 && *level > prev + 1 {
                cx.page(
                    &HEADING_SKIP,
                    p,
                    format!("Heading jumps from H{prev} to H{level}"),
                    json!({"from": prev, "to": level, "heading": text}),
                );
                break;
            }
            prev = *level;
        }
        // Soft 404: 200 OK that reads like an error page.
        let title = h.title.as_deref().unwrap_or("").to_lowercase();
        let h1 = h.h1s().next().unwrap_or("").to_lowercase();
        let looks_missing = [
            "not found",
            "404",
            "page doesn't exist",
            "page does not exist",
            "no longer available",
        ]
        .iter()
        .any(|m| title.contains(m) || h1.contains(m));
        if looks_missing && h.word_count < 400 {
            cx.page(
                &SOFT_404,
                p,
                "Possible soft 404",
                json!({"title": h.title, "h1": h.h1s().next(), "word_count": h.word_count}),
            );
        }
    }
}

/// Compare a bounded browser render with the original response; this is not
/// evidence of what Google has indexed.
fn rendered_comparisons(cx: &mut Ctx<'_>) {
    for p in cx.ds.pages.iter().filter(|p| p.is_html_ok()) {
        let (Some(raw), Some(rendered)) = (&p.html, &p.rendered_html) else {
            continue;
        };
        let raw_h1: Vec<&str> = raw.h1s().take(5).collect();
        let rendered_h1: Vec<&str> = rendered.h1s().take(5).collect();
        let raw_links: HashSet<&str> = raw.links.iter().map(|l| l.href.as_str()).collect();
        let mut added_links: Vec<&str> = rendered
            .links
            .iter()
            .map(|l| l.href.as_str())
            .filter(|u| !raw_links.contains(u))
            .collect();
        added_links.sort_unstable();
        added_links.dedup();
        let mut changed = Vec::new();
        if raw.title != rendered.title {
            changed.push("title");
        }
        if raw.meta_description != rendered.meta_description {
            changed.push("meta description");
        }
        if raw_h1 != rendered_h1 {
            changed.push("H1 headings");
        }
        if raw.canonicals != rendered.canonicals {
            changed.push("canonical");
        }
        if raw.meta_robots != rendered.meta_robots {
            changed.push("robots directives");
        }
        if raw.word_count != rendered.word_count {
            changed.push("visible text");
        }
        if !added_links.is_empty() || raw.links.len() != rendered.links.len() {
            changed.push("links");
        }
        if changed.is_empty() {
            continue;
        }
        let added_count = added_links.len();
        added_links.truncate(10);
        cx.page(&JS_RENDER_DIFFERENCE, p, format!("JavaScript changed {}", changed.join(", ")), json!({
            "source": "raw_html_and_rendered_html", "changes": changed,
            "raw_title": raw.title, "rendered_title": rendered.title,
            "raw_description": raw.meta_description, "rendered_description": rendered.meta_description,
            "raw_h1": raw_h1, "rendered_h1": rendered_h1,
            "raw_canonicals": raw.canonicals, "rendered_canonicals": rendered.canonicals,
            "raw_robots": raw.meta_robots, "rendered_robots": rendered.meta_robots,
            "raw_word_count": raw.word_count, "rendered_word_count": rendered.word_count,
            "raw_link_count": raw.links.len(), "rendered_link_count": rendered.links.len(),
            "added_links": added_links, "added_link_count": added_count,
            "render_info": p.render_info,
            "note": "Limited isolated render: third-party and disallowed requests are blocked; compare in a browser before acting."
        }));
    }
}

fn duplicates(cx: &mut Ctx<'_>) {
    let idx: Vec<&PageInput> = cx.ds.pages.iter().filter(|p| p.indexable()).collect();
    let mut by_title: HashMap<String, (String, Vec<&PageInput>)> = HashMap::new();
    let mut by_desc: HashMap<String, (String, Vec<&PageInput>)> = HashMap::new();
    let mut by_hash: HashMap<&str, Vec<&PageInput>> = HashMap::new();
    for p in &idx {
        let h = p.html.as_ref().expect("indexable implies html");
        if let Some(t) = h.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            by_title
                .entry(t.to_lowercase())
                .or_insert_with(|| (t.to_string(), Vec::new()))
                .1
                .push(p);
        }
        if let Some(d) = h
            .meta_description
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
        {
            by_desc
                .entry(d.to_lowercase())
                .or_insert_with(|| (d.to_string(), Vec::new()))
                .1
                .push(p);
        }
        if let Some(c) = p.content_hash.as_deref() {
            if h.word_count >= 50 {
                by_hash.entry(c).or_default().push(p);
            }
        }
    }
    let groups = |cx: &mut Ctx<'_>,
                  groups: Vec<(Option<String>, Vec<&PageInput>)>,
                  rule: &Rule,
                  label: &str,
                  method: &str| {
        let mut groups: Vec<(Option<String>, Vec<&PageInput>)> =
            groups.into_iter().filter(|(_, g)| g.len() > 1).collect();
        for (_, g) in &mut groups {
            g.sort_by(|a, b| a.url.cmp(&b.url));
        }
        groups.sort_by(|a, b| a.1[0].url.cmp(&b.1[0].url));
        for (value, g) in groups {
            let urls: Vec<&str> = g.iter().take(GROUP_URLS).map(|o| o.url.as_str()).collect();
            for p in &g {
                let others: Vec<&str> = g
                    .iter()
                    .filter(|o| o.page_id != p.page_id)
                    .take(EXAMPLES)
                    .map(|o| o.url.as_str())
                    .collect();
                cx.page(
                    rule,
                    p,
                    format!("{label} shared with {} other page(s)", g.len() - 1),
                    json!({"group_size": g.len(), "value": value, "urls": urls, "other_urls": others, "method": method,
                        "language": p.html.as_ref().and_then(|h| h.lang.as_ref()), "canonical": p.canonical_abs,
                        "hreflang": p.html.as_ref().map(|h| &h.hreflang)}),
                );
            }
        }
    };
    groups(
        cx,
        by_title.into_values().map(|(v, g)| (Some(v), g)).collect(),
        &TITLE_DUPLICATE,
        "Title",
        "Exact match after trimming spaces, ignoring letter case.",
    );
    groups(
        cx,
        by_desc.into_values().map(|(v, g)| (Some(v), g)).collect(),
        &META_DESC_DUPLICATE,
        "Meta description",
        "Exact match after trimming spaces, ignoring letter case.",
    );
    let exact: Vec<(Option<String>, Vec<&PageInput>)> =
        by_hash.into_values().map(|g| (None, g)).collect();
    let exact_ids: HashSet<Uuid> = exact
        .iter()
        .filter(|(_, g)| g.len() > 1)
        .flat_map(|(_, g)| g.iter())
        .map(|p| p.page_id)
        .collect();
    groups(
        cx,
        exact,
        &DUPLICATE_CONTENT,
        "Content",
        "Identical visible text in the raw HTML (hash of the text, pages with 50+ words). Confidence: high that the text matches; whether to consolidate needs a person.",
    );

    // Near duplicates: SimHash within NEAR_DUPLICATE_BITS. Pigeonhole: two
    // hashes within 3 bits share at least one of four 16-bit bands.
    let hashed: Vec<(&PageInput, u64)> = idx
        .iter()
        .filter(|p| !exact_ids.contains(&p.page_id))
        .filter_map(|p| p.simhash.map(|h| (*p, h)))
        .collect();
    let mut near: HashMap<Uuid, Vec<&str>> = HashMap::new();
    let mut seen_pairs: HashSet<(usize, usize)> = HashSet::new();
    for band in 0..4 {
        let mut buckets: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, (_, h)) in hashed.iter().enumerate() {
            buckets
                .entry((h >> (band * 16)) & 0xffff)
                .or_default()
                .push(i);
        }
        for members in buckets.values().filter(|m| m.len() > 1 && m.len() < 200) {
            for (a_i, &a) in members.iter().enumerate() {
                for &b in &members[a_i + 1..] {
                    if !seen_pairs.insert((a, b)) {
                        continue;
                    }
                    let (pa, ha) = hashed[a];
                    let (pb, hb) = hashed[b];
                    if (ha ^ hb).count_ones() <= NEAR_DUPLICATE_BITS {
                        near.entry(pa.page_id).or_default().push(pb.url.as_str());
                        near.entry(pb.page_id).or_default().push(pa.url.as_str());
                    }
                }
            }
        }
    }
    let mut near: Vec<(Uuid, Vec<&str>)> = near.into_iter().collect();
    near.sort_by_key(|(id, _)| *id);
    for (id, mut others) in near {
        others.sort();
        others.dedup();
        let Some(p) = cx.by_id.get(&id).copied() else {
            continue;
        };
        let n = others.len();
        others.truncate(EXAMPLES);
        cx.page(
            &NEAR_DUPLICATE,
            p,
            format!("Nearly identical to {n} other page(s)"),
            json!({"similar_urls": others, "max_differing_bits": NEAR_DUPLICATE_BITS, "method": "SimHash of the visible raw-HTML text: at most 3 of 64 bits differ. Confidence: medium, an estimate; compare the pages before acting."}),
        );
    }
}

fn indexability(cx: &mut Ctx<'_>) {
    let failed = failed_destinations(cx);
    let pages: Vec<&PageInput> = cx.ds.pages.iter().collect();
    let mut robots_blocked: Vec<Value> = Vec::new();
    for p in pages {
        if p.state == "skipped" && p.skip_reason.as_deref() == Some("robots") {
            if cx.linked_from.contains_key(&p.page_id) {
                robots_blocked.push(json!(p.url));
            }
            continue;
        }
        if p.is_html_ok() && p.noindex() {
            if cx.is_start(p) {
                cx.page(&NOINDEX_HOME, p, "Start page is marked noindex", json!({"meta_robots": p.html.as_ref().map(|h| h.meta_robots.clone()), "x_robots_tag": p.x_robots_tag}));
            } else {
                let inlinks = cx.graph.inlinks_of(p.page_id).unwrap_or(0);
                if inlinks >= 3 || p.depth <= 1 || p.in_sitemap {
                    cx.page(&NOINDEX_SUSPECT, p, "Important-looking page is marked noindex", json!({"inlinks": inlinks, "depth": p.depth, "in_sitemap": p.in_sitemap, "meta_robots": p.html.as_ref().map(|h| h.meta_robots.clone()), "x_robots_tag": p.x_robots_tag}));
                }
            }
        }
        if let Some(h) = &p.html {
            let distinct: HashSet<&str> = h.canonicals.iter().map(String::as_str).collect();
            if distinct.len() > 1 {
                cx.page(
                    &CANONICAL_MULTIPLE,
                    p,
                    "Conflicting canonical URLs",
                    json!({"canonicals": h.canonicals}),
                );
            }
        }
        if p.is_html_ok() && p.canonicalised_away() {
            if let Some(target) = p
                .canonical_abs
                .as_deref()
                .and_then(|c| cx.by_url.get(c))
                .copied()
            {
                let bad = target.state == "done"
                    && (!target.redirects.is_empty()
                        || target.status != Some(200)
                        || target.noindex());
                let failed = target.state == "failed";
                if bad || failed {
                    cx.page(&CANONICAL_INVALID, p, "Canonical points to a non-indexable page", json!({"canonical": target.url, "target_status": target.status, "target_redirects_to": target.final_url, "target_noindex": target.noindex()}));
                }
            }
        }
        if p.in_sitemap && p.state != "queued" {
            if let Some((reason, root)) = sitemap_reason(p) {
                let mut ev = json!({
                    "reason": reason,
                    "sitemap": p.sitemap_url,
                    "status": p.status,
                    "final_url": p.final_url,
                    "canonical": p.canonical_abs,
                    "noindex": p.noindex(),
                });
                if let Some(rc) = root {
                    ev["destination_failure"] = json!(rc);
                    ev["persistence"] = json!(p.persistence().key());
                }
                if let Some(r) = recheck_evidence(p) {
                    ev["recheck"] = r;
                }
                if let Some(rule) = failed.get(&p.page_id) {
                    relate_to(&mut ev, rule, &p.url);
                }
                cx.page(
                    &SITEMAP_NON_INDEXABLE,
                    p,
                    format!("Sitemap lists a URL that is not indexable: {reason}"),
                    ev,
                );
            }
        }
        // Orphans and depth.
        if p.indexable() && !cx.is_start(p) {
            let inlinks = cx.graph.inlinks_of(p.page_id).unwrap_or(0);
            if p.in_sitemap && inlinks == 0 && !cx.linked_from.contains_key(&p.page_id) {
                cx.page(
                    &ORPHAN,
                    p,
                    "No incoming links found within crawled pages (listed in the sitemap)",
                    json!({"in_sitemap": true, "sitemap": p.sitemap_url, "internal_inlinks": 0, "crawl_complete": cx.ds.site.complete, "scope_note": "Counts links only on pages this crawl reached. Uncrawled pages or JavaScript may contain links."}),
                );
                if !cx.ds.site.complete {
                    cx.tune(0.4, "heuristic");
                }
            } else if let Some(depth) = cx
                .graph
                .depth_of(p.page_id)
                .filter(|d| *d > MAX_CLICK_DEPTH)
            {
                cx.page(
                    &DEEP_PAGE,
                    p,
                    format!("Page is {} clicks from the start page", depth),
                    json!({"depth": depth, "threshold": MAX_CLICK_DEPTH, "inlinks": inlinks}),
                );
            }
        }
    }
    if !robots_blocked.is_empty() {
        let n = robots_blocked.len();
        robots_blocked.truncate(25);
        cx.site(
            &ROBOTS_BLOCKED_LINKED,
            "robots_blocked",
            format!("{n} linked URL(s) blocked by robots.txt"),
            json!({"count": n, "examples": robots_blocked}),
        );
    }
}

/// Why a sitemap URL is not indexable, and the kind of failure when it is a
/// failure of the page itself.
fn sitemap_reason(p: &PageInput) -> Option<(String, Option<&'static str>)> {
    if p.state == "skipped" {
        return Some(match p.skip_reason.as_deref() {
            Some("robots") => ("blocked by robots.txt".into(), None),
            Some(r) => (format!("not crawled ({r})"), None),
            None => ("not crawled".into(), None),
        });
    }
    if !p.redirects.is_empty() {
        return Some((
            format!(
                "redirects (HTTP {}) to {}",
                p.redirects[0].status,
                p.final_url.as_deref().unwrap_or("another URL")
            ),
            None,
        ));
    }
    match (p.status, p.error_kind.as_deref()) {
        (Some(s), _) if s >= 500 => {
            return Some((format!("server error (HTTP {s})"), Some("server_error")))
        }
        (Some(s), _) if s != 200 => return Some((format!("HTTP {s}"), None)),
        (None, kind) => {
            return Some((
                format!("could not be fetched ({})", kind.unwrap_or("unknown error")),
                Some("fetch_failed"),
            ))
        }
        _ => {}
    }
    if !p.is_html_ok() {
        return None;
    }
    if p.noindex() {
        let wher = if p.html.as_ref().map(|h| h.noindex()).unwrap_or(false) {
            "meta robots"
        } else {
            "X-Robots-Tag header"
        };
        return Some((format!("marked noindex ({wher})"), None));
    }
    if p.canonicalised_away() {
        return Some((
            format!(
                "canonical points to {}",
                p.canonical_abs.as_deref().unwrap_or("another URL")
            ),
            None,
        ));
    }
    None
}

fn valid_hreflang(code: &str) -> bool {
    if code == "x-default" {
        return true;
    }
    let parts: Vec<&str> = code.split('-').collect();
    let lang_ok = |s: &str| (2..=3).contains(&s.len()) && s.chars().all(|c| c.is_ascii_lowercase());
    let script_ok = |s: &str| s.len() == 4 && s.chars().all(|c| c.is_ascii_alphabetic());
    let region_ok = |s: &str| {
        (s.len() == 2 && s.chars().all(|c| c.is_ascii_alphabetic()))
            || (s.len() == 3 && s.chars().all(|c| c.is_ascii_digit()))
    };
    match parts.as_slice() {
        [l] => lang_ok(l),
        [l, r] => lang_ok(l) && (region_ok(r) || script_ok(r)),
        [l, s, r] => lang_ok(l) && script_ok(s) && region_ok(r),
        _ => false,
    }
}

fn hreflang(cx: &mut Ctx<'_>) {
    let base_of = |p: &PageInput| url::Url::parse(&p.url).ok();
    // page url -> set of alternate urls it declares
    let mut declared: HashMap<&str, HashSet<String>> = HashMap::new();
    let pages: Vec<&PageInput> = cx.ds.pages.iter().filter(|p| p.is_html_ok()).collect();
    let mut resolved: Vec<(&PageInput, Vec<(String, String)>)> = Vec::new();
    for p in &pages {
        let h = p.html.as_ref().expect("html ok");
        if h.hreflang.is_empty() {
            continue;
        }
        let Some(base) = base_of(p) else { continue };
        let alts: Vec<(String, String)> = h
            .hreflang
            .iter()
            .filter_map(|x| {
                base.join(&x.href)
                    .ok()
                    .map(|u| (x.lang.clone(), u.to_string()))
            })
            .collect();
        declared.insert(
            p.url.as_str(),
            alts.iter().map(|(_, u)| u.clone()).collect(),
        );
        resolved.push((p, alts));
    }
    for (p, alts) in resolved {
        let invalid: Vec<&str> = alts
            .iter()
            .map(|(l, _)| l.as_str())
            .filter(|l| !valid_hreflang(l))
            .collect();
        if !invalid.is_empty() {
            cx.page(
                &HREFLANG_INVALID,
                p,
                "Invalid hreflang code(s)",
                json!({"codes": invalid}),
            );
        }
        if !alts
            .iter()
            .any(|(_, u)| u == &p.url || Some(u) == p.final_url.as_ref())
        {
            cx.page(
                &HREFLANG_SELF,
                p,
                "hreflang set without a self-reference",
                json!({"alternates": alts.len()}),
            );
        }
        let mut missing_return = Vec::new();
        let mut bad_targets = Vec::new();
        for (lang, u) in &alts {
            if u == &p.url {
                continue;
            }
            let Some(t) = cx.by_url.get(u.as_str()).copied() else {
                continue;
            };
            if t.state == "done" && !t.indexable() {
                bad_targets.push(json!({"lang": lang, "url": u, "status": t.status}));
            } else if t.indexable()
                && !declared
                    .get(t.url.as_str())
                    .map(|s| s.contains(&p.url))
                    .unwrap_or(false)
            {
                missing_return.push(json!({"lang": lang, "url": u}));
            }
        }
        if !missing_return.is_empty() {
            cx.page(
                &HREFLANG_RETURN,
                p,
                format!("{} alternate(s) do not link back", missing_return.len()),
                json!({"alternates": missing_return}),
            );
        }
        if !bad_targets.is_empty() {
            cx.page(
                &HREFLANG_TARGET,
                p,
                "hreflang points to non-indexable pages",
                json!({"targets": bad_targets}),
            );
        }
    }
}

fn page_level(cx: &mut Ctx<'_>) {
    let pages: Vec<&PageInput> = cx.ds.pages.iter().filter(|p| p.is_html_ok()).collect();
    for p in pages {
        let h = p.html.as_ref().expect("html ok");
        if p.url.starts_with("https://") {
            let insecure: Vec<&str> = h
                .resources
                .iter()
                .map(String::as_str)
                .filter(|r| r.starts_with("http://"))
                .take(25)
                .collect();
            if !insecure.is_empty() {
                cx.page(
                    &MIXED_CONTENT,
                    p,
                    format!("{} insecure resource(s) on an HTTPS page", insecure.len()),
                    json!({"resources": insecure}),
                );
            }
        }
        let invalid: Vec<&Option<String>> = h
            .structured_data
            .iter()
            .filter(|s| !s.valid)
            .map(|s| &s.error)
            .collect();
        if !invalid.is_empty() {
            cx.page(
                &SD_INVALID,
                p,
                format!("{} invalid JSON-LD block(s)", invalid.len()),
                json!({"errors": invalid}),
            );
        }
        if cx.is_start(p)
            && !h
                .structured_data
                .iter()
                .flat_map(|s| s.types.iter())
                .any(|t| {
                    matches!(
                        t.as_str(),
                        "Organization" | "WebSite" | "LocalBusiness" | "Corporation"
                    )
                })
        {
            cx.page(&SD_SITE_IDENTITY, p, "No Organization/WebSite structured data on the start page", json!({"types_found": h.structured_data.iter().flat_map(|s| s.types.clone()).collect::<Vec<_>>()}));
        }
        match h.viewport.as_deref() {
            None => cx.page(&VIEWPORT_MISSING, p, "No viewport meta tag", json!({})),
            Some(v) => {
                let v = v.to_ascii_lowercase().replace(' ', "");
                if v.contains("user-scalable=no")
                    || v.contains("user-scalable=0")
                    || v.contains("maximum-scale=1,")
                    || v.ends_with("maximum-scale=1")
                    || v.contains("maximum-scale=1.0")
                {
                    cx.page(
                        &VIEWPORT_ZOOM,
                        p,
                        "Viewport disables zoom",
                        json!({"viewport": h.viewport}),
                    );
                }
            }
        }
        let no_alt: Vec<&str> = h
            .images
            .iter()
            .filter(|i| i.alt.is_none())
            .map(|i| i.src.as_str())
            .take(25)
            .collect();
        if !no_alt.is_empty() {
            let n = h.images.iter().filter(|i| i.alt.is_none()).count();
            cx.page(
                &IMG_ALT,
                p,
                format!("{n} image(s) without alt attribute"),
                json!({"count": n, "images": no_alt}),
            );
        }
        let no_size = |i: &&seo_crawler::html::ImageOut| {
            (i.width.is_none() || i.height.is_none()) && !i.style_reserves_space
        };
        let no_dim: Vec<Value> = h
            .images
            .iter()
            .filter(no_size)
            .take(25)
            .map(|i| json!({"src":i.src,"class":i.class}))
            .collect();
        if !no_dim.is_empty() {
            let n = h.images.iter().filter(no_size).count();
            cx.page(
                &IMG_DIMENSIONS,
                p,
                format!("{n} image(s) need a reserved-space check"),
                json!({"count": n, "images": no_dim, "page": p.url, "method": "Checked width/height attributes and inline style (aspect-ratio, or width and height). Stylesheet rules were not checked."}),
            );
        }
        if h.lang.is_none() {
            cx.page(&HTML_LANG, p, "No lang attribute on <html>", json!({}));
        }
        if let Ok(base) = url::Url::parse(&p.url) {
            let mut broken = Vec::new();
            for (rel, href) in [("next", &h.rel_next), ("prev", &h.rel_prev)] {
                let Some(href) = href else { continue };
                let Ok(u) = base.join(href) else { continue };
                if let Some(t) = cx.by_url.get(u.as_str()) {
                    if t.state != "queued" && t.state != "skipped" && t.status != Some(200) {
                        broken.push(json!({"rel": rel, "url": u.as_str(), "status": t.status}));
                    }
                }
            }
            if !broken.is_empty() {
                cx.page(
                    &PAGINATION,
                    p,
                    "Pagination link(s) point to failing pages",
                    json!({"links": broken}),
                );
            }
        }
        if cx.is_start(p) && p.url.starts_with("https://") {
            let mut missing = Vec::new();
            if !p.headers.contains_key("strict-transport-security") {
                missing.push("Strict-Transport-Security");
            }
            if !p.headers.contains_key("x-content-type-options") {
                missing.push("X-Content-Type-Options");
            }
            let csp = p
                .headers
                .get("content-security-policy")
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            if !p.headers.contains_key("x-frame-options") && !csp.contains("frame-ancestors") {
                missing.push("X-Frame-Options or CSP frame-ancestors");
            }
            if !missing.is_empty() {
                cx.site(
                    &SECURITY_HEADERS,
                    "security_headers",
                    format!("{} recommended security header(s) missing", missing.len()),
                    json!({"missing": missing, "checked_url": p.url}),
                );
            }
        }
    }
}

fn site_level(cx: &mut Ctx<'_>) {
    let site = &cx.ds.site;
    match site.robots_status.as_str() {
        "unavailable" => cx.site(
            &ROBOTS_UNAVAILABLE,
            "robots_unavailable",
            "robots.txt is unavailable",
            json!({"start_url": site.start_url}),
        ),
        _ if site.robots_blocks_start => cx.site(
            &ROBOTS_BLOCKS_SITE,
            "robots_blocks_start",
            "robots.txt blocks the start page",
            json!({"start_url": site.start_url}),
        ),
        _ => {}
    }
    if site.sitemaps.is_empty() && site.robots_status != "unavailable" {
        cx.site(
            &SITEMAP_MISSING,
            "sitemap_missing",
            "No XML sitemap found",
            json!({"checked": ["robots.txt Sitemap: lines", "/sitemap.xml"]}),
        );
    }
    let failing: Vec<Value> = site
        .sitemaps
        .iter()
        .filter(|s| !s.ok)
        .map(|s| json!({"url": s.url, "error": s.error}))
        .collect();
    for f in failing {
        let url = f["url"].as_str().unwrap_or_default().to_string();
        cx.site(
            &SITEMAP_ERROR,
            &format!("sitemap:{url}"),
            "Sitemap could not be read",
            f,
        );
    }
    if site.http_redirects_to_https == Some(false) {
        cx.site(
            &HTTP_NOT_REDIRECTED,
            "http_not_redirected",
            "http:// does not redirect to https://",
            json!({"start_url": site.start_url}),
        );
    }
    let mut params: Vec<(&String, &u64)> = site
        .dropped_params
        .iter()
        .filter(|(_, n)| **n >= 20)
        .collect();
    params.sort_by(|a, b| b.1.cmp(a.1));
    if !params.is_empty() {
        let list: Vec<Value> = params
            .iter()
            .take(20)
            .map(|(k, n)| json!({"param": k, "occurrences": n}))
            .collect();
        cx.site(
            &PARAM_DUPLICATION,
            "parameter_duplication",
            "Query parameters create duplicate URL variants",
            json!({"params": list}),
        );
    }
    if site.trap_skips > 0 {
        cx.site(
            &TRAPS,
            "traps",
            format!("{} likely crawl-trap URL(s) skipped", site.trap_skips),
            json!({"skipped": site.trap_skips}),
        );
    }
    let fetched: Vec<&PageInput> = cx
        .ds
        .pages
        .iter()
        .filter(|p| p.state == "done" || p.state == "failed")
        .collect();
    if fetched.len() >= 20 {
        let wasted = fetched.iter().filter(|p| !p.indexable()).count();
        let share = wasted as f64 / fetched.len() as f64;
        if share > 0.25 {
            let sev = if fetched.len() < 1000 {
                "low"
            } else {
                "medium"
            };
            cx.site(&BUDGET_WASTE, "budget_waste", format!("{:.0}% of crawled URLs are not indexable", share * 100.0), json!({"crawled": fetched.len(), "not_indexable": wasted, "share": (share * 1000.0).round() / 1000.0}));
            if let Some(last) = cx.issues.last_mut() {
                last.severity = sev;
            }
        }
    }
}

fn regressions(cx: &mut Ctx<'_>) {
    let failed = failed_destinations(cx);
    let pages: Vec<&PageInput> = cx.ds.pages.iter().collect();
    for p in pages {
        let Some(prev) = &p.previous else { continue };
        if p.is_html_ok() && p.noindex() && !prev.noindex && prev.status == Some(200) {
            cx.page(
                &REGRESSION_NOINDEX,
                p,
                "Page became noindex since the previous crawl",
                json!({"previous_status": prev.status}),
            );
        }
        if prev.status == Some(200) && p.status.map(|s| s >= 400).unwrap_or(false) {
            let mut ev = json!({"previous_status": 200, "status": p.status});
            if let Some(r) = recheck_evidence(p) {
                ev["recheck"] = r;
            }
            if let Some(rule) = failed.get(&p.page_id) {
                relate_to(&mut ev, rule, &p.url);
            }
            cx.page(
                &REGRESSION_STATUS,
                p,
                format!("Page now returns {}", p.status.unwrap_or(0)),
                ev,
            );
        }
        if p.is_html_ok() && prev.canonical.is_some() && prev.canonical != p.canonical_abs {
            cx.page(
                &REGRESSION_CANONICAL,
                p,
                "Canonical URL changed",
                json!({"previous": prev.canonical, "current": p.canonical_abs}),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hreflang_codes() {
        for ok in [
            "en",
            "en-gb",
            "sw-tz",
            "zh-hant",
            "zh-hant-tw",
            "es-419",
            "x-default",
        ] {
            assert!(valid_hreflang(ok), "{ok}");
        }
        for bad in ["english", "en_gb", "e", "en-gbr1", ""] {
            assert!(!valid_hreflang(bad), "{bad}");
        }
    }

    #[test]
    fn broken_status_rules() {
        assert!(is_broken(Some(404), None));
        assert!(is_broken(Some(500), None));
        assert!(!is_broken(Some(403), None));
        assert!(!is_broken(Some(429), None));
        assert!(!is_broken(Some(200), None));
        assert!(is_broken(None, Some("dns")));
        assert!(!is_broken(None, Some("timeout")));
    }
}

/// Generic, page-independent name of each rule, for grouped views (a
/// finding's own title carries page-specific details such as counts).
pub const RULE_NAMES: &[(&str, &str)] = &[
    ("canonical.conflict", "Conflicting canonical tags"),
    (
        "canonical.invalid_target",
        "Canonical points to a URL that is not indexable",
    ),
    ("content.duplicate", "Duplicate page content"),
    (
        "content.possible_placeholder",
        "Possible empty or placeholder page",
    ),
    ("content.near_duplicate", "Near-duplicate page content"),
    (
        "content.soft_404",
        "Page looks like an error page but returns 200 (soft 404)",
    ),
    ("content.thin", "Thin content"),
    ("crawl.budget_waste", "Crawl budget spent on low-value URLs"),
    ("crawl.trap_suspected", "Possible crawl trap"),
    ("headings.h1_missing", "Missing H1 heading"),
    ("headings.h1_multiple", "Several H1 headings"),
    ("headings.skipped_level", "Heading levels skipped"),
    ("hreflang.invalid_code", "Invalid hreflang language code"),
    ("hreflang.missing_return", "hreflang without a return link"),
    (
        "hreflang.missing_self",
        "hreflang set without a self-reference",
    ),
    (
        "hreflang.target_not_indexable",
        "hreflang points to a URL that is not indexable",
    ),
    ("html.lang_missing", "Missing language attribute"),
    (
        "javascript.rendered_difference",
        "JavaScript changes page content",
    ),
    (
        "http.rate_limit_recovered",
        "Crawler rate-limited, then recovered",
    ),
    ("http.client_error", "Pages returning 4xx errors"),
    ("http.fetch_failed", "Pages that could not be fetched"),
    (
        "http.intermittent_error",
        "Pages that failed once and worked on retry",
    ),
    (
        "http.rate_limited",
        "Crawler rate-limited by the server (429)",
    ),
    (
        "performance.slow_server_response",
        "Slow server response time",
    ),
    ("http.server_error", "Pages returning 5xx server errors"),
    ("images.broken", "Broken images"),
    ("images.missing_alt", "Images without alt text"),
    (
        "images.missing_dimensions",
        "Images to check for reserved space",
    ),
    (
        "indexability.homepage_noindex",
        "Home page is marked noindex",
    ),
    (
        "indexability.noindex_linked",
        "Important-looking pages marked noindex",
    ),
    ("links.broken_external", "Broken links to other websites"),
    ("links.broken_internal", "Broken internal links"),
    ("links.click_depth", "Pages buried deep in the site"),
    ("links.nofollow_internal", "Internal links marked nofollow"),
    (
        "links.orphan",
        "No incoming links found within crawled pages",
    ),
    ("links.to_redirect", "Internal links pointing at redirects"),
    ("meta_description.duplicate", "Duplicate meta descriptions"),
    (
        "meta_description.length",
        "Meta description too short or too long",
    ),
    ("meta_description.missing", "Missing meta description"),
    ("mobile.viewport_missing", "No viewport meta tag"),
    ("mobile.zoom_disabled", "Zoom disabled on mobile"),
    ("pagination.broken", "Broken pagination links"),
    ("redirects.chain", "Redirect chains"),
    ("redirects.loop", "Redirect loops"),
    (
        "regression.canonical_changed",
        "Canonical changed since the last crawl",
    ),
    (
        "regression.noindex_added",
        "Noindex added since the last crawl",
    ),
    ("regression.page_broken", "Page broke since the last crawl"),
    ("robots.blocked_linked", "Linked URLs blocked by robots.txt"),
    ("robots.blocks_start", "robots.txt blocks the start page"),
    ("robots.unavailable", "robots.txt unavailable"),
    ("security.headers", "Missing security headers"),
    (
        "security.http_not_redirected",
        "HTTP not redirected to HTTPS",
    ),
    ("security.mixed_content", "Mixed content on HTTPS pages"),
    ("sitemap.fetch_error", "Sitemap cannot be fetched or parsed"),
    ("sitemap.missing", "No XML sitemap"),
    (
        "sitemap.non_indexable_url",
        "Sitemap lists non-indexable URLs",
    ),
    ("structured_data.invalid", "Invalid structured data"),
    (
        "structured_data.missing_site_identity",
        "No Organization or WebSite structured data",
    ),
    ("title.duplicate", "Duplicate titles"),
    ("title.length", "Title too short or too long"),
    ("title.missing", "Missing title"),
    ("title.multiple", "Several title tags"),
    (
        "urls.parameter_duplication",
        "Same page reachable through URL parameters",
    ),
];

pub fn rule_name(rule_id: &str) -> Option<&'static str> {
    RULE_NAMES
        .iter()
        .find(|(id, _)| *id == rule_id)
        .map(|(_, n)| *n)
}

/// Readable label of a finding category.
pub fn category_label(category: &str) -> String {
    let s = category.replace('_', " ");
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => s,
    }
}

#[cfg(test)]
mod name_tests {
    #[test]
    fn every_rule_has_a_name() {
        let src = include_str!("rules.rs");
        let ids: std::collections::BTreeSet<&str> = src
            .split("rule!(")
            .skip(1)
            .filter_map(|chunk| chunk.split('"').nth(1))
            .filter(|id| {
                id.contains('.')
                    && id.chars().all(|c| {
                        c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '.'
                    })
            })
            .collect();
        assert!(ids.len() >= 50, "{ids:?}");
        for id in ids {
            assert!(super::rule_name(id).is_some(), "missing name for {id}");
        }
    }
}
