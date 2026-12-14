//! Renders report fixtures (short, long, none, many findings, missing data)
//! to PDF and checks the structure. Set `PDF_OUT=/some/dir` to keep the
//! files for a visual check (for example with `pdftoppm`).
#![allow(clippy::unwrap_used)]

use chrono::{DateTime, Duration, Utc};
use seo_db::crawls::Crawl;
use seo_db::findings::{rank_actions, ActionItem};
use seo_db::reports::{Bucket, CategoryCount, CoverageCounts, CrawlPoint, FindingChange, Timing};
use seo_report::{assemble, Coverage, DisplayZone, Parts, SiteReport, WebsiteInfo};
use serde_json::json;
use uuid::Uuid;

fn t0() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-12-12T15:04:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

fn crawl(stop: Option<&str>, stats: serde_json::Value) -> Crawl {
    Crawl {
        id: Uuid::new_v4(),
        organization_id: Uuid::new_v4(),
        website_id: Uuid::new_v4(),
        status: "completed".into(),
        trigger: "manual".into(),
        requested_by: None,
        start_url: "https://www.adventures.example/".into(),
        config: json!({"max_pages": 250}),
        pause_requested: false,
        cancel_requested: false,
        stop_reason: stop.map(str::to_string),
        pages_discovered: 260,
        pages_crawled: 245,
        pages_failed: 3,
        pages_not_modified: 0,
        pages_changed: 0,
        pages_skipped: 12,
        stats,
        analysis: Some(json!({})),
        error: None,
        started_at: Some(t0() - Duration::minutes(9)),
        finished_at: Some(t0()),
        created_at: t0() - Duration::minutes(10),
    }
}

