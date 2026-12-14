//! End to end: API → job → crawler → audit → findings, against a local
//! fixture website. The fixture's hostname resolves only through a static
//! resolver to 127.0.0.1 (allow-listed for tests), so nothing leaves the
//! machine. All site content below is a test fixture, not real data.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use axum::Router;
use common::TestApp;
use seo_job_engine::{Worker, WorkerSettings};
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

pub const HOST: &str = "crawl-fixture.net";

#[derive(Default)]
pub struct Fixture {
    /// When true the broken link target exists.
    pub fixed: AtomicBool,
    /// 0: noindex, 1: server error, 2: indexable.
    pub draft_state: AtomicU8,
}

fn html(title: &str, desc: &str, h1: &str, body: &str) -> String {
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>{title}</title><meta name=\"description\" content=\"{desc}\"></head>\
         <body><h1>{h1}</h1>{body}</body></html>"
    )
}

fn page(s: String) -> Response {
    ([("content-type", "text/html; charset=utf-8")], s).into_response()
}

const FILLER: &str = "<p>Visitors planning a trip to the coast often ask about the best season, \
    local transport, quiet beaches, family friendly guesthouses, fresh seafood markets, guided \
    walking routes, ferry timetables, sunrise viewpoints and the small museums that explain the \
    history of the old harbour town and its fishing traditions across several generations.</p>";

async fn home() -> Response {
    page(html(
        "Coastal Trips | Fixture",
        "Plan coastal trips with local guides, ferry tips and harbour walks.",
        "Coastal trips",
        &format!(
            "{FILLER}<a href=\"/about\">About</a> <a href=\"/guides/harbour-walk\">Harbour walk</a> \
             <a href=\"/draft\">Draft</a> <a href=\"/missing\">Old offer</a> <a href=\"/old-about\">About (old link)</a> \
             <a href=\"/private/area\">Staff</a> <img src=\"/logo.png\">"
        ),
    ))
}

async fn about(headers: HeaderMap) -> Response {
    const ETAG: &str = "\"about-v1\"";
    if headers.get("if-none-match").and_then(|v| v.to_str().ok()) == Some(ETAG) {
        return (StatusCode::NOT_MODIFIED, [("etag", ETAG)]).into_response();
    }
    let body = html(
        "About | Fixture",
        "Who we are and how our local guides plan coastal trips.",
        "Our local guides",
        &format!("{FILLER}<a href=\"/\">Home</a> <a href=\"/guides/harbour-walk\">Walk</a> <a href=\"/hostile\">Notes</a>"),
    );
    (
        [("content-type", "text/html; charset=utf-8"), ("etag", ETAG)],
        body,
    )
        .into_response()
}

async fn harbour_walk() -> Response {
    page(html(
        "About | Fixture",
        "A two hour walk around the old harbour with our local guides.",
        "Harbour walk",
        &format!("{FILLER}<p>Booking is easy with our local guides.</p><a href=\"/\">Home</a>"),
    ))
}

async fn missing(State(f): State<Arc<Fixture>>) -> Response {
    if f.fixed.load(Ordering::SeqCst) {
        page(html(
            "Offers | Fixture",
            "Current seasonal offers for coastal trips and harbour walks.",
            "Offers",
            &format!("{FILLER}<a href=\"/\">Home</a>"),
        ))
    } else {
        (StatusCode::NOT_FOUND, "not found").into_response()
    }
}

async fn noindex(State(f): State<Arc<Fixture>>) -> Response {
    match f.draft_state.load(Ordering::SeqCst) {
        1 => (StatusCode::SERVICE_UNAVAILABLE, "temporarily unavailable").into_response(),
        2 => page(html("Draft | Fixture", "A description", "Draft", FILLER)),
        _ => page(
            "<!doctype html><html lang=\"en\"><head><title>Draft | Fixture</title>\
            <meta name=\"robots\" content=\"noindex\"></head><body><h1>Draft</h1></body></html>"
                .into(),
        ),
    }
}

/// Hostile content: the report must show it as text, never as markup.
async fn hostile() -> Response {
    page(
        "<!doctype html><html lang=\"en\"><head><title><script>alert(1)</script> Notes</title></head>\
         <body><h1>\"><img src=x onerror=alert(2)></h1><p>short</p></body></html>"
            .into(),
    )
}

async fn orphan() -> Response {
    page(html(
        "Ferry timetable | Fixture",
        "Ferry departures to the islands, updated for the current season.",
        "Ferry timetable",
        FILLER,
    ))
}

pub async fn start_fixture(f: Arc<Fixture>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{HOST}:{}", addr.port());
    let robots = format!("User-agent: *\nDisallow: /private\nSitemap: {base}/sitemap.xml\n");
    let sitemap = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\
         <url><loc>{base}/</loc></url><url><loc>{base}/about</loc></url>\
         <url><loc>{base}/draft</loc></url><url><loc>{base}/ferry</loc></url></urlset>"
    );
    let app = Router::new()
        .route("/", get(home))
        .route("/about", get(about))
        .route("/guides/harbour-walk", get(harbour_walk))
        .route("/missing", get(missing))
        .route(
            "/old-about",
            get(|| async { Redirect::permanent("/about") }),
        )
        .route("/draft", get(noindex))
        .route("/ferry", get(orphan))
        .route("/hostile", get(hostile))
        .route(
            "/logo.png",
            get(|| async { ([("content-type", "image/png")], vec![0u8; 16]) }),
        )
        .route("/robots.txt", get(move || async move { robots }))
        .route(
            "/sitemap.xml",
            get(move || async move { ([("content-type", "application/xml")], sitemap) }),
        )
        .with_state(f);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

pub fn worker(app: &TestApp) -> Worker {
    let resolver = seo_fetch::StaticResolver::new().with(HOST, IpAddr::V4(Ipv4Addr::LOCALHOST));
    Worker::new(
        app.db.worker.clone(),
        seo_worker::registry(
            common::worker_deps_with(resolver, Arc::default()),
            Duration::from_secs(86_400),
        ),
        WorkerSettings {
            worker_id: "crawl-test".into(),
            concurrency: 2,
            lease: Duration::from_secs(60),
            poll_interval: Duration::from_millis(50),
            shutdown_grace: Duration::from_secs(5),
        },
    )
}

