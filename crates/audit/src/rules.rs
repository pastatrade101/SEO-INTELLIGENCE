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
use crate::model::{Dataset, Issue, PageInput};

/// Click depth above which a page counts as hard to reach.
pub const MAX_CLICK_DEPTH: u32 = 3;
pub const TITLE_MAX_CHARS: usize = 60;
pub const TITLE_MIN_CHARS: usize = 10;
pub const META_DESCRIPTION_MAX_CHARS: usize = 160;
pub const THIN_CONTENT_WORDS: u32 = 100;
pub const NEAR_DUPLICATE_BITS: u32 = 3;
const EXAMPLES: usize = 10;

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

rule!(HTTP_4XX, "http.client_error", "availability", "high", 1.0, "error", "low",
    "Visitors and search engines following internal links reach an error page; link equity is lost.",
    "Restore the page, or redirect the URL (301) to the closest equivalent page, and update internal links to point to the final URL.");
rule!(HTTP_5XX, "http.server_error", "availability", "high", 0.9, "error", "medium",
    "Server errors stop search engines from indexing the page; repeated errors reduce crawling of the site.",
    "Check the server or application logs for this URL and fix the error. If it is intermittent, monitor it with an HTTP monitor.");
rule!(FETCH_FAILED, "http.fetch_failed", "availability", "medium", 0.6, "heuristic", "medium",
    "The page could not be fetched at all (timeout or connection failure); it may be unavailable to visitors too.",
    "Open the URL yourself. If it is slow or unreachable, check hosting capacity, firewalls or bot protection that may block legitimate crawlers.");
rule!(
    BROKEN_INTERNAL,
    "links.broken_internal",
    "links",
    "medium",
    1.0,
    "error",
    "low",
    "Links on this page lead visitors to error pages.",
    "Edit the links listed in the evidence so they point to working pages."
);
rule!(BROKEN_EXTERNAL, "links.broken_external", "links", "low", 0.8, "heuristic", "low",
    "Links to dead external pages hurt user trust. Some sites block automated checks, so confirm before editing.",
    "Open each listed external link; update or remove the ones that are really gone.");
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
    "Pages sharing a title compete with each other and are hard to tell apart in results.",
    "Give each listed page a title that describes what makes it different."
);
rule!(TITLE_LENGTH, "title.length", "content", "low", 0.6, "heuristic", "low",
    "Very long titles are cut off in results; very short ones rarely describe the page well. Display limits are approximate.",
    "Aim for a title of roughly 30-60 characters with the main topic first.");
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
    "Search engines then pick a snippet themselves, which may not sell the page well.",
    "Write a meta description (about 120-160 characters) that summarises the page and invites the click.");
rule!(
    META_DESC_DUPLICATE,
    "meta_description.duplicate",
    "content",
    "low",
    0.9,
    "best_practice",
    "low",
    "Identical descriptions make different pages look the same in results.",
    "Write a distinct description for each listed page."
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
    "A main heading tells visitors and search engines what the page is about.",
    "Add one <h1> that states the page's main topic."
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
    "These pages have identical text. Search engines pick one version and may not show the others.",
    "Merge the pages, or mark the preferred version with rel=canonical on the duplicates."
);
rule!(
    NEAR_DUPLICATE,
    "content.near_duplicate",
    "content",
    "low",
    0.6,
    "heuristic",
    "medium",
    "These pages are nearly identical, which can split visibility between them.",
    "Make each page clearly distinct, or consolidate them and redirect the extra URLs."
);
rule!(THIN_CONTENT, "content.thin", "content", "low", 0.5, "heuristic", "medium",
    "Very little text: the page may not answer the visitor's question well. Some pages (contact, forms) are short by nature.",
    "If the page should rank, expand it with useful, specific information.");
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
rule!(ORPHAN, "links.orphan", "links", "medium", 0.8, "best_practice", "low",
    "This page is in the sitemap but no crawled page links to it, so visitors cannot find it by browsing.",
    "Link to it from relevant pages (see the internal link opportunities), or remove it from the sitemap if it is obsolete.");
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
    "Missing security headers make the site easier to attack (clickjacking, MIME sniffing, protocol downgrade).",
    "Add the missing headers listed in the evidence at the web server or CDN.");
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
    "Images without width and height make the layout jump while loading (Cumulative Layout Shift).",
    "Set width and height attributes (or CSS aspect-ratio) on the listed images."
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
    "The sitemap lists a URL that is not indexable (error, redirect, noindex or canonicalised elsewhere), which wastes crawl budget and sends mixed signals.",
    "List only final, indexable URLs in the sitemap.");