#[allow(clippy::too_many_arguments)]
fn item(
    rule: &str,
    title: &str,
    cat: &str,
    sev: &str,
    conf: f64,
    affected: i64,
    pages: i64,
    effort: &str,
    urls: Vec<String>,
) -> ActionItem {
    ActionItem {
        rule_id: rule.into(),
        category: cat.into(),
        severity: sev.into(),
        classification: "error".into(),
        title: title.into(),
        recommendation: format!("Recommendation for {title}: check the evidence and fix the cause on the server or in the template."),
        effort: effort.into(),
        impact: "Visitors and search engines can be affected; see the evidence for each URL.".into(),
        affected,
        affected_pages: pages,
        observed_latest: affected,
        not_rechecked: 0,
        regressions: 0,
        example_urls: urls,
        confidence: conf,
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

fn urls(n: usize, prefix: &str) -> Vec<String> {
    (0..n)
        .map(|i| format!("https://www.adventures.example/{prefix}/{i}/"))
        .collect()
}

fn parts(crawl: Option<Crawl>, plan: Vec<ActionItem>, history: usize) -> Parts {
    let mut plan = plan;
    rank_actions(&mut plan);
    let by_category = plan
        .iter()
        .map(|i| CategoryCount {
            category: i.category.clone(),
            severity: i.severity.clone(),
            count: i.affected,
        })
        .collect();
    let has_crawl = crawl.is_some();
    Parts {
        now: t0() + Duration::minutes(2),
        website: WebsiteInfo {
            id: Uuid::new_v4(),
            name: "Adventures Example".into(),
            primary_domain: "www.adventures.example".into(),
        },
        crawl,
        plan,
        by_category,
        by_classification: vec![],
        by_status: vec![],
        worst_pages: vec![],
        suggestions: vec![],
        monitors: vec![],
        incidents: vec![],
        history: (0..history)
            .map(|i| CrawlPoint {
                crawl_id: Uuid::new_v4(),
                finished_at: Some(t0() - Duration::days(i as i64)),
                pages_crawled: 245,
                analysis: Some(json!({})),
            })
            .collect(),
        coverage: has_crawl.then(|| Coverage {
            status_classes: vec![
                Bucket {
                    key: "2xx".into(),
                    count: 170,
                },
                Bucket {
                    key: "3xx".into(),
                    count: 12,
                },
                Bucket {
                    key: "4xx".into(),
                    count: 8,
                },
                Bucket {
                    key: "5xx".into(),
                    count: 55,
                },
                Bucket {
                    key: "failed".into(),
                    count: 3,
                },
            ],
            skipped: vec![],
            counts: CoverageCounts {
                html_ok: 170,
                indexable: 150,
                non_indexable: 20,
                in_sitemap: 140,
                indexable_not_in_sitemap: 12,
                not_modified: 0,
                changed: 0,
                error_pages: 63,
                redirects: 12,
                no_answer: 3,
            },
            depth: vec![],
            timing: Timing {
                samples: 170,
                p50_ms: Some(640.0),
                p90_ms: Some(2900.0),
                max_ms: Some(11000),
                avg_words: Some(530.0),
                html_p50_bytes: Some(180_000.0),
                html_max_bytes: Some(640_000),
                heaviest_url: Some("https://example.com/tours".into()),
            },
        }),
        changes: if history > 1 {
            vec![
                FindingChange {
                    finding_id: Uuid::new_v4(),
                    kind: "resolved".into(),
                    rule_id: "title.missing".into(),
                    severity: "high".into(),
                    title: "Page has no title".into(),
                    url: Some("https://www.adventures.example/tours/".into()),
                },
                FindingChange {
                    finding_id: Uuid::new_v4(),
                    kind: "opened".into(),
                    rule_id: "http.server_error".into(),
                    severity: "high".into(),
                    title: "Server error HTTP 503 (failed on all 3 attempts)".into(),
                    url: Some("https://www.adventures.example/safari/".into()),
                },
            ]
        } else {
            vec![]
        },
        change_counts: seo_report::ChangeCounts {
            opened: 1,
            resolved: 1,
            regressed: 0,
        },
        pages_checked: if has_crawl { 245 } else { 0 },
        serious_pages: if has_crawl { 61 } else { 0 },
        any_issue_pages: if has_crawl { 190 } else { 0 },
        top_pages: vec![],
        search: None,
    }
}

fn realistic_plan() -> Vec<ActionItem> {
    let mut broken = item(
        "links.broken_internal",
        "Broken internal links",
        "links",
        "medium",
        1.0,
        104,
        104,
        "low",
        urls(5, "blog"),
    );
    broken.depends_on = Some("http.server_error".into());
    broken.dependent = 90;
    broken.example_evidence = serde_json::json!([{
        "url": broken.example_urls[0],
        "evidence": {"count": 2, "source_page": broken.example_urls[0], "items": [
            {"url": "https://www.adventures.example/safari/3/", "status": 503, "anchor": "Five-day safari"},
            {"url": "https://www.adventures.example/old-page/", "status": 404, "anchor": "Old offer"}
        ]}
    }]);
    let mut sitemap = item(
        "sitemap.non_indexable_url",
        "Sitemap lists URLs that are not indexable",
        "sitemap",
        "medium",
        1.0,
        42,
        42,
        "low",
        urls(5, "packages"),
    );
    sitemap.depends_on = Some("http.server_error".into());
    sitemap.dependent = 38;
    let mut server = item(
        "http.server_error",
        "Server error (5xx)",
        "availability",
        "high",
        0.95,
        55,
        55,
        "medium",
        urls(5, "safari"),
    );
    server.reproduced = 41;
    server.observed_once = 14;
    server.example_evidence = serde_json::json!([{
        "url": server.example_urls[0],
        "evidence": {
            "status": 503,
            "attempts": [
                {"at": "2026-12-12T09:14:02Z", "status": 503, "ms": 3120, "request_id": "ab12cd"},
                {"at": "2026-12-12T09:14:05Z", "status": 503, "ms": 2980}
            ],
            "persistence_label": "failed on every attempt in this crawl",
            "linked_from": [{"url": "https://www.adventures.example/", "anchor": "Safaris"}],
            "in_sitemap": true
        }
    }]);
    vec![
        item(
            "meta_description.missing",
            "Missing meta description",
            "content",
            "low",
            1.0,
            80,
            80,
            "low",
            urls(5, "tours"),
        ),
        item(
            "title.length",
            "Title length outside the usual range",
            "content",
            "low",
            1.0,
            30,
            30,
            "low",
            urls(5, "trips"),
        ),
        broken,
        sitemap,
        server,
        {
            let mut h = item(
                "security.headers",
                "Security headers missing",
                "security",
                "low",
                0.9,
                1,
                0,
                "low",
                vec!["https://www.adventures.example/".into()],
            );
            h.example_evidence = serde_json::json!([{
                "url": "https://www.adventures.example/",
                "evidence": {"missing": ["Strict-Transport-Security", "Content-Security-Policy", "X-Content-Type-Options"],
                             "checked_url": "https://www.adventures.example/"}
            }]);
            h
        },
        item(
            "headings.h1_missing",
            "No H1 heading in the raw HTML",
            "content",
            "medium",
            0.4,
            12,
            12,
            "low",
            urls(5, "app"),
        ),
        item(
            "images.missing_dimensions",
            "Images without a reserved size",
            "performance",
            "low",
            0.8,
            60,
            60,
            "medium",
            urls(5, "gallery"),
        ),
    ]
}

fn render(name: &str, report: &SiteReport) -> (Vec<u8>, usize) {
    let pdf = seo_report::pdf::render(report);
    if let Ok(dir) = std::env::var("PDF_OUT") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/{name}.pdf"), &pdf).unwrap();
    }
    let text = String::from_utf8_lossy(&pdf).to_string();
    assert!(text.starts_with("%PDF-1.7"), "{name}");
    assert!(
        text.contains("/MarkInfo << /Marked true >>"),
        "{name}: tagged"
    );
    assert!(text.trim_end().ends_with("%%EOF"), "{name}");
    assert!(!text.contains("127.0.0.1"), "{name}");
    assert!(!text.contains("localhost"), "{name}");
    let pages = text.matches("/Type /Page ").count();
    assert!(pages >= 1, "{name}");
    for n in 1..=pages {
        assert!(
            text.contains(&format!("(Page {n} of {pages})")),
            "{name}: page {n} has a numbered footer"
        );
    }
    (pdf, pages)
}

#[test]
fn realistic_report_puts_outages_first_and_explains_counts() {
    let mut r = assemble(parts(
        Some(crawl(
            None,
            json!({"retries": 84, "throttled_responses": 20, "recovered_after_retry": 26, "max_retries": 2, "rendering": "raw_html"}),
        )),
        realistic_plan(),
        1,
    ));
    r.timezone = DisplayZone::parse("+03:00").unwrap();
    assert!(r.summary.baseline);
    assert_eq!(r.all_issue_groups[0].rule_id, "http.server_error");
    let pos = |rule: &str| {
        r.all_issue_groups
            .iter()
            .position(|i| i.rule_id == rule)
            .unwrap()
    };
    assert!(pos("http.server_error") < pos("meta_description.missing"));
    assert!(pos("links.broken_internal") < pos("title.length"));
    assert!(pos("security.headers") > pos("title.length"));
    let (pdf, pages) = render("realistic", &r);
    assert!(pages >= 3);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("UTC+03:00"));
    assert!(text.contains("baseline"));
    assert!(text.contains("Related findings:"));
    assert!(text.contains("/URI (https://www.adventures.example/safari/0/)"));
}