/// Website pointing at the fixture, crawled without politeness delay.
pub async fn fixture_site(app: &TestApp, org: Uuid, port: u16) -> Uuid {
    let (_, website) = app.site(&app.admin_token, org, HOST).await;
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/environments"),
            Some(&app.admin_token),
            Some(json!({"name": "Production", "kind": "production", "base_url": format!("http://{HOST}:{port}")})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let (s, b) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org}/websites/{website}"),
            Some(&app.admin_token),
            Some(json!({"crawl_config": {"min_delay_ms": 0, "concurrency_per_host": 4, "check_external_links": false}})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    website
}

/// Starts a crawl through the API and runs the worker until it finishes.
async fn crawl(app: &TestApp, w: &Worker, org: Uuid, website: Uuid) -> Value {
    let (s, c) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{c}");
    let id = c["id"].as_str().unwrap().to_string();
    for _ in 0..20 {
        w.run_once(4).await.unwrap();
        let (_, c) = app
            .call(
                "GET",
                &format!("/api/v1/orgs/{org}/crawls/{id}"),
                Some(&app.admin_token),
                None,
            )
            .await;
        if c["status"] == "completed" && !c["analysis"].is_null() {
            return c;
        }
        assert!(
            !matches!(c["status"].as_str(), Some("failed" | "cancelled")),
            "crawl ended badly: {c}"
        );
    }
    panic!("crawl did not complete");
}

async fn findings(app: &TestApp, org: Uuid, website: Uuid, status: &str) -> Vec<Value> {
    let (s, b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/findings?status={status}&limit=100"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b["items"].as_array().unwrap().clone()
}

fn has(list: &[Value], rule: &str, url_suffix: Option<&str>) -> bool {
    list.iter().any(|f| {
        f["rule_id"] == rule
            && url_suffix.is_none_or(|u| f["url"].as_str().is_some_and(|x| x.ends_with(u)))
    })
}

fn rules(list: &[Value]) -> Vec<String> {
    let mut r: Vec<String> = list
        .iter()
        .map(|f| {
            format!(
                "{} {}",
                f["rule_id"].as_str().unwrap(),
                f["url"].as_str().unwrap_or("-")
            )
        })
        .collect();
    r.sort();
    r
}

#[tokio::test]
async fn crawl_finds_issues_verifies_fixes_and_detects_regressions() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fixture::default());
    let addr = start_fixture(fx.clone()).await;
    let org = app.org("crawl-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let w = worker(&app);

    // ---- first crawl
    let c1 = crawl(&app, &w, org, website).await;
    assert!(c1["pages_crawled"].as_i64().unwrap() >= 6, "{c1}");
    assert!(c1["stop_reason"].is_null(), "{c1}");

    let open = findings(&app, org, website, "open").await;
    let summary = rules(&open);
    for (rule, url) in [
        ("links.broken_internal", None),
        ("http.client_error", Some("/missing")),
        ("links.to_redirect", None),
        ("robots.blocked_linked", None),
        ("images.missing_alt", None),
        ("title.duplicate", None),
        ("sitemap.non_indexable_url", None),
        ("links.orphan", Some("/ferry")),
    ] {
        assert!(
            has(&open, rule, url),
            "expected {rule} {url:?} in {summary:#?}"
        );
    }
    for f in &open {
        assert!(!f["recommendation"].as_str().unwrap().is_empty(), "{f}");
        assert!(
            ["error", "best_practice", "heuristic", "experimental"]
                .contains(&f["classification"].as_str().unwrap()),
            "{f}"
        );
    }

    // The robots-disallowed URL was never fetched.
    let (_, pages) = app
        .call(
            "GET",
            &format!(
                "/api/v1/orgs/{org}/crawls/{}/pages?state=skipped",
                c1["id"].as_str().unwrap()
            ),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert!(
        pages["items"].as_array().unwrap().iter().any(|p| p["url"]
            .as_str()
            .unwrap()
            .contains("/private/")
            && p["skip_reason"] == "robots"),
        "{pages}"
    );

    // Owner-facing outputs.
    let (s, plan) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/action-plan"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let plan = plan.as_array().unwrap();
    assert!(!plan.is_empty());
    let scores: Vec<f64> = plan
        .iter()
        .map(|p| p["priority_score"].as_f64().unwrap())
        .collect();
    assert!(
        scores.windows(2).all(|w| w[0] >= w[1]),
        "plan is ranked: {scores:?}"
    );
    let (s, report) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/report"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{report}");
    assert!(
        report["basis"]
            .as_str()
            .unwrap()
            .contains("not ranking or traffic data"),
        "{report}"
    );
    assert!(!report["top_actions"].as_array().unwrap().is_empty());

    // Full report: JSON for the dashboard, HTML and Markdown exports.
    let (s, full) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/report/full"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{full}");
    assert_eq!(full["schema_version"], 1);
    assert_eq!(full["basis"]["complete"], true, "{}", full["basis"]);
    assert!(
        full["summary"]["pages_checked"].as_i64().unwrap() >= 6,
        "{}",
        full["summary"]
    );
    assert!(
        full["summary"]["headline"]
            .as_str()
            .unwrap()
            .contains("remain open"),
        "{}",
        full["summary"]
    );
    assert!(
        full["summary"]["changes_since_previous_crawl"]["opened"]
            .as_i64()
            .unwrap()
            > 0
    );
    assert!(!full["action_plan"].as_array().unwrap().is_empty());
    assert!(!full["findings"]["by_category"]
        .as_array()
        .unwrap()
        .is_empty());
    assert!(!full["worst_pages"].as_array().unwrap().is_empty());
    assert!(full["link_structure"]["orphan_pages"].as_i64().unwrap() >= 1);
    assert!(!full["link_structure"]["top_pages"]
        .as_array()
        .unwrap()
        .is_empty());
    let classes = full["coverage"]["status_classes"].as_array().unwrap();
    assert!(classes.iter().any(|b| b["key"] == "4xx"), "{classes:?}");
    assert!(full["coverage"]["timing"]["samples"].as_i64().unwrap() >= 6);
    assert_eq!(full["trend"].as_array().unwrap().len(), 1);
    assert!(
        full["trend"][0]["open_by_severity"]["high"]
            .as_i64()
            .unwrap()
            >= 1,
        "{}",
        full["trend"]
    );
    assert!(
        full["basis"]["limitations"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l.as_str().unwrap().contains("JavaScript")),
        "limitations state what was not analysed"
    );

    let res = app
        .send(
            axum::http::Request::get(format!(
                "/api/v1/orgs/{org}/websites/{website}/report/full?format=html&download=true"
            ))
            .header("authorization", format!("Bearer {}", app.admin_token))
            .body(axum::body::Body::empty())
            .unwrap(),
        )
        .await;
    let html = res.1.as_str().unwrap().to_string();
    assert_eq!(res.0, StatusCode::OK);
    assert!(html.starts_with("<!doctype html>"));
    assert!(html.contains("Fix these first"));
    // Optional: keep a sample for visual review (fixture data, not a real site).
    if let Ok(path) = std::env::var("SEO_REPORT_SAMPLE") {
        std::fs::write(path, &html).unwrap();
    }
    assert!(
        !html.contains("<script"),
        "no script tags, even from hostile page content"
    );
    assert!(!html.contains("<img"), "no injected images");
    let raw = app
        .router
        .clone()
        .oneshot(
            axum::http::Request::get(format!(
                "/api/v1/orgs/{org}/websites/{website}/report/full?format=html&download=true"
            ))
            .header("authorization", format!("Bearer {}", app.admin_token))
            .body(axum::body::Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    let csp = raw.headers()["content-security-policy"].to_str().unwrap();
    assert!(
        csp.contains("default-src 'none'") && csp.contains("sandbox"),
        "{csp}"
    );
    assert!(raw.headers()["content-disposition"]
        .to_str()
        .unwrap()
        .contains("seo-report-crawl-fixture.net"));

    let (s, md) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/report/full?format=markdown"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let md = md.as_str().unwrap();
    assert!(md.starts_with("# Technical SEO report"), "{md}");
    assert!(!md.contains("<script") && !md.contains("<img"));
    // PDF: a real file download, times printed in the requested zone.
    let raw = app
        .router
        .clone()
        .oneshot(
            axum::http::Request::get(format!(
                "/api/v1/orgs/{org}/websites/{website}/report/full?format=pdf&tz=%2B03:00&brand_name=Acme%20Studio&brand_accent=%23f7931a"
            ))
            .header("authorization", format!("Bearer {}", app.admin_token))
            .body(axum::body::Body::empty())
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(raw.status(), StatusCode::OK);
    assert_eq!(raw.headers()["content-type"], "application/pdf");
    let disposition = raw.headers()["content-disposition"].to_str().unwrap();
    assert!(disposition.contains(".pdf"), "{disposition}");
    let bytes = axum::body::to_bytes(raw.into_body(), 20_000_000)
        .await
        .unwrap();
    assert!(bytes.starts_with(b"%PDF-"));
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.contains("UTC+03:00"));
    assert!(text.contains("(Acme Studio)"));
    assert!(!text.contains("127.0.0.1") && !text.contains("localhost"));
    for bad in [
        "format=docx",
        "format=pdf&tz=Mars",
        "format=pdf&tz=%2B20:00",
        "format=pdf&brand_accent=red",
    ] {
        let (s, _) = app
            .call(
                "GET",
                &format!("/api/v1/orgs/{org}/websites/{website}/report/full?{bad}"),
                Some(&app.admin_token),
                None,
            )
            .await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
    }

    // Per-page report with snapshot.
    let home_finding = open
        .iter()
        .find(|f| f["rule_id"] == "images.missing_alt")
        .unwrap();
    let page_id = home_finding["page_id"].as_str().unwrap();
    let (s, pr) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/pages/{page_id}"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{pr}");
    assert_eq!(pr["latest_snapshot"]["title"], "Coastal Trips | Fixture");
    assert!(pr["open_findings"]
        .as_array()
        .unwrap()
        .iter()
        .any(|f| f["rule_id"] == "images.missing_alt"));

    // A second crawl cannot start while... (none active now) — and a start
    // while one is queued is refused.
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    // Let the queued one run (it is the "fix verification" crawl below).

    // ---- the owner fixes the broken link target; the next crawl verifies it
    fx.fixed.store(true, Ordering::SeqCst);
    let mut c2 = Value::Null;
    for _ in 0..20 {
        w.run_once(4).await.unwrap();
        let (_, list) = app
            .call(
                "GET",
                &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
                Some(&app.admin_token),
                None,
            )
            .await;
        let last = list["items"].as_array().unwrap().last().unwrap().clone();
        if last["status"] == "completed" && !last["analysis"].is_null() {
            c2 = last;
            break;
        }
    }
    assert!(!c2.is_null(), "second crawl did not finish");
    assert!(
        c2["pages_not_modified"].as_i64().unwrap() >= 1,
        "conditional GET reused /about: {c2}"
    );
    let open2 = findings(&app, org, website, "open").await;
    assert!(
        !has(&open2, "links.broken_internal", None),
        "{:#?}",
        rules(&open2)
    );
    let resolved = findings(&app, org, website, "resolved").await;
    assert!(
        has(&resolved, "links.broken_internal", None),
        "{:#?}",
        rules(&resolved)
    );
    // Unrelated findings stay open.
    assert!(has(&open2, "images.missing_alt", None));

    // History shows the verified resolution.
    let fid = resolved
        .iter()
        .find(|f| f["rule_id"] == "links.broken_internal")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (_, detail) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/findings/{fid}"),
            Some(&app.admin_token),
            None,
        )
        .await;
    let kinds: Vec<&str> = detail["history"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["opened", "resolved"], "{detail}");

    // ---- it breaks again: regression
    fx.fixed.store(false, Ordering::SeqCst);
    crawl(&app, &w, org, website).await;
    let open3 = findings(&app, org, website, "open").await;
    let again = open3
        .iter()
        .find(|f| f["rule_id"] == "links.broken_internal")
        .expect("reopened");
    assert_eq!(
        again["id"].as_str().unwrap(),
        fid,
        "same finding is reopened, not duplicated"
    );
    assert_eq!(again["regression_count"], 1);

    // ---- people can ignore a finding but not mark it resolved
    let (s, b) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org}/findings/{fid}"),
            Some(&app.admin_token),
            Some(json!({"status": "resolved"})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    let (s, b) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org}/findings/{fid}"),
            Some(&app.admin_token),
            Some(json!({"status": "ignored", "note": "offer page retired on purpose"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["status"], "ignored");

    // ---- tenant isolation: another organization sees none of it
    let other = app.org("crawl-other").await;
    let outsider = app.member(other, "outsider@crawl.test", "admin").await;
    let c1_id = c1["id"].as_str().unwrap();
    for path in [
        format!("/api/v1/orgs/{other}/crawls/{c1_id}"),
        format!("/api/v1/orgs/{other}/findings/{fid}"),
        format!("/api/v1/orgs/{other}/pages/{page_id}"),
        format!("/api/v1/orgs/{other}/websites/{website}/report"),
        format!("/api/v1/orgs/{other}/websites/{website}/report/full"),
    ] {
        let (s, _) = app.call("GET", &path, Some(&outsider), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    let (s, b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{other}/websites/{website}/findings"),
            Some(&outsider),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    assert!(b["items"].as_array().unwrap().is_empty());
    // And cannot use their own org id to start a crawl of this website.
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{other}/websites/{website}/crawls"),
            Some(&outsider),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Wrong org in the path for a real member: forbidden, not leaked.
    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/crawls/{c1_id}"),
            Some(&outsider),
            None,
        )
        .await;
    assert!(
        matches!(s, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND),
        "{s}"
    );
}

#[tokio::test]
async fn noindex_survives_failed_recheck_then_is_fixed_and_can_return() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fixture::default());
    let addr = start_fixture(fx.clone()).await;
    let org = app.org("lifecycle-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let w = worker(&app);

    crawl(&app, &w, org, website).await;
    let first = findings(&app, org, website, "open").await;
    let finding = first
        .iter()
        .find(|f| {
            f["rule_id"] == "indexability.noindex_linked"
                && f["url"].as_str().unwrap_or_default().ends_with("/draft")
        })
        .expect("noindex first observed");
    let id = finding["id"].as_str().unwrap().to_string();
    assert_eq!(finding["latest_state"], "new");

    fx.draft_state.store(1, Ordering::SeqCst);
    crawl(&app, &w, org, website).await;
    let open = findings(&app, org, website, "open").await;
    let carried = open.iter().find(|f| f["id"] == id).unwrap();
    assert_eq!(carried["latest_state"], "not_rechecked");
    assert_eq!(carried["latest_http_status"], 503);
    let (_, report) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/report/full"),
            Some(&app.admin_token),
            None,
        )
        .await;
    let group = report["all_issue_groups"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["rule_id"] == "indexability.noindex_linked")
        .unwrap();
    assert_eq!(group["observed_latest"], 0);
    assert_eq!(group["not_rechecked"], 1);
    assert_eq!(group["example_evidence"][0]["latest_http_status"], 503);
    assert!(group["example_evidence"][0]["last_observed_at"]
        .as_str()
        .is_some());

    fx.draft_state.store(2, Ordering::SeqCst);
    crawl(&app, &w, org, website).await;
    assert!(findings(&app, org, website, "resolved")
        .await
        .iter()
        .any(|f| f["id"] == id && f["latest_state"] == "resolved"));
    fx.draft_state.store(0, Ordering::SeqCst);
    crawl(&app, &w, org, website).await;
    let returned = findings(&app, org, website, "open").await;
    let finding = returned
        .iter()
        .find(|f| f["id"] == id)
        .expect("same finding returned");
    assert_eq!(finding["regression_count"], 1);
    assert_eq!(finding["latest_state"], "returned");
}

#[tokio::test]
async fn crawl_can_be_paused_resumed_and_cancelled() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fixture::default());
    let addr = start_fixture(fx).await;
    let org = app.org("crawl-ctl").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let w = worker(&app);

    let (_, c) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&app.admin_token),
            None,
        )
        .await;
    let id = c["id"].as_str().unwrap();
    // Queued crawls pause immediately.
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/crawls/{id}/pause"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["status"], "paused");
    // The queued job sees a paused crawl and does nothing.
    w.run_once(4).await.unwrap();
    let (_, b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/crawls/{id}"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(b["status"], "paused");
    assert_eq!(b["pages_crawled"], 0);
    // Pausing again is a state conflict.
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/crawls/{id}/pause"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // Resume runs it to completion.
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/crawls/{id}/resume"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    for _ in 0..20 {
        w.run_once(4).await.unwrap();
        let (_, b) = app
            .call(
                "GET",
                &format!("/api/v1/orgs/{org}/crawls/{id}"),
                Some(&app.admin_token),
                None,
            )
            .await;
        if b["status"] == "completed" {
            break;
        }
    }
    let (_, b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/crawls/{id}"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(b["status"], "completed", "{b}");

    // Cancel a queued crawl.
    let (_, c) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&app.admin_token),
            None,
        )
        .await;
    let id = c["id"].as_str().unwrap();
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/crawls/{id}/cancel"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["status"], "cancelled");
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/crawls/{id}/resume"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // Viewers can read but not start crawls.
    let viewer = app.member(org, "viewer@crawl.test", "viewer").await;
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/crawls/{id}"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn javascript_rendering_can_be_requested() {
    let app = TestApp::new().await;
    let org = app.org("crawl-js").await;
    let (_, website) = app.site(&app.admin_token, org, "js-fixture.net").await;
    let (s, _) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org}/websites/{website}"),
            Some(&app.admin_token),
            Some(json!({"crawl_config": {"render_javascript": true}})),
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{b}");
    assert_eq!(b["config"]["render_javascript"], true, "{b}");
}

