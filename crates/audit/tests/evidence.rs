//! Evidence, persistence and related findings on synthetic fixtures. Nothing here
//! touches the network.

use std::collections::HashMap;

use seo_audit::{audit, Dataset, Issue, LinkInput, Observation, PageInput, SiteInput};
use seo_crawler::html::extract;
use uuid::Uuid;

const BASE: &str = "https://fixture.example";

fn obs(status: Option<u16>, error: Option<&str>) -> Observation {
    Observation {
        at: Some("2026-12-12T15:04:00Z".into()),
        status,
        error: error.map(String::from),
        ms: Some(120),
        request_id: status.filter(|s| *s >= 500).map(|_| "req-123".into()),
        retry_after_s: None,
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
        response_ms: Some(150),
        ..Default::default()
    }
}

fn failing(path: &str, status: Option<u16>, observations: Vec<Observation>) -> PageInput {
    PageInput {
        page_id: Uuid::now_v7(),
        crawl_page_id: Uuid::now_v7(),
        url: format!("{BASE}{path}"),
        state: if status.is_some() { "done" } else { "failed" }.into(),
        depth: 1,
        status,
        error_kind: status.is_none().then(|| "timeout".into()),
        observations,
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

const GOOD: &str = r#"<html lang="en"><head><title>A good page about safaris in Tanzania</title>
<meta name="description" content="A page about safaris."><meta name="viewport" content="width=device-width">
</head><body><h1>Safaris</h1><p>Plenty of text about safaris and parks and wildlife and seasons.</p></body></html>"#;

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

#[test]
fn server_errors_record_attempts_and_how_often_they_failed() {
    let home = html_page("/", GOOD);
    let reproduced = failing(
        "/a",
        Some(503),
        vec![
            obs(Some(503), None),
            obs(Some(503), None),
            obs(Some(503), None),
        ],
    );
    let once = failing("/b", Some(500), vec![obs(Some(500), None)]);
    // Failed, then answered on retry: the page itself is fine now.
    let mut intermittent = html_page("/c", GOOD);
    intermittent.observations = vec![obs(Some(503), None), obs(Some(200), None)];
    let links = vec![
        link(&home, &reproduced),
        link(&home, &once),
        link(&home, &intermittent),
    ];
    let r = audit(&dataset(
        vec![home, reproduced.clone(), once.clone(), intermittent.clone()],
        links,
    ));

    let a = find(&r.issues, "http.server_error", &reproduced.url).expect("5xx finding");
    assert_eq!(a.evidence["persistence"], "reproduced");
    assert_eq!(a.evidence["attempts"].as_array().map(Vec::len), Some(3));
    assert_eq!(a.evidence["attempts"][0]["request_id"], "req-123");
    assert!(a.evidence["linked_from"].to_string().contains(BASE));

    let b = find(&r.issues, "http.server_error", &once.url).expect("5xx finding");
    assert_eq!(b.evidence["persistence"], "observed_once");

    // Recovered on retry: reported as intermittent, never as a hard outage.
    assert!(find(&r.issues, "http.server_error", &intermittent.url).is_none());
    let c = find(&r.issues, "http.intermittent_error", &intermittent.url).expect("intermittent");
    assert_eq!(c.severity, "low");
}

#[test]
fn recovered_rate_limits_are_not_reported_as_server_availability_failures() {
    let mut limited = html_page("/limited", GOOD);
    limited.observations = vec![obs(Some(429), None), obs(Some(200), None)];
    let mut mixed = html_page("/mixed", GOOD);
    mixed.observations = vec![
        obs(Some(429), None),
        obs(Some(503), None),
        obs(Some(200), None),
    ];
    let result = audit(&dataset(vec![limited.clone(), mixed.clone()], vec![]));
    assert!(find(&result.issues, "http.rate_limit_recovered", &limited.url).is_some());
    assert!(find(&result.issues, "http.intermittent_error", &limited.url).is_none());
    assert!(find(&result.issues, "http.intermittent_error", &mixed.url).is_some());
}

#[test]
fn partial_crawls_lower_confidence_for_unlinked_sitemap_pages() {
    let mut page = html_page("/listed", GOOD);
    page.in_sitemap = true;
    let mut data = dataset(vec![page.clone()], vec![]);
    data.site.complete = false;
    let result = audit(&data);
    let finding = find(&result.issues, "links.orphan", &page.url).expect("unlinked page");
    assert_eq!(finding.confidence, 0.4);
    assert!(finding.title.contains("within crawled pages"));
}

#[test]
fn rate_limits_and_access_refusals_are_not_called_missing_pages() {
    let home = html_page("/", GOOD);
    let limited = failing(
        "/busy",
        Some(429),
        vec![obs(Some(429), None), obs(Some(429), None)],
    );
    let refused = failing("/members", Some(403), vec![obs(Some(403), None)]);
    let links = vec![link(&home, &limited), link(&home, &refused)];
    let r = audit(&dataset(
        vec![home, limited.clone(), refused.clone()],
        links,
    ));
    assert!(find(&r.issues, "http.rate_limited", &limited.url).is_some());
    assert!(find(&r.issues, "http.server_error", &limited.url).is_none());
    let f = find(&r.issues, "http.client_error", &refused.url).expect("403 finding");
    assert!(f.confidence < 0.7, "a 403 may be bot protection");
    assert!(f.evidence["note"]
        .as_str()
        .unwrap_or_default()
        .contains("bot protection"));
}

#[test]
fn broken_links_to_server_errors_are_related_to_the_failing_page() {
    let home = html_page("/", GOOD);
    let down = failing(
        "/down",
        Some(503),
        vec![obs(Some(503), None), obs(Some(503), None)],
    );
    let r = audit(&dataset(
        vec![home.clone(), down.clone()],
        vec![link(&home, &down)],
    ));
    let f = find(&r.issues, "links.broken_internal", &home.url).expect("broken link finding");
    assert_eq!(f.evidence["depends_on"], "http.server_error");
    assert_eq!(f.evidence["related"]["confirmed_cause"], false);
    let item = &f.evidence["items"][0];
    assert_eq!(item["destination_failure"], "server_error");
    assert_eq!(item["related_finding"], "http.server_error");
    assert_eq!(item["anchor"], "read more");
}

#[test]
fn sitemap_findings_say_why_and_where_from() {
    let home = html_page("/", GOOD);
    let mut down = failing(
        "/down",
        Some(503),
        vec![obs(Some(503), None), obs(Some(503), None)],
    );
    down.in_sitemap = true;
    down.sitemap_url = Some(format!("{BASE}/sitemap.xml"));
    let mut hidden = html_page(
        "/hidden",
        &GOOD.replace("<head>", "<head><meta name=\"robots\" content=\"noindex\">"),
    );
    hidden.in_sitemap = true;
    hidden.sitemap_url = Some(format!("{BASE}/sitemap.xml"));
    let r = audit(&dataset(vec![home, down.clone(), hidden.clone()], vec![]));
    let a = find(&r.issues, "sitemap.non_indexable_url", &down.url).expect("sitemap finding");
    assert_eq!(a.evidence["sitemap"], format!("{BASE}/sitemap.xml"));
    assert_eq!(a.evidence["depends_on"], "http.server_error");
    assert!(a.evidence["reason"]
        .as_str()
        .unwrap_or_default()
        .contains("503"));
    let b = find(&r.issues, "sitemap.non_indexable_url", &hidden.url).expect("sitemap finding");
    assert_eq!(b.evidence["noindex"], true);
    assert!(b.evidence.get("depends_on").is_none());
}

#[test]
fn duplicate_titles_name_the_value_and_every_url() {
    let a = html_page("/a", GOOD);
    let b = html_page("/b", GOOD);
    let r = audit(&dataset(vec![a.clone(), b.clone()], vec![]));
    let f = find(&r.issues, "title.duplicate", &a.url).expect("duplicate title");
    assert_eq!(f.evidence["value"], "A good page about safaris in Tanzania");
    let urls = f.evidence["urls"].to_string();
    assert!(urls.contains(&a.url) && urls.contains(&b.url));
    assert!(f.evidence["method"].is_string());
    assert_eq!(f.evidence["language"], "en");
    assert_eq!(
        f.evidence["canonical"],
        a.canonical_abs.expect("canonical resolved")
    );
}

#[test]
fn javascript_shells_lower_confidence_on_missing_content() {
    let shell = r#"<html lang="en"><head><title>App</title><meta name="viewport" content="width=device-width"></head>
<body><div id="root"></div><script src="/app.js"></script></body></html>"#;
    let p = html_page("/app", shell);
    let plain = html_page(
        "/plain",
        r#"<html lang="en"><head><title>Plain page without a heading</title></head><body><p>Words here.</p></body></html>"#,
    );
    let r = audit(&dataset(vec![p.clone(), plain.clone()], vec![]));
    let js = find(&r.issues, "headings.h1_missing", &p.url).expect("missing h1 on shell");
    let raw = find(&r.issues, "headings.h1_missing", &plain.url).expect("missing h1 on plain page");
    assert_eq!(js.evidence["js_dependent"], true);
    assert_eq!(js.evidence["source"], "raw_html");
    assert!(js.confidence < raw.confidence);
}

#[test]
fn slow_answers_are_server_time_not_core_web_vitals() {
    let mut p = html_page("/slow", GOOD);
    p.response_ms = Some(4_500);
    let r = audit(&dataset(vec![p.clone()], vec![]));
    let f = find(&r.issues, "performance.slow_server_response", &p.url).expect("slow finding");
    assert_eq!(f.evidence["response_ms"], 4_500);
    assert!(!f.title.to_lowercase().contains("core web vitals"));
}

#[test]
fn images_sized_by_inline_style_are_not_flagged() {
    let html = GOOD.replace(
        "</p>",
        r#"</p><img src="/a.jpg" alt="a" style="aspect-ratio: 4 / 3; width: 100%"><img src="/b.jpg" alt="b">"#,
    );
    let p = html_page("/img", &html);
    let r = audit(&dataset(vec![p.clone()], vec![]));
    let f = find(&r.issues, "images.missing_dimensions", &p.url).expect("one unsized image");
    assert_eq!(f.evidence["count"], 1);
}

#[test]
fn http_404_timeout_and_recovery_have_consistent_persistence() {
    use seo_audit::Persistence;
    assert_eq!(
        failing("/gone", Some(404), vec![obs(Some(404), None)]).persistence(),
        Persistence::ObservedOnce
    );
    assert_eq!(
        failing(
            "/busy",
            Some(503),
            vec![obs(Some(503), None), obs(Some(503), None)]
        )
        .persistence(),
        Persistence::Reproduced
    );
    assert_eq!(
        failing("/timeout", None, vec![obs(None, Some("timeout"))]).persistence(),
        Persistence::ObservedOnce
    );
    assert_eq!(
        failing(
            "/recovered",
            Some(200),
            vec![obs(Some(503), None), obs(Some(200), None)]
        )
        .persistence(),
        Persistence::Intermittent
    );
}

#[test]
fn rendered_content_is_compared_without_calling_a_present_heading_missing() {
    let mut page = html_page("/dynamic", "<html><head><title>Raw</title></head><body><div id='app'></div><script src='/app.js'></script></body></html>");
    page.rendered_html = Some(extract("<html><head><title>Rendered title</title><link rel='canonical' href='/canonical'></head><body><h1>JavaScript heading</h1><a href='/new'>New link</a></body></html>", "seointelligencebot"));
    page.render_info = Some(serde_json::json!({"blocked_resources": 1}));
    let result = audit(&dataset(vec![page.clone()], vec![]));
    let comparison = find(&result.issues, "javascript.rendered_difference", &page.url)
        .expect("rendered difference");
    assert_eq!(comparison.evidence["source"], "raw_html_and_rendered_html");
    assert_eq!(comparison.evidence["raw_title"], "Raw");
    assert_eq!(comparison.evidence["rendered_title"], "Rendered title");
    assert_eq!(comparison.evidence["rendered_h1"][0], "JavaScript heading");
    assert_eq!(comparison.evidence["added_links"][0], "/new");
    assert!(find(&result.issues, "headings.h1_missing", &page.url).is_none());
}
