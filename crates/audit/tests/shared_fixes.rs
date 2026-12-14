//! The three shared fixes on synthetic fixtures: the sequential recheck of
//! failed pages, possible empty or placeholder pages, and findings related
//! to the same failing destination. Nothing here touches the network.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::HashMap;

use seo_audit::placeholder::{self, Verdict};
use seo_audit::{
    audit, Dataset, Issue, LinkInput, Observation, PageInput, PreviousState, Recheck, SiteInput,
};
use seo_crawler::html::extract;
use uuid::Uuid;

const BASE: &str = "https://fixture.example";

fn obs(status: Option<u16>, error: Option<&str>) -> Observation {
    Observation {
        at: Some("2026-12-14T09:00:00Z".into()),
        status,
        error: error.map(String::from),
        ms: Some(900),
        ..Default::default()
    }
}

fn html_page(path: &str, html: &str) -> PageInput {
    PageInput {
        page_id: Uuid::now_v7(),
        crawl_page_id: Uuid::now_v7(),
        url: format!("{BASE}{path}"),
        state: "done".into(),
        depth: 1,
        status: Some(200),
        final_url: Some(format!("{BASE}{path}")),
        content_type: Some("text/html".into()),
        headers: HashMap::new(),
        html: Some(extract(html, "seointelligencebot")),
        canonical_abs: Some(format!("{BASE}{path}")),
        observations: vec![obs(Some(200), None)],
        fetched_at: Some("2026-12-14T09:00:00Z".into()),
        ..Default::default()
    }
}

fn failing(path: &str, status: Option<u16>, attempts: usize) -> PageInput {
    PageInput {
        page_id: Uuid::now_v7(),
        crawl_page_id: Uuid::now_v7(),
        url: format!("{BASE}{path}"),
        state: if status.is_some() { "done" } else { "failed" }.into(),
        depth: 1,
        status,
        error_kind: status.is_none().then(|| "timeout".into()),
        observations: (0..attempts)
            .map(|_| obs(status, status.is_none().then_some("timeout")))
            .collect(),
        ..Default::default()
    }
}

fn link(from: &PageInput, to: &PageInput) -> LinkInput {
    LinkInput {
        from: from.page_id,
        to_url: to.url.clone(),
        to_page: Some(to.page_id),
        kind: "link".into(),
        internal: true,
        nofollow: false,
        anchor: Some("read more".into()),
    }
}

fn dataset(pages: Vec<PageInput>, links: Vec<LinkInput>) -> Dataset {
    Dataset {
        site: SiteInput {
            start_url: format!("{BASE}/"),
            robots_status: "fetched".into(),
            complete: true,
            ..Default::default()
        },
        pages,
        links,
        resources: vec![],
    }
}

fn find<'a>(issues: &'a [Issue], rule: &str, url: &str) -> Option<&'a Issue> {
    issues
        .iter()
        .find(|i| i.rule_id == rule && i.url.as_deref() == Some(url))
}

/// The shared navigation and footer every page of the fixture site has.
const NAV: &str = "<nav><a href=\"/\">Home</a><a href=\"/about\">About us</a><a href=\"/contact\">Contact</a></nav>";
const FOOTER: &str = "<footer><h2>Talk to our team in Arusha</h2><h2>Safaris</h2><h2>Company</h2><p>Arusha, Tanzania. Open every day.</p></footer>";

/// A real page: its own H1, heading and text, plus the shared template.
fn real(path: &str, topic: &str) -> PageInput {
    html_page(
        path,
        &format!(
            "<html><head><title>{topic} | Fixture Tours</title></head><body>{NAV}<h1>{topic}</h1><h2>About {topic}</h2>\
             <p>{topic} is described here in many words of its own, with seasons, prices, parks, wildlife and the route.</p>{FOOTER}</body></html>"
        ),
    )
}

/// A template-only answer: no H1, only the shared headings and text.
fn template_only(path: &str) -> PageInput {
    let mut p = html_page(
        path,
        &format!(
            "<html><head><title>Fixture Tours</title></head><body>{NAV}{FOOTER}</body></html>"
        ),
    );
    // The crawler hashes the visible text: identical template, identical hash.
    p.content_hash = Some("template-hash".into());
    p.simhash = Some(0xF0F0_F0F0_F0F0_F0F0);
    p
}