rule!(PARAM_DUPLICATION, "urls.parameter_duplication", "crawl_efficiency", "info", 0.6, "heuristic", "medium",
    "Links carry query parameters that create many URL variants of the same content.",
    "Use clean URLs in internal links. If a parameter does change the content, add it to the website's keep_query_params setting so it is crawled.");
rule!(BUDGET_WASTE, "crawl.budget_waste", "crawl_efficiency", "medium", 0.7, "heuristic", "medium",
    "A large share of crawled URLs are redirects, errors or non-indexable pages, which wastes search engine crawl budget.",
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
        evidence: Value,
    ) {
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
    availability(&mut cx);
    links(&mut cx);
    redirects(&mut cx);
    content(&mut cx);
    duplicates(&mut cx);
    indexability(&mut cx);
    hreflang(&mut cx);
    page_level(&mut cx);
    site_level(&mut cx);
    regressions(&mut cx);
    cx.issues
}

fn availability(cx: &mut Ctx<'_>) {
    let pages: Vec<&PageInput> = cx.ds.pages.iter().collect();
    for p in pages {
        if p.state == "skipped" || p.state == "queued" {
            continue;
        }
        match (p.status, p.error_kind.as_deref()) {
            (Some(s), _) if (400..500).contains(&s) => {
                let ev = json!({"status": s, "linked_from": cx.sources(p.page_id), "in_sitemap": p.in_sitemap});
                cx.page(&HTTP_4XX, p, format!("Page returns HTTP {s}"), ev);
            }
            (Some(s), _) if s >= 500 => {
                let ev = json!({"status": s, "linked_from": cx.sources(p.page_id)});
                let sev = if cx.is_start(p) { "critical" } else { "high" };
                cx.page_sev(&HTTP_5XX, sev, p, format!("Page returns HTTP {s}"), ev);
            }
            (None, Some(kind))
                if kind != "redirect_loop" && kind != "too_many_redirects" && kind != "blocked" =>
            {
                let ev = json!({"error": kind, "linked_from": cx.sources(p.page_id)});
                cx.page(&FETCH_FAILED, p, "Page could not be fetched", ev);
            }
            _ => {}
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
            let Some(t) = l.to_page.and_then(|t| cx.by_id.get(&t)) else {
                continue;
            };
            if is_broken(t.status, t.error_kind.as_deref()) && t.state != "skipped" {
                broken_internal.entry(l.from).or_default().push(
                    json!({"url": t.url, "status": t.status, "error": t.error_kind, "anchor": l.anchor}),
                );
            } else if !t.redirects.is_empty() {
                to_redirects
                    .entry(l.from)
                    .or_default()
                    .push(json!({"url": t.url, "redirects_to": t.final_url}));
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
    let emit = |cx: &mut Ctx<'_>, map: HashMap<Uuid, Vec<Value>>, rule: &Rule, what: &str| {
        let mut entries: Vec<(Uuid, Vec<Value>)> = map.into_iter().collect();
        entries.sort_by_key(|(id, _)| *id);
        for (from, mut list) in entries {
            list.dedup();
            let Some(p) = cx.by_id.get(&from).copied() else {
                continue;
            };
            let n = list.len();
            list.truncate(25);
            cx.page(
                rule,
                p,
                format!("{n} {what}"),
                json!({"count": n, "items": list}),
            );
        }
    };
    emit(
        cx,
        broken_internal,
        &BROKEN_INTERNAL,
        "broken internal link(s) on this page",
    );
    emit(
        cx,
        broken_ext,
        &BROKEN_EXTERNAL,
        "broken external link(s) on this page",
    );
    emit(
        cx,
        broken_img,
        &BROKEN_IMAGE,
        "broken image(s) on this page",
    );
    emit(
        cx,
        to_redirects,
        &LINK_TO_REDIRECT,
        "internal link(s) pointing at redirects",
    );
    emit(
        cx,
        nofollow,
        &NOFOLLOW_INTERNAL,
        "internal link(s) marked nofollow",
    );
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
        match h.title.as_deref().map(str::trim) {
            None | Some("") if indexable => {
                cx.page(&TITLE_MISSING, p, "Missing page title", json!({}))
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
                None | Some("") => {
                    cx.page(&META_DESC_MISSING, p, "Missing meta description", json!({}))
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
            if h1.iter().all(|t| t.is_empty()) {
                cx.page(
                    &H1_MISSING,
                    p,
                    "Missing H1 heading",
                    json!({"h1_count": h1.len()}),
                );
            } else if h1.len() > 1 {
                cx.page(
                    &H1_MULTIPLE,
                    p,
                    format!("{} H1 headings", h1.len()),
                    json!({"h1": h1}),
                );
            }
            if p.html.as_ref().map(|h| h.word_count).unwrap_or(0) < THIN_CONTENT_WORDS
                && !cx.is_start(p)
            {
                cx.page(
                    &THIN_CONTENT,
                    p,
                    format!("Thin content ({} words)", h.word_count),
                    json!({"word_count": h.word_count, "threshold": THIN_CONTENT_WORDS}),
                );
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

fn duplicates(cx: &mut Ctx<'_>) {
    let idx: Vec<&PageInput> = cx.ds.pages.iter().filter(|p| p.indexable()).collect();
    let mut by_title: HashMap<String, Vec<&PageInput>> = HashMap::new();
    let mut by_desc: HashMap<String, Vec<&PageInput>> = HashMap::new();
    let mut by_hash: HashMap<&str, Vec<&PageInput>> = HashMap::new();
    for p in &idx {
        let h = p.html.as_ref().expect("indexable implies html");
        if let Some(t) = h
            .title
            .as_deref()
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty())
        {
            by_title.entry(t).or_default().push(p);
        }
        if let Some(d) = h
            .meta_description
            .as_deref()
            .map(|t| t.trim().to_lowercase())
            .filter(|t| !t.is_empty())
        {
            by_desc.entry(d).or_default().push(p);
        }
        if let Some(c) = p.content_hash.as_deref() {
            if h.word_count >= 50 {
                by_hash.entry(c).or_default().push(p);
            }
        }
    }
    let groups = |cx: &mut Ctx<'_>, groups: Vec<Vec<&PageInput>>, rule: &Rule, label: &str| {
        for g in groups.into_iter().filter(|g| g.len() > 1) {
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
                    json!({"group_size": g.len(), "other_urls": others}),
                );
            }
        }
    };
    groups(
        cx,
        by_title.into_values().collect(),
        &TITLE_DUPLICATE,
        "Title",
    );
    groups(
        cx,
        by_desc.into_values().collect(),
        &META_DESC_DUPLICATE,
        "Meta description",
    );
    let exact: Vec<Vec<&PageInput>> = by_hash.into_values().collect();
    let exact_ids: HashSet<Uuid> = exact
        .iter()
        .filter(|g| g.len() > 1)
        .flatten()
        .map(|p| p.page_id)
        .collect();
    groups(cx, exact, &DUPLICATE_CONTENT, "Content");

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
            json!({"similar_urls": others, "max_differing_bits": NEAR_DUPLICATE_BITS}),
        );
    }
}

fn indexability(cx: &mut Ctx<'_>) {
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
            let reason = if p.state == "skipped" {
                p.skip_reason.clone().map(|r| format!("skipped: {r}"))
            } else if !p.redirects.is_empty() {
                Some("redirects".into())
            } else if p.status.map(|s| s != 200).unwrap_or(true) {
                Some(format!(
                    "status {}",
                    p.status
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| "none".into())
                ))
            } else if p.noindex() {
                Some("noindex".into())
            } else if p.canonicalised_away() {
                Some("canonicalised to another URL".into())
            } else {
                None
            };
            if let Some(r) = reason {
                cx.page(
                    &SITEMAP_NON_INDEXABLE,
                    p,
                    "Sitemap lists a non-indexable URL",
                    json!({"reason": r, "final_url": p.final_url, "canonical": p.canonical_abs}),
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
                    "Orphan page (only reachable from the sitemap)",
                    json!({"in_sitemap": true, "internal_inlinks": 0}),
                );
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
        let no_dim: Vec<&str> = h
            .images
            .iter()
            .filter(|i| i.width.is_none() || i.height.is_none())
            .map(|i| i.src.as_str())
            .take(25)
            .collect();
        if !no_dim.is_empty() {
            let n = h
                .images
                .iter()
                .filter(|i| i.width.is_none() || i.height.is_none())
                .count();
            cx.page(
                &IMG_DIMENSIONS,
                p,
                format!("{n} image(s) without width/height"),
                json!({"count": n, "images": no_dim}),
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
            cx.site(&BUDGET_WASTE, "budget_waste", format!("{:.0}% of crawled URLs are not indexable", share * 100.0), json!({"crawled": fetched.len(), "not_indexable": wasted, "share": (share * 1000.0).round() / 1000.0}));
        }
    }
}

fn regressions(cx: &mut Ctx<'_>) {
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
            cx.page(
                &REGRESSION_STATUS,
                p,
                format!("Page now returns {}", p.status.unwrap_or(0)),
                json!({"previous_status": 200, "status": p.status}),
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
    ("http.client_error", "Pages returning 4xx errors"),
    ("http.fetch_failed", "Pages that could not be fetched"),
    ("http.server_error", "Pages returning 5xx server errors"),
    ("images.broken", "Broken images"),
    ("images.missing_alt", "Images without alt text"),
    (
        "images.missing_dimensions",
        "Images without width and height",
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
    ("links.orphan", "Orphan pages (no internal links in)"),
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
