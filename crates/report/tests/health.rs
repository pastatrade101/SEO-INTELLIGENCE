//! Technical SEO Health: bands, weights, determinism, current versus older
//! findings, related findings counted once, partial crawls and missing data.
#![allow(clippy::unwrap_used)]

use chrono::{DateTime, Utc};
use seo_db::crawls::Crawl;
use seo_db::findings::ActionItem;
use seo_report::health::{
    compute, Band, CrawlStatus, Health, HealthInput, AREAS, IMPROVE_FROM, STRONG_FROM,
};
use serde_json::json;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-12T15:04:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn crawl(status: &str, stop: Option<&str>) -> Crawl {
    Crawl {
        id: Uuid::nil(),
        organization_id: Uuid::nil(),
        website_id: Uuid::nil(),
        status: status.into(),
        trigger: "manual".into(),
        requested_by: None,
        start_url: "https://www.example.com/".into(),
        config: json!({"max_pages": 200}),
        pause_requested: false,
        cancel_requested: false,
        stop_reason: stop.map(str::to_string),
        pages_discovered: 200,
        pages_crawled: 200,
        pages_failed: 0,
        pages_not_modified: 0,
        pages_changed: 0,
        pages_skipped: 0,
        stats: json!({}),
        analysis: Some(json!({})),
        error: None,
        started_at: Some(t0()),
        finished_at: Some(t0()),
        created_at: t0(),
    }
}