fn site_with_template_pages() -> Vec<PageInput> {
    let mut pages: Vec<PageInput> = [
        "/",
        "/serengeti",
        "/ngorongoro",
        "/kilimanjaro",
        "/zanzibar",
    ]
    .iter()
    .enumerate()
    .map(|(i, path)| {
        let mut p = real(path, &format!("Topic {i} {path}"));
        p.content_hash = Some(format!("hash-{i}"));
        p.simhash = Some(0x0123_4567_89AB_CDEF ^ ((i as u64 + 1) * 0x1111_0000_FFFF));
        p
    })
    .collect();
    pages.push(template_only("/tours/a"));
    pages.push(template_only("/tours/b"));
    pages.push(template_only("/tours/c"));
    pages
}

// ------------------------------------------------- 1. sequential recheck

#[test]
fn a_page_that_failed_in_the_crawl_and_worked_on_the_recheck_says_exactly_that() {
    let home = real("/", "Home");
    let mut down = failing("/tours/serengeti", Some(503), 3);
    down.recheck = Some(Recheck {
        at: Some("2026-12-14T09:30:00Z".into()),
        status: Some(200),
        ms: Some(2100),
        gap_ms: Some(2000),
        ..Default::default()
    });
    let r = audit(&dataset(
        vec![home.clone(), down.clone()],
        vec![link(&home, &down)],
    ));
    let f = find(&r.issues, "http.server_error", &down.url).expect("server error finding");
    assert!(
        f.title.contains("during the crawl")
            && f.title.contains("succeeded on a later recheck (HTTP 200)"),
        "{}",
        f.title
    );
    // The crawl's own answers are kept, and the recheck is reported beside them.
    assert_eq!(f.evidence["status"], 503);
    assert_eq!(f.evidence["attempts"].as_array().unwrap().len(), 3);
    assert_eq!(f.evidence["recheck"]["status"], 200);
    assert_eq!(f.evidence["recheck"]["succeeded"], true);
    assert_eq!(f.evidence["recheck"]["mode"], "sequential");
    assert_eq!(f.evidence["persistence"], "recovered_on_recheck");
    // No conclusion about load or capacity: the cause stays unknown.
    assert_eq!(f.evidence["cause"], "unknown");
    let note = f.evidence["note"].as_str().unwrap();
    assert!(note.contains("failed during the crawl and succeeded on a later recheck"));
    assert!(note.contains("not known"));
    assert!(!note.to_lowercase().contains("capacity"));
    assert_eq!(f.severity, "medium");
    // The link to it carries the recheck too.
    let l = find(&r.issues, "links.broken_internal", &home.url).expect("link finding");
    assert_eq!(l.evidence["items"][0]["recheck"]["succeeded"], true);
}

#[test]
fn a_page_still_failing_on_the_recheck_keeps_its_severity() {
    let home = real("/", "Home");
    let mut down = failing("/tours/a", Some(503), 3);
    down.recheck = Some(Recheck {
        status: Some(503),
        ..Default::default()
    });
    let mut gone = failing("/tours/b", None, 2);
    gone.recheck = Some(Recheck {
        error: Some("timeout".into()),
        ..Default::default()
    });
    let r = audit(&dataset(vec![home, down.clone(), gone.clone()], vec![]));
    let f = find(&r.issues, "http.server_error", &down.url).unwrap();
    assert!(
        f.title.contains("a later recheck also failed (HTTP 503)"),
        "{}",
        f.title
    );
    assert_eq!(f.severity, "high");
    assert_eq!(f.evidence["recheck"]["succeeded"], false);
    let t = find(&r.issues, "http.fetch_failed", &gone.url).unwrap();
    assert!(
        t.title.contains("also failed (no answer (timeout))"),
        "{}",
        t.title
    );
    // A page that was not sampled says nothing about a recheck.
    let plain = failing("/tours/c", Some(503), 3);
    let r = audit(&dataset(vec![real("/", "Home"), plain.clone()], vec![]));
    let f = find(&r.issues, "http.server_error", &plain.url).unwrap();
    assert!(f.evidence.get("recheck").is_none());
    assert!(f.title.contains("failed on all 3 attempts"));
}