#[test]
fn second_crawl_shows_changes() {
    let r = assemble(parts(
        Some(crawl(None, json!({"retries": 3, "max_retries": 2}))),
        realistic_plan(),
        3,
    ));
    assert!(!r.summary.baseline);
    let (pdf, _) = render("second-crawl", &r);
    assert!(String::from_utf8_lossy(&pdf).contains("confirmed fixed"));
}

#[test]
fn long_text_and_urls_wrap() {
    let mut plan = realistic_plan();
    let long_url = format!(
        "https://www.adventures.example/{}?utm_source=newsletter&utm_campaign={}",
        "very-long-path-segment/".repeat(12),
        "x".repeat(120)
    );
    let mut it = item(
        "title.duplicate",
        &"Duplicate title shared by many pages with a very long name ".repeat(4),
        "content",
        "medium",
        1.0,
        300,
        300,
        "low",
        vec![long_url.clone(); 5],
    );
    it.recommendation = "Write a unique, descriptive title for each page. ".repeat(30);
    plan.push(it);
    let r = assemble(parts(Some(crawl(Some("page_budget"), json!({}))), plan, 1));
    let (_, pages) = render("long", &r);
    assert!(pages >= 3);
}

#[test]
fn no_findings() {
    let r = assemble(parts(
        Some(crawl(None, json!({"retries": 0, "max_retries": 2}))),
        vec![],
        1,
    ));
    let (pdf, pages) = render("no-findings", &r);
    assert!(pages <= 4, "{pages}");
    assert!(String::from_utf8_lossy(&pdf).contains("No open issues"));
}

#[test]
fn many_findings() {
    let mut plan = Vec::new();
    for i in 0..80 {
        let sev = ["critical", "high", "medium", "low", "info"][i % 5];
        plan.push(item(
            &format!("rule.number_{i}"),
            &format!("Issue number {i}"),
            "content",
            sev,
            0.5 + (i % 5) as f64 / 10.0,
            (i as i64 + 1) * 3,
            (i as i64 + 1) * 3,
            "low",
            urls(5, &format!("p{i}")),
        ));
    }
    let r = assemble(parts(Some(crawl(None, json!({}))), plan, 1));
    assert_eq!(r.action_plan.len(), 15);
    assert_eq!(r.action_plan_total, 80);
    let (pdf, pages) = render("many", &r);
    assert!(pages > 10);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("Showing the top 10 of 80 kinds of issue"));
    assert!(
        text.contains("80. Issue number"),
        "appendix lists every group"
    );
}