#[tokio::test]
async fn javascript_sample_reaches_report_and_failed_rechecks_stay_open() {
    if std::env::var_os("SEO_TEST_RENDERER").is_none() {
        return;
    }
    let app = TestApp::new().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = Router::new()
        .route("/", get(|| async { page("<html><head><title>Raw title</title></head><body><div id='app'></div><script src='/app.js'></script></body></html>".into()) }))
        .route("/app.js", get(|| async { ([("content-type", "application/javascript")], "document.title='Rendered title'; document.querySelector('#app').innerHTML='<h1>Rendered heading</h1><a href=\"/new\">New link</a>'; fetch('http://127.0.0.1:9999/private').catch(() => {});") }))
        .route("/robots.txt", get(|| async { "User-agent: *\nAllow: /\n" }))
        .route("/sitemap.xml", get(|| async { StatusCode::NOT_FOUND }));
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let org = app.org("render-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let (status, _) = app.call("PATCH", &format!("/api/v1/orgs/{org}/websites/{website}"), Some(&app.admin_token), Some(json!({"crawl_config":{"render_javascript":true,"max_pages":10,"min_delay_ms":0,"check_external_links":false}}))).await;
    assert_eq!(status, StatusCode::OK);
    let w = worker(&app);
    let first = crawl(&app, &w, org, website).await;
    assert_eq!(first["stats"]["render_success"], 1, "{first}");
    let open = findings(&app, org, website, "open").await;
    let difference = open
        .iter()
        .find(|f| f["rule_id"] == "javascript.rendered_difference")
        .expect("comparison finding");
    assert_eq!(difference["evidence"]["raw_title"], "Raw title");
    assert_eq!(difference["evidence"]["rendered_title"], "Rendered title");
    assert_eq!(difference["evidence"]["rendered_h1"][0], "Rendered heading");
    assert!(!has(&open, "headings.h1_missing", None));
    let id = difference["id"].as_str().unwrap().to_string();
    let (_, report) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/report/full"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert!(report["basis"]["limitations"]
        .to_string()
        .contains("1 of 1 attempted"));

    // A later raw-only crawl cannot resolve the old browser comparison.
    let (status, _) = app.call("PATCH", &format!("/api/v1/orgs/{org}/websites/{website}"), Some(&app.admin_token), Some(json!({"crawl_config":{"render_javascript":false,"max_pages":10,"min_delay_ms":0,"check_external_links":false}}))).await;
    assert_eq!(status, StatusCode::OK);
    crawl(&app, &w, org, website).await;
    let open = findings(&app, org, website, "open").await;
    assert!(
        open.iter()
            .any(|f| f["id"] == id && f["latest_state"] == "not_rechecked"),
        "{open:#?}"
    );
}