// ------------------------------------------- 2. empty or placeholder pages

#[test]
fn template_only_pages_with_the_same_text_are_possible_placeholders() {
    let pages = site_with_template_pages();
    let ds = dataset(pages.clone(), vec![]);
    let d = placeholder::detect(&ds);
    let flagged: Vec<&str> = pages
        .iter()
        .filter(|p| d.flagged.contains_key(&p.page_id))
        .map(|p| p.url.as_str())
        .collect();
    assert_eq!(flagged.len(), 3, "{flagged:?}");
    assert!(flagged.iter().all(|u| u.contains("/tours/")));
    let f = d.flagged.values().next().unwrap();
    assert_eq!(f.verdict, Verdict::PossiblePlaceholder);
    assert_eq!(f.group.len(), 3);
    assert_eq!(f.match_kind, "identical_text");
    assert!(d
        .template_headings
        .iter()
        .any(|(h, _)| h == "talk to our team in arusha"));

    // One finding per page, needing review, with its evidence.
    let r = audit(&ds);
    let p = find(
        &r.issues,
        "content.possible_placeholder",
        &format!("{BASE}/tours/a"),
    )
    .unwrap();
    assert_eq!(p.classification, "heuristic");
    assert_eq!(p.evidence["group_size"], 3);
    assert_eq!(p.evidence["cause"], "unknown");
    // The symptoms stay listed, each with its own evidence, and point at it.
    let dup = find(&r.issues, "title.duplicate", &format!("{BASE}/tours/b")).unwrap();
    assert_eq!(
        dup.evidence["related"]["rule"],
        "content.possible_placeholder"
    );
    assert_eq!(dup.evidence["related"]["confirmed_cause"], false);
    assert_eq!(dup.evidence["depends_on"], "content.possible_placeholder");
    assert_eq!(dup.evidence["value"], "Fixture Tours");
    let h1 = find(&r.issues, "headings.h1_missing", &format!("{BASE}/tours/c")).unwrap();
    assert_eq!(h1.evidence["depends_on"], "content.possible_placeholder");
    // Real pages are not touched.
    assert!(find(
        &r.issues,
        "content.possible_placeholder",
        &format!("{BASE}/serengeti")
    )
    .is_none());
}

#[test]
fn short_pages_with_their_own_heading_or_text_are_not_flagged() {
    let mut pages = site_with_template_pages();
    // A naturally short page: its own text, shared with no other page.
    let mut thanks = template_only("/thank-you");
    thanks.content_hash = Some("thanks-hash".into());
    thanks.simhash = Some(0x0F0F_0F0F_0F0F_0F0F);
    // A short page with a heading of its own.
    let mut form = template_only("/enquire");
    form.html = Some(extract(
        &format!("<html><head><title>Fixture Tours</title></head><body>{NAV}<h2>Send us your dates</h2>{FOOTER}</body></html>"),
        "seointelligencebot",
    ));
    pages.push(thanks.clone());
    pages.push(form.clone());
    let d = placeholder::detect(&dataset(pages, vec![]));
    assert!(!d.flagged.contains_key(&thanks.page_id));
    assert!(!d.flagged.contains_key(&form.page_id));
    assert_eq!(d.flagged.len(), 3);
}