#[test]
fn missing_data_is_not_shown_as_zero() {
    // An older crawl without retry counters, and a website never analysed.
    let r = assemble(parts(Some(crawl(None, json!({}))), realistic_plan(), 1));
    let a = r.basis.crawl_activity.as_ref().unwrap();
    assert_eq!(a.retries, None);
    let (pdf, _) = render("missing-counters", &r);
    assert!(String::from_utf8_lossy(&pdf).contains("not recorded for this crawl"));

    let none = assemble(parts(None, vec![], 0));
    assert!(none.basis.crawl_activity.is_none());
    assert!(!none.summary.baseline);
    let (pdf, _) = render("no-crawl", &none);
    assert!(String::from_utf8_lossy(&pdf).contains("No crawl has been analysed yet"));
}

#[test]
fn html_and_markdown_share_the_ranking_counts_and_zone() {
    let mut r = assemble(parts(
        Some(crawl(
            None,
            json!({"retries": 84, "max_retries": 2, "rendering": "raw_html"}),
        )),
        realistic_plan(),
        1,
    ));
    r.timezone = DisplayZone::parse("+03:00").unwrap();
    let html = seo_report::html::render(&r);
    let md = seo_report::markdown::render(&r);
    for text in [&html, &md] {
        assert!(text.contains("UTC+03:00"));
        assert!(text.contains("baseline"));
        assert!(text.contains("Related findings"));
        assert!(!text.contains("root cause"));
        assert!(text.contains("Why this position"));
        assert!(
            text.contains("pages with serious issues")
                || text.contains("Pages with serious issues")
        );
        assert!(!text.contains("relative to the effort"));
        assert!(!text.contains("127.0.0.1"));
        // Outages before on-page fixes.
        let outage = text.find("Pages returning 5xx server errors").unwrap();
        let meta = text.find("Missing meta description").unwrap();
        assert!(outage < meta);
    }
    // The HTML print layout hides browser headers and footers.
    assert!(html.contains("@page{size:A4;margin:0}"));
    // Full URLs, never shortened with an ellipsis.
    assert!(html.contains(">https://www.adventures.example/safari/0/</a>"));

    let none = assemble(parts(Some(crawl(None, json!({}))), realistic_plan(), 1));
    let md = seo_report::markdown::render(&none);
    assert!(md.contains("| Retries made | not recorded for this crawl |"));
}

#[test]
fn branded_pdf_keeps_the_layout() {
    let r = assemble(parts(
        Some(crawl(None, json!({"retries": 2, "max_retries": 2}))),
        realistic_plan(),
        1,
    ));
    let brand = seo_report::pdf::Brand::new(
        "Pastory Joseph",
        Some("https://pastatrade101.com"),
        Some("#f7931a"),
    )
    .unwrap();
    let pdf = seo_report::pdf::render_branded(&r, &brand);
    if let Ok(dir) = std::env::var("PDF_OUT") {
        std::fs::write(format!("{dir}/branded.pdf"), &pdf).unwrap();
    }
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("(Pastory Joseph)"));
    assert!(text.contains("/URI (https://pastatrade101.com)"));
    assert!(!text.contains("127.0.0.1"));
}