// ---- Second fixture: a site that changes between crawls (test fixture content).

#[derive(Default)]
struct ChangingSite {
    /// After the first crawl, /gone is no longer linked from anywhere.
    unlinked: AtomicBool,
}

async fn changing_home(State(s): State<Arc<ChangingSite>>) -> Response {
    let old = if s.unlinked.load(Ordering::SeqCst) {
        ""
    } else {
        "<a href=\"/gone\">Old page</a>"
    };
    page(html(
        "Island Ferries | Fixture",
        "Ferry routes between the islands, with timetables and fares.",
        "Island ferries",
        &format!(
            "{FILLER}<a href=\"/routes\">Routes</a> <a href=\"/routes-print\">Print</a> {old}"
        ),
    ))
}

async fn ferry_routes() -> Response {
    page(html(
        "Ferry routes | Fixture",
        "Every ferry route between the islands and the mainland harbour.",
        "Ferry routes",
        &format!("{FILLER}<a href=\"/\">Home</a>"),
    ))
}

/// Print view whose canonical names /routes: not indexable itself.
async fn ferry_routes_print() -> Response {
    page(format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Ferry routes (print) | Fixture</title>\
         <meta name=\"description\" content=\"Printable list of every ferry route.\">\
         <link rel=\"canonical\" href=\"/routes\"></head>\
         <body><h1>Ferry routes, print view</h1>{FILLER}<a href=\"/\">Home</a></body></html>"
    ))
}

async fn start_changing_site(s: Arc<ChangingSite>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base = format!("http://{HOST}:{}", addr.port());
    let robots = format!("User-agent: *\nSitemap: {base}/sitemap.xml\n");
    // Image sitemap entries: <image:loc> must not be read as the page URL.
    let sitemap = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\
         <urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" \
                 xmlns:image=\"http://www.google.com/schemas/sitemap-image/1.1\">\
         <url><loc>{base}/</loc><image:image><image:loc>{base}/img/hero.webp</image:loc></image:image></url>\
         <url><loc>{base}/routes</loc><image:image><image:loc>{base}/img/map.webp</image:loc></image:image></url>\
         </urlset>"
    );
    let app = Router::new()
        .route("/", get(changing_home))
        .route("/routes", get(ferry_routes))
        .route("/routes-print", get(ferry_routes_print))
        .route(
            "/gone",
            get(|| async { (StatusCode::NOT_FOUND, "not found").into_response() }),
        )
        .route("/robots.txt", get(move || async move { robots }))
        .route(
            "/sitemap.xml",
            get(move || async move { ([("content-type", "application/xml")], sitemap) }),
        )
        .with_state(s);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

async fn crawl_pages(app: &TestApp, org: Uuid, crawl_id: &str) -> Vec<Value> {
    let (s, b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/crawls/{crawl_id}/pages?limit=100"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b["items"].as_array().unwrap().clone()
}

async fn timing_samples(app: &TestApp, org: Uuid, website: Uuid) -> i64 {
    let (s, full) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/report/full"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{full}");
    full["coverage"]["timing"]["samples"].as_i64().unwrap()
}