#[test]
fn javascript_pages_are_marked_uncertain_or_cleared_by_their_render() {
    let mut pages = site_with_template_pages();
    // Two JavaScript shells with the same raw HTML: not rendered.
    let shell = |path: &str| {
        let mut p = html_page(
            path,
            "<html><head><title>Fixture Tours</title></head><body><div id=\"app\"></div><script src=\"/a.js\"></script></body></html>",
        );
        p.content_hash = Some("shell-hash".into());
        p.simhash = Some(0x1111_2222_3333_4444);
        p
    };
    let a = shell("/app/a");
    let b = shell("/app/b");
    assert!(
        a.js_dependent(),
        "fixture must look like a JavaScript shell"
    );
    // A third shell whose render shows real content.
    let mut c = shell("/app/c");
    c.rendered_html = Some(extract(
        "<html><body><h1>Kilimanjaro climb</h1><p>Real content after rendering.</p></body></html>",
        "seointelligencebot",
    ));
    pages.extend([a.clone(), b.clone(), c.clone()]);
    let d = placeholder::detect(&dataset(pages, vec![]));
    assert_eq!(
        d.flagged[&a.page_id].verdict,
        Verdict::NeedsReviewJavaScript
    );
    assert_eq!(
        d.flagged[&b.page_id].verdict,
        Verdict::NeedsReviewJavaScript
    );
    assert!(
        !d.flagged.contains_key(&c.page_id),
        "its render has real headings"
    );
}

#[test]
fn too_few_pages_flag_nothing() {
    let pages = vec![template_only("/a"), template_only("/b"), real("/", "Home")];
    let d = placeholder::detect(&dataset(pages, vec![]));
    assert!(d.flagged.is_empty());
    assert_eq!(d.readable_pages, 3);
}

// ------------------------------------------ 3. same failing destination

#[test]
fn link_sitemap_and_regression_findings_relate_to_the_failing_destination() {
    let home = real("/", "Home");
    let mut down = failing("/tours/down", Some(503), 3);
    down.in_sitemap = true;
    down.sitemap_url = Some(format!("{BASE}/sitemap.xml"));
    down.previous = Some(PreviousState {
        status: Some(200),
        ..Default::default()
    });
    let r = audit(&dataset(
        vec![home.clone(), down.clone()],
        vec![link(&home, &down)],
    ));
    // The destination's own finding carries the failure.
    assert!(find(&r.issues, "http.server_error", &down.url).is_some());
    for (rule, url) in [
        ("sitemap.non_indexable_url", down.url.as_str()),
        ("regression.page_broken", down.url.as_str()),
        ("links.broken_internal", home.url.as_str()),
    ] {
        let f = find(&r.issues, rule, url).unwrap_or_else(|| panic!("{rule} missing"));
        assert_eq!(f.evidence["depends_on"], "http.server_error", "{rule}");
        assert_eq!(
            f.evidence["related"]["relation"], "same_failing_destination",
            "{rule}"
        );
        assert_eq!(f.evidence["related"]["confirmed_cause"], false, "{rule}");
        assert!(
            f.evidence.get("root_cause").is_none(),
            "{rule} must not claim a root cause"
        );
    }
}

#[test]
fn links_relate_only_as_far_as_the_evidence_goes() {
    let home = real("/", "Home");
    let down = failing("/down", Some(503), 3);
    let missing = failing("/gone", Some(404), 1);
    let r = audit(&dataset(
        vec![home.clone(), down.clone(), missing.clone()],
        vec![link(&home, &down), link(&home, &missing)],
    ));
    let f = find(&r.issues, "links.broken_internal", &home.url).unwrap();
    // Both targets have their own finding (5xx and 4xx): both are related,
    // and the finding is charged with the most common one.
    assert_eq!(f.evidence["related"]["related_links"], 2);
    assert_eq!(f.evidence["related"]["of"], 2);
    assert!(f.evidence["depends_on"].is_string());

    // A broken link whose target has no availability finding of its own (a
    // redirect loop is reported by the redirect rules) leaves the relation
    // partial: shown, but nothing is charged elsewhere.
    let mut looping = failing("/loop", None, 1);
    looping.error_kind = Some("redirect_loop".into());
    let r = audit(&dataset(
        vec![home.clone(), down.clone(), looping.clone()],
        vec![link(&home, &down), link(&home, &looping)],
    ));
    let f = find(&r.issues, "links.broken_internal", &home.url).unwrap();
    assert_eq!(f.evidence["related"]["related_links"], 1);
    assert_eq!(f.evidence["related"]["of"], 2);
    assert!(f.evidence.get("depends_on").is_none());
}