/// A partial crawl like a real slow multilingual site: stopped at the page
/// limit with a much larger sitemap, slow answers, throttling, heavy HTML,
/// duplicate titles between language versions and orphan counts inflated by
/// the partial crawl.
fn partial_site_report() -> SiteReport {
    let mut c = crawl(
        Some("page_budget"),
        json!({
            "sitemaps": [{"url": "https://www.adventures.example/sitemap.xml", "urls": 1044}],
            "throttled_responses": 38,
            "render_attempted": 0
        }),
    );
    c.config = json!({"max_pages": 500});
    c.pages_crawled = 500;
    c.pages_failed = 0;
    c.pages_not_modified = 406;
    let heuristic = |mut i: ActionItem| {
        i.classification = "heuristic".into();
        i
    };
    let best = |mut i: ActionItem| {
        i.classification = "best_practice".into();
        i
    };
    let mut titles = best(item(
        "title.duplicate",
        "Duplicate titles",
        "content",
        "medium",
        0.8,
        223,
        223,
        "low",
        urls(3, "sw"),
    ));
    titles.example_evidence = json!([{"url": "https://www.adventures.example/sw/x", "evidence": {
        "hreflang": [{"lang": "en", "href": "https://www.adventures.example/x"}, {"lang": "sw", "href": "https://www.adventures.example/sw/x"}]
    }}]);
    let mut orphans = heuristic(item(
        "links.orphan",
        "No incoming links found within crawled pages",
        "links",
        "medium",
        0.5,
        358,
        358,
        "medium",
        urls(3, "de"),
    ));
    orphans.not_rechecked = 202;
    let plan = vec![
        titles,
        orphans,
        best(item(
            "images.missing_dimensions",
            "Images to check for reserved space",
            "performance",
            "low",
            0.6,
            499,
            499,
            "low",
            urls(3, "img"),
        )),
        heuristic(item(
            "performance.slow_server_response",
            "Slow server response time",
            "performance",
            "low",
            0.6,
            37,
            37,
            "medium",
            urls(3, "es"),
        )),
        heuristic(item(
            "http.rate_limit_recovered",
            "Crawler rate-limited, then recovered",
            "crawl_access",
            "low",
            0.9,
            38,
            38,
            "low",
            urls(3, "de"),
        )),
    ];
    let mut p = parts(Some(c), plan, 2);
    p.pages_checked = 500;
    if let Some(cov) = p.coverage.as_mut() {
        cov.counts.html_ok = 499;
        cov.counts.not_modified = 406;
        cov.timing = Timing {
            samples: 93,
            p50_ms: Some(2322.0),
            p90_ms: Some(6420.0),
            max_ms: Some(12549),
            avg_words: Some(1094.0),
            html_p50_bytes: Some(240_000.0),
            html_max_bytes: Some(617_000),
            heaviest_url: Some("https://www.adventures.example/tours".into()),
        };
    }
    assemble(p)
}

#[test]
fn partial_crawl_explains_the_score_counts_and_next_steps() {
    let r = partial_site_report();
    let h = &r.health;
    assert_eq!(h.crawl_status_label, "Partial crawl");
    assert!(h.crawl_note.contains("500-page limit"), "{}", h.crawl_note);
    assert!(h.crawl_note.contains("1,044"), "{}", h.crawl_note);
    let score = h.score.unwrap();
    assert!((50..=100).contains(&score), "{score}");
    assert_eq!(h.not_rechecked, 202);
    assert!(h.factors.len() >= 3, "{:?}", h.factors);

    let i = &r.insights;
    assert_eq!(i.caveats.len(), 1, "{:?}", i.caveats);
    assert!(i.caveats[0].text.contains("likely inflated"));
    assert!(i.caveats[0].text.contains("1,044"));
    let titles: Vec<&str> = i.fixes.iter().map(|f| f.title.as_str()).collect();
    assert_eq!(
        titles,
        [
            "Cache the pages so the server answers faster",
            "Cut the data each page carries",
            "Give images a width and height",
            "Give each language version its own title",
            "Loosen the rate limit for search engine crawlers",
        ]
    );
    assert!(i.fixes[0].text.contains("2.3 s"), "{}", i.fixes[0].text);
    assert!(
        i.fixes[1].text.contains("617 KB (/tours)"),
        "{}",
        i.fixes[1].text
    );
    let speed = i.tool_speed.as_deref().unwrap();
    assert!(speed.contains("406 pages had not changed"), "{speed}");
    assert!(speed.contains("93 pages downloaded in full"), "{speed}");
    let rerun = i.rerun.as_ref().unwrap();
    assert_eq!(rerun.suggested_max_pages, 1500);
    assert!(
        rerun.text.contains("about 544 were not checked"),
        "{}",
        rerun.text
    );

    let (pdf, _) = render("partial", &r);
    let text = String::from_utf8_lossy(&pdf);
    assert!(text.contains("TECHNICAL SEO HEALTH"));
    assert!(text.contains("PRACTICAL FIXES"));
}

#[test]
fn missing_or_failed_crawls_get_no_score() {
    // No crawl at all.
    let r = assemble(parts(None, vec![], 0));
    assert_eq!(r.health.score, None);
    assert_eq!(r.health.label, "Score unavailable");
    assert!(r.insights.is_empty());
    let (pdf, _) = render("unavailable", &r);
    assert!(String::from_utf8_lossy(&pdf).contains("No score"));
}