#[tokio::test]
async fn image_sitemaps_canonical_indexability_timing_and_vanished_urls() {
    let app = TestApp::new().await;
    let site = Arc::new(ChangingSite::default());
    let addr = start_changing_site(site.clone()).await;
    let org = app.org("changing-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let w = worker(&app);

    // ---- first crawl
    let c1 = crawl(&app, &w, org, website).await;
    let pages1 = crawl_pages(&app, org, c1["id"].as_str().unwrap()).await;
    let url_of = |p: &Value| p["url"].as_str().unwrap().to_string();

    // Image sitemap entries did not produce glued page URLs.
    assert!(
        pages1.iter().all(|p| !url_of(p).contains("/img/")),
        "{:#?}",
        pages1.iter().map(url_of).collect::<Vec<_>>()
    );
    let routes = pages1
        .iter()
        .find(|p| url_of(p).ends_with("/routes"))
        .unwrap();
    assert_eq!(routes["in_sitemap"], true, "{routes}");
    assert_eq!(routes["indexable"], true, "{routes}");
    // Canonicalised to /routes: not indexable, same rule as the audit.
    let print = pages1
        .iter()
        .find(|p| url_of(p).ends_with("/routes-print"))
        .unwrap();
    assert_eq!(print["indexable"], false, "{print}");

    let open1 = findings(&app, org, website, "open").await;
    assert!(
        has(&open1, "http.client_error", Some("/gone")),
        "{:#?}",
        rules(&open1)
    );
    assert!(
        !open1
            .iter()
            .any(|f| f["url"].as_str().unwrap_or("").contains("/img/")),
        "{:#?}",
        rules(&open1)
    );
    assert!(timing_samples(&app, org, website).await >= 3);

    // ---- /gone is no longer linked anywhere; the next complete crawl never reaches it
    site.unlinked.store(true, Ordering::SeqCst);
    let c2 = crawl(&app, &w, org, website).await;
    assert!(c2["stop_reason"].is_null(), "{c2}");
    let pages2 = crawl_pages(&app, org, c2["id"].as_str().unwrap()).await;
    assert!(pages2.iter().all(|p| !url_of(p).ends_with("/gone")));

    // No request was made to /gone, so its old finding is not verified fixed.
    let open2 = findings(&app, org, website, "open").await;
    assert!(
        has(&open2, "http.client_error", Some("/gone")),
        "{:#?}",
        rules(&open2)
    );
    let resolved = findings(&app, org, website, "resolved").await;
    assert!(!has(&resolved, "http.client_error", Some("/gone")));

    // /routes and /routes-print did not change, so no new snapshots were
    // written; their response times are still counted.
    let unchanged = pages2.iter().filter(|p| p["changed"] == false).count();
    assert!(unchanged >= 2, "{pages2:#?}");
    assert!(timing_samples(&app, org, website).await >= 3);
}

// ---- Third fixture: one slow page among many fast ones (test fixture content).

/// Fast pages the slow page waits for. More than one claim round of the old
/// batch runner (2 × concurrency 4), so a runner that waits for the slowest
/// page of a batch before claiming more can never release it.
const FAST_PAGES: usize = 12;

#[derive(Default)]
struct SlowSite {
    fast_served: std::sync::atomic::AtomicUsize,
    /// Set when /slow answered because every fast page had already been
    /// fetched, rather than after giving up.
    released_by_others: AtomicBool,
}

async fn start_slow_site(s: Arc<SlowSite>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let links: String = std::iter::once("<a href=\"/slow\">Slow</a>".to_string())
        .chain((1..=FAST_PAGES).map(|i| format!(" <a href=\"/p{i}\">Page {i}</a>")))
        .collect();
    let home_html = html(
        "Harbour notes | Fixture",
        "Short notes about the harbour, one page per topic.",
        "Harbour notes",
        &format!("{FILLER}{links}"),
    );
    let app = Router::new()
        .route("/", get(move || async move { page(home_html) }))
        .route(
            "/slow",
            get(|State(s): State<Arc<SlowSite>>| async move {
                let deadline = tokio::time::Instant::now() + Duration::from_secs(15);
                while s.fast_served.load(Ordering::SeqCst) < FAST_PAGES
                    && tokio::time::Instant::now() < deadline
                {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                let released = s.fast_served.load(Ordering::SeqCst) >= FAST_PAGES;
                s.released_by_others.store(released, Ordering::SeqCst);
                page(html(
                    "Slow page | Fixture",
                    "A page that takes its time to arrive.",
                    "Slow page",
                    &format!("{FILLER}<a href=\"/\">Home</a>"),
                ))
            }),
        )
        .route(
            "/{name}",
            get(
                |State(s): State<Arc<SlowSite>>,
                 axum::extract::Path(name): axum::extract::Path<String>| async move {
                    s.fast_served.fetch_add(1, Ordering::SeqCst);
                    page(html(
                        &format!("Note {name} | Fixture"),
                        &format!("Harbour note {name}, a short fixture page."),
                        &format!("Note {name}"),
                        &format!("{FILLER}<a href=\"/\">Home</a>"),
                    ))
                },
            ),
        )
        .route("/robots.txt", get(|| async { "User-agent: *\n" }))
        .with_state(s);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

#[tokio::test]
async fn a_slow_page_does_not_hold_up_the_others() {
    let app = TestApp::new().await;
    let site = Arc::new(SlowSite::default());
    let addr = start_slow_site(site.clone()).await;
    let org = app.org("slow-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let w = worker(&app);

    let c = crawl(&app, &w, org, website).await;
    assert!(
        site.released_by_others.load(Ordering::SeqCst),
        "the fast pages were not fetched while /slow was in flight: {c}"
    );
    assert_eq!(c["pages_crawled"], json!(FAST_PAGES + 2), "{c}");
    assert_eq!(c["pages_failed"], json!(0), "{c}");
}

// ---- Fourth fixture: a site where most pages fail with a bare 503
// (test fixture content).

const FAILING_PAGES: usize = 12;
const HEALTHY_PAGES: usize = 3;

#[derive(Default)]
struct FailingSite {
    error_hits: std::sync::atomic::AtomicUsize,
}

async fn start_failing_site(s: Arc<FailingSite>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let links: String = (1..=FAILING_PAGES)
        .map(|i| format!(" <a href=\"/down{i}\">Down {i}</a>"))
        .chain((1..=HEALTHY_PAGES).map(|i| format!(" <a href=\"/up{i}\">Up {i}</a>")))
        .collect();
    let home_html = html(
        "Island ferries | Fixture",
        "Timetables for the island ferries, one page per route.",
        "Island ferries",
        &format!("{FILLER}{links}"),
    );
    let app = Router::new()
        .route("/", get(move || async move { page(home_html) }))
        .route(
            "/{name}",
            get(
                |State(s): State<Arc<FailingSite>>,
                 axum::extract::Path(name): axum::extract::Path<String>| async move {
                    if name.starts_with("down") {
                        // A plain 503 with no Retry-After: a broken page,
                        // not a request to slow down.
                        s.error_hits.fetch_add(1, Ordering::SeqCst);
                        return (StatusCode::SERVICE_UNAVAILABLE, "Service unavailable")
                            .into_response();
                    }
                    page(html(
                        &format!("Route {name} | Fixture"),
                        &format!("Ferry route {name}, a short fixture page."),
                        &format!("Route {name}"),
                        &format!("{FILLER}<a href=\"/\">Home</a>"),
                    ))
                },
            ),
        )
        .route("/robots.txt", get(|| async { "User-agent: *\n" }))
        .with_state(s);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

#[tokio::test]
async fn a_site_full_of_503s_is_crawled_quickly_and_reported_honestly() {
    let app = TestApp::new().await;
    let site = Arc::new(FailingSite::default());
    let addr = start_failing_site(site.clone()).await;
    let org = app.org("failing-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let (s, b) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org}/websites/{website}"),
            Some(&app.admin_token),
            Some(json!({"crawl_config": {
                "min_delay_ms": 0, "concurrency_per_host": 8,
                "check_external_links": false,
                "max_retries": 2, "retry_backoff_ms": 300,
                "request_timeout_ms": 5000, "max_crawl_minutes": 5
            }})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    // Out-of-range settings are refused rather than silently clamped.
    let (s, b) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org}/websites/{website}"),
            Some(&app.admin_token),
            Some(json!({"crawl_config": {"concurrency_per_host": 17, "max_retries": 9}})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");

    let w = worker(&app);
    let started = std::time::Instant::now();
    let c = crawl(&app, &w, org, website).await;
    let took = started.elapsed();

    let stats = &c["stats"];
    // A bare 503 is a failing page, not the site asking the crawler to slow
    // down, so it must not throttle or block the rest of the crawl.
    assert_eq!(stats["throttled_responses"], json!(0), "{c}");
    // After a run of failures the crawler cuts retries for the site, so the
    // failing pages are asked far fewer than 1 + max_retries times each.
    assert!(
        stats["retries_reduced_hosts"].as_u64().unwrap_or(0) >= 1,
        "{c}"
    );
    let hits = site.error_hits.load(Ordering::SeqCst);
    assert!(hits < FAILING_PAGES * 3, "{hits} requests to failing pages");
    assert!(took < Duration::from_secs(30), "crawl took {took:?}");

    let pages = crawl_pages(&app, org, c["id"].as_str().unwrap()).await;
    let with = |code: i64| {
        pages
            .iter()
            .filter(|p| p["status_code"].as_i64() == Some(code))
            .count()
    };
    assert_eq!(with(503), FAILING_PAGES, "{pages:#?}");
    assert_eq!(with(200), HEALTHY_PAGES + 1, "{pages:#?}");
    assert_eq!(stats["parallel_requests"], json!(8), "{c}");
}

// ---- Fifth fixture: every page but the home page hangs far longer than the
// page timeout (test fixture content).

const HANGING_PAGES: usize = 6;

async fn start_hanging_site() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let links: String = (1..=HANGING_PAGES)
        .map(|i| format!(" <a href=\"/hut{i}\">Hut {i}</a>"))
        .collect();
    let home_html = html(
        "Mountain huts | Fixture",
        "Opening times of the mountain huts, one page per hut.",
        "Mountain huts",
        &format!("{FILLER}{links}"),
    );
    let app = Router::new()
        .route("/", get(move || async move { page(home_html) }))
        .route(
            "/{name}",
            get(|| async {
                // Only a real stop can end the crawl before this answers.
                tokio::time::sleep(Duration::from_secs(60)).await;
                page(html("Hut | Fixture", "A mountain hut.", "Hut", FILLER))
            }),
        )
        .route("/robots.txt", get(|| async { "User-agent: *\n" }))
        .route(
            "/sitemap.xml",
            get(|| async { StatusCode::NOT_FOUND.into_response() }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

#[tokio::test]
async fn stop_ends_a_crawl_at_once_while_pages_hang() {
    let app = TestApp::new().await;
    let addr = start_hanging_site().await;
    let org = app.org("stop-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let w = Arc::new(worker(&app));

    let (s, c) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{c}");
    let id = c["id"].as_str().unwrap().to_string();
    let runner = {
        let w = w.clone();
        tokio::spawn(async move { w.run_once(4).await })
    };
    let get_crawl = || async {
        app.call(
            "GET",
            &format!("/api/v1/orgs/{org}/crawls/{id}"),
            Some(&app.admin_token),
            None,
        )
        .await
        .1
    };
    let mut running = false;
    for _ in 0..200 {
        if get_crawl().await["status"] == "running" {
            running = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(running, "the crawl never started");
    // Let the hanging pages get in flight.
    tokio::time::sleep(Duration::from_millis(1500)).await;

    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/crawls/{id}/cancel"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    let asked = std::time::Instant::now();
    // Without a forced stop the crawl waits out the 20 s page timeout (and
    // retries) for every hanging page.
    tokio::time::timeout(Duration::from_secs(10), runner)
        .await
        .expect("the crawl kept running after Stop")
        .unwrap()
        .unwrap();
    assert!(
        asked.elapsed() < Duration::from_secs(5),
        "Stop took {:?}",
        asked.elapsed()
    );
    let c = get_crawl().await;
    assert_eq!(c["status"], "cancelled", "{c}");
    assert_eq!(c["stop_reason"], "cancelled", "{c}");
}

// ---- Deleting a website (the public SEO Check app keeps nothing a day
// after a check).

/// Rows in each table that holds crawl data. Each test has its own database,
/// so whole-table counts are this test's rows.
async fn stored_rows(app: &TestApp) -> Vec<(&'static str, i64)> {
    let mut out = Vec::new();
    for table in [
        "websites",
        "environments",
        "crawls",
        "crawl_pages",
        "crawl_links",
        "crawl_resources",
        "pages",
        "page_snapshots",
        "findings",
        "finding_events",
    ] {
        let n: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
            .fetch_one(&app.db.worker)
            .await
            .unwrap();
        out.push((table, n));
    }
    out
}

#[tokio::test]
async fn deleting_a_website_removes_everything_stored_for_it() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fixture::default());
    let addr = start_fixture(fx).await;
    let org = app.org("delete-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let w = worker(&app);
    crawl(&app, &w, org, website).await;
    let other_org = app.org("other-org").await;

    let before = stored_rows(&app).await;
    for (table, n) in &before {
        if *table != "crawl_resources" {
            assert!(*n > 0, "{table} has no rows before the delete: {before:?}");
        }
    }

    // Refused while a crawl is waiting to run.
    let (s, c) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/crawls"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{c}");
    let path = format!("/api/v1/orgs/{org}/websites/{website}");
    let (s, b) = app
        .call("DELETE", &path, Some(&app.admin_token), None)
        .await;
    assert_eq!(s, StatusCode::CONFLICT, "{b}");
    assert!(b.to_string().contains("stop it first"), "{b}");
    let (s, b) = app
        .call(
            "POST",
            &format!(
                "/api/v1/orgs/{org}/crawls/{}/cancel",
                c["id"].as_str().unwrap()
            ),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    w.run_once(4).await.unwrap();

    // Another organization cannot see or delete it.
    let (s, _) = app
        .call(
            "DELETE",
            &format!("/api/v1/orgs/{other_org}/websites/{website}"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, b) = app
        .call("DELETE", &path, Some(&app.admin_token), None)
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT, "{b}");
    let after = stored_rows(&app).await;
    assert!(after.iter().all(|(_, n)| *n == 0), "rows left: {after:?}");

    let (s, _) = app.call("GET", &path, Some(&app.admin_token), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = app
        .call("DELETE", &path, Some(&app.admin_token), None)
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

// ---- A site whose bare domain redirects every address to www, the way
// emneladventures.com does (test fixture content).

const BARE: &str = "coastal-trips.net";

async fn start_www_site() -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let port = addr.port();
    let app = Router::new().fallback(move |headers: HeaderMap, uri: axum::http::Uri| async move {
        let host = headers
            .get("host")
            .and_then(|h| h.to_str().ok())
            .unwrap_or_default()
            .to_string();
        if !host.starts_with("www.") {
            return Redirect::permanent(&format!("http://www.{BARE}:{port}{}", uri.path()))
                .into_response();
        }
        match uri.path() {
            "/robots.txt" => "User-agent: *\n".into_response(),
            "/" => page(html(
                "Coastal Trips | Fixture",
                "Island hopping and coastal walks, planned by people who live on the coast.",
                "Coastal Trips",
                &format!("{FILLER}<a href=\"/tours\">Tours</a> <a href=\"/about\">About</a>"),
            )),
            p @ ("/tours" | "/about") => page(html(
                &format!("{} | Fixture", &p[1..]),
                &format!("The {} page of the coastal trips fixture site.", &p[1..]),
                &p[1..],
                &format!("{FILLER}<a href=\"/\">Home</a>"),
            )),
            _ => (StatusCode::NOT_FOUND, "not found").into_response(),
        }
    });
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

#[tokio::test]
async fn a_bare_domain_that_redirects_to_www_is_crawled_in_full() {
    let app = TestApp::new().await;
    let addr = start_www_site().await;
    let org = app.org("www-org").await;
    let (_, website) = app.site(&app.admin_token, org, BARE).await;
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/environments"),
            Some(&app.admin_token),
            Some(json!({"name": "Production", "kind": "production", "base_url": format!("http://{BARE}:{}", addr.port())})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    let (s, b) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{org}/websites/{website}"),
            Some(&app.admin_token),
            Some(json!({"crawl_config": {"min_delay_ms": 0, "check_external_links": false}})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");

    let local = IpAddr::V4(Ipv4Addr::LOCALHOST);
    let resolver = seo_fetch::StaticResolver::new()
        .with(BARE, local)
        .with(&format!("www.{BARE}"), local);
    let w = Worker::new(
        app.db.worker.clone(),
        seo_worker::registry(
            common::worker_deps_with(resolver, Arc::default()),
            Duration::from_secs(86_400),
        ),
        WorkerSettings {
            worker_id: "www-test".into(),
            concurrency: 2,
            lease: Duration::from_secs(60),
            poll_interval: Duration::from_millis(50),
            shutdown_grace: Duration::from_secs(5),
        },
    );
    let c = crawl(&app, &w, org, website).await;

    // The start address redirects to www; the www pages are the same site
    // and must be crawled, not dropped as another site after one redirect.
    let pages = crawl_pages(&app, org, c["id"].as_str().unwrap()).await;
    let ok: Vec<&str> = pages
        .iter()
        .filter(|p| p["status_code"].as_i64() == Some(200))
        .filter_map(|p| p["url"].as_str())
        .collect();
    assert_eq!(ok.len(), 3, "{pages:#?}");
    assert!(
        ok.iter().all(|u| u.contains(&format!("//www.{BARE}:"))),
        "{ok:?}"
    );
    assert!(
        pages.iter().any(|p| p["status_code"].as_i64() == Some(308)
            && p["url"]
                .as_str()
                .is_some_and(|u| u.contains(&format!("//{BARE}:")))),
        "{pages:#?}"
    );
}

/// The crawl loop saves its stats every few seconds while pages are in flight.
/// A page records its counts on the crawl's row inside its own transaction,
/// and that transaction commits only when the loop polls the page again, so
/// the loop's save must not wait for the row (it froze a crawl of
/// emneladventures.com at page 111, and new checks of the site behind it).
#[tokio::test]
async fn running_stats_save_skips_a_crawl_row_held_by_a_page() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fixture::default());
    let addr = start_fixture(fx).await;
    let org = app.org("stats-lock").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let mut conn = app.db.worker.acquire().await.unwrap();
    let start = format!("http://{HOST}:{}/", addr.port());
    let crawl = seo_db::crawls::create_crawl(
        &mut conn,
        org,
        &seo_db::crawls::NewCrawl {
            website_id: website,
            trigger: "manual",
            requested_by: None,
            start_url: &start,
            config: &json!({}),
        },
    )
    .await
    .unwrap();

    // A page halfway through recording: its open transaction holds the row.
    let mut page = app.db.worker.begin().await.unwrap();
    sqlx::query("UPDATE crawls SET pages_crawled = pages_crawled + 1 WHERE id = $1")
        .bind(crawl.id)
        .execute(&mut *page)
        .await
        .unwrap();

    let saved = tokio::time::timeout(
        Duration::from_secs(5),
        seo_db::crawls::try_set_stats(&mut conn, crawl.id, &json!({ "retries": 1 })),
    )
    .await
    .expect("the running save must not wait for a row a page holds")
    .unwrap();
    assert!(!saved, "skipped while the page holds the row");

    // Once the page commits, the next save writes.
    page.commit().await.unwrap();
    assert!(
        seo_db::crawls::try_set_stats(&mut conn, crawl.id, &json!({ "retries": 2 }))
            .await
            .unwrap()
    );
    let (stats, pages): (Value, i32) =
        sqlx::query_as("SELECT stats, pages_crawled FROM crawls WHERE id = $1")
            .bind(crawl.id)
            .fetch_one(&mut *conn)
            .await
            .unwrap();
    assert_eq!(stats["retries"], 2);
    assert_eq!(pages, 1, "the page's own count is kept");
}

// ---- Recheck fixture: one page fails while the crawl asks for it and works
// afterwards; another always fails (test fixture content).

#[derive(Default)]
struct RecheckSite {
    flaky_hits: std::sync::atomic::AtomicUsize,
    down_hits: std::sync::atomic::AtomicUsize,
}

/// Requests to /flaky that answer 503 before it starts answering 200: the
/// crawl's first try plus its two retries.
const FLAKY_FAILURES: usize = 3;

async fn start_recheck_site(s: Arc<RecheckSite>) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let home_html = html(
        "Coastal trips | Fixture",
        "Day trips along the coast, one page per trip.",
        "Coastal trips",
        &format!(
            "{FILLER}<a href=\"/flaky\">Dhow trip</a> <a href=\"/down\">Reef trip</a> \
             <a href=\"/about-us\">About us</a> <a href=\"/contact\">Contact</a>"
        ),
    );
    let app = Router::new()
        .route("/", get(move || async move { page(home_html) }))
        .route(
            "/flaky",
            get(|State(s): State<Arc<RecheckSite>>| async move {
                if s.flaky_hits.fetch_add(1, Ordering::SeqCst) < FLAKY_FAILURES {
                    return (StatusCode::SERVICE_UNAVAILABLE, "").into_response();
                }
                page(html(
                    "Dhow trip | Fixture",
                    "A dhow trip.",
                    "Dhow trip",
                    FILLER,
                ))
            }),
        )
        .route(
            "/down",
            get(|State(s): State<Arc<RecheckSite>>| async move {
                s.down_hits.fetch_add(1, Ordering::SeqCst);
                (StatusCode::SERVICE_UNAVAILABLE, "").into_response()
            }),
        )
        .route(
            "/about-us",
            get(|| async {
                page(html(
                    "About | Fixture",
                    "Who runs the trips.",
                    "About us",
                    FILLER,
                ))
            }),
        )
        .route(
            "/contact",
            get(|| async {
                page(html(
                    "Contact | Fixture",
                    "How to reach us.",
                    "Contact",
                    FILLER,
                ))
            }),
        )
        .route(
            "/robots.txt",
            get(|| async {
                "User-agent: *\nAllow: /\n\nUser-agent: GPTBot\nUser-agent: CCBot\nDisallow: /\n\n\
                 User-agent: OAI-SearchBot\nAllow: /\n"
            }),
        )
        .with_state(s);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

#[tokio::test]
async fn failed_pages_are_rechecked_one_at_a_time_and_readiness_is_stored_apart() {
    let app = TestApp::new().await;
    let site = Arc::new(RecheckSite::default());
    let addr = start_recheck_site(site.clone()).await;
    let org = app.org("recheck-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let patch = |cfg: Value| {
        let app = &app;
        async move {
            app.call(
                "PATCH",
                &format!("/api/v1/orgs/{org}/websites/{website}"),
                Some(&app.admin_token),
                Some(json!({"crawl_config": cfg})),
            )
            .await
        }
    };
    // The new settings are validated, not clamped.
    let (s, b) = patch(json!({"recheck_failed_sample": 21})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    let (s, b) = patch(json!({"ai_user_agents": ["GPT Bot"]})).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    let (s, b) = patch(json!({
        "min_delay_ms": 0, "concurrency_per_host": 4, "check_external_links": false,
        "max_retries": 2, "retry_backoff_ms": 100, "request_timeout_ms": 5000,
        "recheck_failed_sample": 5
    }))
    .await;
    assert_eq!(s, StatusCode::OK, "{b}");

    let w = worker(&app);
    let c = crawl(&app, &w, org, website).await;
    let crawl_id: Uuid = c["id"].as_str().unwrap().parse().unwrap();

    // The recheck asked once more for each failed page, one at a time.
    let r = &c["stats"]["recheck"];
    assert_eq!(r["status"], "done", "{c}");
    assert_eq!(r["candidates"], 2, "{r}");
    assert_eq!(r["sampled"], 2, "{r}");
    assert_eq!(r["succeeded"], 1, "{r}");
    assert_eq!(r["still_failing"], 1, "{r}");
    assert_eq!(site.flaky_hits.load(Ordering::SeqCst), FLAKY_FAILURES + 1);
    assert_eq!(site.down_hits.load(Ordering::SeqCst), 3 + 1);
    for res in r["results"].as_array().unwrap() {
        assert_eq!(res["crawl_status"], 503, "{res}");
        assert!(res["recheck"]["gap_ms"].as_u64().unwrap() >= 2000, "{res}");
    }

    // The crawl's own answers are preserved; the recheck sits beside them.
    let row: (Option<i32>, Value, Option<Value>) = sqlx::query_as(
        "SELECT status_code, observations, recheck FROM crawl_pages WHERE crawl_id = $1 AND url LIKE '%/flaky'",
    )
    .bind(crawl_id)
    .fetch_one(&app.db.worker)
    .await
    .unwrap();
    assert_eq!(row.0, Some(503));
    let attempts = row.1.as_array().unwrap();
    assert_eq!(attempts.len(), FLAKY_FAILURES);
    assert!(attempts.iter().all(|o| o["status"] == 503));
    assert_eq!(row.2.as_ref().unwrap()["status"], 200);

    // The finding says exactly what happened, and no more.
    let open = findings(&app, org, website, "open").await;
    let flaky = open
        .iter()
        .find(|f| {
            f["rule_id"] == "http.server_error" && f["url"].as_str().unwrap().ends_with("/flaky")
        })
        .unwrap_or_else(|| panic!("{:#?}", rules(&open)));
    let title = flaky["title"].as_str().unwrap();
    assert!(
        title.contains("during the crawl") && title.contains("succeeded on a later recheck"),
        "{title}"
    );
    assert_eq!(flaky["evidence"]["cause"], "unknown");
    let down = open
        .iter()
        .find(|f| {
            f["rule_id"] == "http.server_error" && f["url"].as_str().unwrap().ends_with("/down")
        })
        .unwrap();
    assert!(
        down["title"].as_str().unwrap().contains("also failed"),
        "{down}"
    );
    // The broken links to both point at the pages' own findings.
    let links = open
        .iter()
        .find(|f| f["rule_id"] == "links.broken_internal")
        .unwrap();
    assert_eq!(links["evidence"]["related"]["related_links"], 2, "{links}");
    assert_eq!(links["evidence"]["depends_on"], "http.server_error");

    // robots.txt text and AI Answer Readiness are stored on their own.
    let (robots, readiness): (Option<String>, Option<Value>) =
        sqlx::query_as("SELECT robots_txt, answer_readiness FROM crawls WHERE id = $1")
            .bind(crawl_id)
            .fetch_one(&app.db.worker)
            .await
            .unwrap();
    assert!(robots.unwrap().contains("User-agent: GPTBot"));
    let ar = readiness.expect("answer readiness stored");
    assert_eq!(ar["version"], 2);
    assert_eq!(ar["scored"], false);
    let agent = |t: &str| {
        ar["agents"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["token"] == t)
            .cloned()
            .unwrap()
    };
    assert_eq!(agent("GPTBot")["robots"]["status"], "blocked");
    assert_eq!(agent("OAI-SearchBot")["robots"]["status"], "allowed");
    assert_eq!(agent("Claude-User")["robots"]["group_match"], "star_group");
    let about = ar["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == "about_contact")
        .unwrap();
    assert_eq!(about["status"], "passed", "{about}");

    // The report carries it apart from the findings and the health score.
    let (s, report) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/websites/{website}/report/full"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{report}");
    assert_eq!(report["answer_readiness"]["version"], 2);
    assert!(
        report["health"]["score"].is_number(),
        "{}",
        report["health"]
    );
    let issues = report["findings"].to_string();
    assert!(!issues.contains("AI Answer Readiness"));
}

/// Latest stored parser version per page path (`None`: no stored HTML page).
async fn parser_versions(app: &TestApp, website: Uuid) -> Vec<(String, Option<i32>)> {
    sqlx::query_as(
        "SELECT p.url, (s.data->'page'->>'parser_version')::int
           FROM pages p JOIN page_snapshots s ON s.id = p.latest_snapshot_id
          WHERE p.website_id = $1 ORDER BY p.url",
    )
    .bind(website)
    .fetch_all(&app.db.owner)
    .await
    .unwrap()
}

#[tokio::test]
async fn pages_stored_by_an_older_parser_are_read_again_once() {
    let app = TestApp::new().await;
    let site = Arc::new(ChangingSite::default());
    let addr = start_changing_site(site.clone()).await;
    let org = app.org("parser-org").await;
    let website = fixture_site(&app, org, addr.port()).await;
    let w = worker(&app);
    let current = seo_crawler::html::PARSER_VERSION as i32;

    crawl(&app, &w, org, website).await;
    let first = parser_versions(&app, website).await;
    let html_pages: Vec<&String> = first
        .iter()
        .filter(|(_, v)| v.is_some())
        .map(|(u, _)| u)
        .collect();
    assert!(html_pages.len() >= 3, "{first:?}");
    assert!(
        first.iter().all(|(_, v)| v.is_none_or(|v| v == current)),
        "{first:?}"
    );

    // Pretend every stored HTML page was read by the parser before versions.
    sqlx::query(
        "UPDATE page_snapshots s SET data = jsonb_set(s.data, '{page}', (s.data->'page') - 'parser_version')
           FROM pages p WHERE p.latest_snapshot_id = s.id AND p.website_id = $1 AND s.data ? 'page'",
    )
    .bind(website)
    .execute(&app.db.owner)
    .await
    .unwrap();

    // Nothing changed on the site, yet each such page gets a new snapshot
    // read by the current parser; the 404 page without HTML does not.
    let c2 = crawl(&app, &w, org, website).await;
    let pages2 = crawl_pages(&app, org, c2["id"].as_str().unwrap()).await;
    let changed = |list: &[Value], suffix: &str| {
        list.iter()
            .find(|p| p["url"].as_str().unwrap().ends_with(suffix))
            .map(|p| p["changed"].clone())
    };
    assert_eq!(
        changed(&pages2, "/routes"),
        Some(Value::Bool(true)),
        "{pages2:#?}"
    );
    assert_eq!(
        changed(&pages2, "/gone"),
        Some(Value::Bool(false)),
        "{pages2:#?}"
    );
    let second = parser_versions(&app, website).await;
    assert!(
        second.iter().all(|(_, v)| v.is_none_or(|v| v == current)),
        "{second:?}"
    );
    // Downgraded pages were fetched in full, not answered with 304.
    assert_eq!(c2["pages_not_modified"].as_i64().unwrap_or(0), 0, "{c2}");

    // From then on, unchanged pages are left alone again.
    let c3 = crawl(&app, &w, org, website).await;
    let pages3 = crawl_pages(&app, org, c3["id"].as_str().unwrap()).await;
    assert_eq!(
        changed(&pages3, "/routes"),
        Some(Value::Bool(false)),
        "{pages3:#?}"
    );
}