fn group(rule: &str, cat: &str, sev: &str, class: &str, observed: i64) -> ActionItem {
    ActionItem {
        rule_id: rule.into(),
        category: cat.into(),
        severity: sev.into(),
        classification: class.into(),
        title: rule.into(),
        recommendation: String::new(),
        effort: "low".into(),
        impact: String::new(),
        affected: observed,
        affected_pages: observed,
        observed_latest: observed,
        not_rechecked: 0,
        regressions: 0,
        example_urls: vec![],
        confidence: 0.9,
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

fn score_of(c: &Crawl, groups: &[ActionItem]) -> Health {
    compute(&HealthInput {
        crawl: Some(c),
        pages_checked: 200,
        html_ok: Some(195),
        groups,
        search_connected: false,
    })
}

#[test]
fn bands_follow_the_documented_boundaries() {
    assert_eq!(Band::for_score(0), Band::NeedsAttention);
    assert_eq!(Band::for_score(49), Band::NeedsAttention);
    assert_eq!(Band::for_score(50), Band::NeedsImprovement);
    assert_eq!(Band::for_score(79), Band::NeedsImprovement);
    assert_eq!(Band::for_score(80), Band::StrongFoundation);
    assert_eq!(Band::for_score(100), Band::StrongFoundation);
    assert_eq!((STRONG_FROM, IMPROVE_FROM), (80, 50));
    assert_eq!(Band::NeedsImprovement.label(), "Needs improvement");
}

#[test]
fn area_points_sum_to_100_in_the_requested_order() {
    let total: f64 = AREAS.iter().map(|(_, p)| p).sum();
    assert!((total - 100.0).abs() < 1e-9);
    let points: Vec<f64> = AREAS.iter().map(|(_, p)| *p).collect();
    assert!(points.windows(2).all(|w| w[0] > w[1]), "{points:?}");
}

#[test]
fn no_findings_scores_100_and_is_strong() {
    let h = score_of(&crawl("completed", None), &[]);
    assert_eq!(h.score, Some(100));
    assert_eq!(h.label, "Strong foundation");
    assert_eq!(h.crawl_status, CrawlStatus::Complete);
    assert!(h.factors.is_empty());
}

#[test]
fn scoring_is_deterministic_whatever_the_order() {
    let c = crawl("completed", None);
    let groups = vec![
        group("title.duplicate", "content", "medium", "best_practice", 40),
        group("links.broken_internal", "links", "high", "error", 12),
        group(
            "images.missing_dimensions",
            "performance",
            "low",
            "best_practice",
            150,
        ),
        group(
            "headings.skipped_level",
            "accessibility",
            "low",
            "best_practice",
            60,
        ),
    ];
    let a = score_of(&c, &groups);
    let mut reversed = groups.clone();
    reversed.reverse();
    let b = score_of(&c, &reversed);
    assert_eq!(a.score, b.score);
    let fa: Vec<_> = a.factors.iter().map(|f| (&f.rule_id, f.points)).collect();
    let fb: Vec<_> = b.factors.iter().map(|f| (&f.rule_id, f.points)).collect();
    assert_eq!(fa, fb);
    assert_eq!(score_of(&c, &groups).score, a.score);
}

#[test]
fn availability_outweighs_links_content_and_performance() {
    let c = crawl("completed", None);
    let same = |rule: &str, cat: &str| score_of(&c, &[group(rule, cat, "medium", "error", 20)]);
    let availability = same("indexability.noindex", "indexability").score.unwrap();
    let links = same("links.broken_internal", "links").score.unwrap();
    let content = same("title.missing", "content").score.unwrap();
    let performance = same("performance.x", "performance").score.unwrap();
    assert!(availability < links, "{availability} {links}");
    assert!(links < content, "{links} {content}");
    assert!(content < performance, "{content} {performance}");
}

#[test]
fn likely_problems_count_less_than_confirmed_ones_and_notes_not_at_all() {
    let c = crawl("completed", None);
    let confirmed = score_of(&c, &[group("r", "content", "medium", "error", 30)]);
    let heuristic = score_of(&c, &[group("r", "content", "medium", "heuristic", 30)]);
    assert!(heuristic.score > confirmed.score);
    let info = score_of(&c, &[group("r", "content", "info", "error", 200)]);
    assert_eq!(info.score, Some(100));
}

#[test]
fn older_findings_not_rechecked_do_not_count_but_are_reported() {
    let c = crawl("completed", None);
    let mut old = group("http.server_error", "availability", "critical", "error", 0);
    old.not_rechecked = 50;
    old.affected = 50;
    let h = score_of(&c, &[old]);
    assert_eq!(h.score, Some(100));
    assert_eq!(h.not_rechecked, 50);
    assert!(h.ceiling.is_none());
    assert!(h.limitations.iter().any(|l| l.contains("not rechecked")));
}

#[test]
fn related_findings_are_charged_once() {
    let c = crawl("completed", None);
    let outage = group("http.server_error", "availability", "high", "error", 8);
    let links = group("links.broken_internal", "links", "high", "error", 40);
    let mut related = links.clone();
    related.depends_on = Some("http.server_error".into());
    related.dependent = 40;
    related.related_rule = Some("http.server_error".into());
    related.related_latest = 40;
    let independent = score_of(&c, &[outage.clone(), links.clone()]);
    let shared = score_of(&c, &[outage.clone(), related.clone()]);
    let outage_only = score_of(&c, std::slice::from_ref(&outage));
    assert!(
        shared.score > independent.score,
        "{:?} {:?}",
        shared.score,
        independent.score
    );
    // Every broken link points at the failing page: the failure is charged
    // once, with the server error, and the links take nothing more.
    assert_eq!(shared.score, outage_only.score);
    assert!(!shared
        .factors
        .iter()
        .any(|f| f.rule_id == "links.broken_internal"));

    // Only some related: the rest still count, and the factor says so.
    let mut partly = links.clone();
    partly.related_rule = Some("http.server_error".into());
    partly.related_latest = 10;
    let some = score_of(&c, &[outage.clone(), partly]);
    assert!(some.score > independent.score && some.score < shared.score);
    let f = some
        .factors
        .iter()
        .find(|f| f.rule_id == "links.broken_internal")
        .unwrap();
    assert!(f.shares_root_cause);

    // When the related finding is no longer current, the links count fully.
    let mut gone = outage;
    gone.observed_latest = 0;
    gone.not_rechecked = 8;
    let alone = score_of(&c, &[gone, related]);
    let independent_links = score_of(
        &c,
        &[group("links.broken_internal", "links", "high", "error", 40)],
    );
    assert_eq!(alone.score, independent_links.score);
}

#[test]
fn serious_confirmed_problems_cap_the_score() {
    let c = crawl("completed", None);
    let critical = score_of(
        &c,
        &[group(
            "robots.blocked",
            "crawl_access",
            "critical",
            "error",
            1,
        )],
    );
    assert!(critical.score.unwrap() < 50, "{:?}", critical.score);
    assert!(critical.ceiling.is_some());
    // High availability errors on 25% of pages: below 50; on 10%: below 80.
    let many = score_of(
        &c,
        &[group(
            "http.server_error",
            "availability",
            "high",
            "error",
            50,
        )],
    );
    assert!(many.score.unwrap() <= 49, "{:?}", many.score);
    let some = score_of(
        &c,
        &[group(
            "http.server_error",
            "availability",
            "high",
            "error",
            20,
        )],
    );
    assert!(some.score.unwrap() <= 79, "{:?}", some.score);
    // A likely (heuristic) problem never caps.
    let likely = score_of(
        &c,
        &[group("x", "availability", "critical", "heuristic", 1)],
    );
    assert!(likely.ceiling.is_none());
}

#[test]
fn partial_crawls_say_so_and_soften_whole_site_counts() {
    let groups = [group("links.orphan", "links", "medium", "heuristic", 80)];
    let full = score_of(&crawl("completed", None), &groups);
    let mut c = crawl("completed", Some("page_budget"));
    c.stats = json!({"sitemaps": [{"urls": 900}]});
    let partial = score_of(&c, &groups);
    assert_eq!(partial.crawl_status, CrawlStatus::Partial);
    assert_eq!(partial.crawl_status_label, "Partial crawl");
    assert!(
        partial.crawl_note.contains("200-page limit"),
        "{}",
        partial.crawl_note
    );
    assert!(partial.crawl_note.contains("900"), "{}", partial.crawl_note);
    assert!(partial.score > full.score);
    assert!(partial
        .limitations
        .iter()
        .any(|l| l.starts_with("Partial crawl")));
}

#[test]
fn a_complete_crawl_does_not_claim_every_page_was_found() {
    let h = score_of(&crawl("completed", None), &[]);
    assert!(h.crawl_note.contains("does not prove every page"));
    assert!(h.disclaimer.contains("not a Google score"));
}

#[test]
fn no_score_without_enough_data() {
    let unavailable = |h: Health| {
        assert_eq!(h.score, None);
        assert_eq!(h.band, None);
        assert_eq!(h.crawl_status, CrawlStatus::Unavailable);
        assert_eq!(h.label, "Score unavailable");
        assert!(!h.crawl_note.is_empty());
    };
    let groups = [group("r", "content", "high", "error", 3)];
    let input = |c: Option<&Crawl>, pages: i64, html: Option<i64>| {
        compute(&HealthInput {
            crawl: c,
            pages_checked: pages,
            html_ok: html,
            groups: &groups,
            search_connected: false,
        })
    };
    unavailable(input(None, 0, None));
    unavailable(input(Some(&crawl("completed", None)), 0, Some(0)));
    unavailable(input(Some(&crawl("completed", None)), 10, Some(0)));
    unavailable(input(Some(&crawl("failed", None)), 10, Some(10)));
    unavailable(input(
        Some(&crawl("cancelled", Some("cancelled"))),
        10,
        Some(10),
    ));
    unavailable(input(Some(&crawl("running", None)), 10, Some(10)));
    let mut pending = crawl("completed", None);
    pending.analysis = None;
    unavailable(input(Some(&pending), 10, Some(10)));
}
