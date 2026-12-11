//! Search Console end to end against a local mock of Google's OAuth and
//! Search Console APIs. All metrics here are TEST FIXTURE data.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::{Duration as Days, NaiveDate, Utc};
use common::TestApp;
use http_body_util::BodyExt;
use seo_core::Secret;
use seo_google::mock::{Fact, MockGoogle};
use seo_job_engine::queue::enqueue;
use seo_job_engine::{NewJob, Worker, WorkerSettings};
use serde_json::{json, Value};
use tower::ServiceExt;
use url::Url;
use uuid::Uuid;

const GOOGLE_HOST: &str = "google-fixture.net";
const DOMAIN: &str = "fixture-safaris.net";
const PROPERTY: &str = "sc-domain:fixture-safaris.net";
const REDIRECT: &str = "https://app.fixture-platform.net/api/v1/integrations/google/callback";

fn worker(app: &TestApp, mock: &MockGoogle) -> Worker {
    let resolver =
        seo_fetch::StaticResolver::new().with(GOOGLE_HOST, IpAddr::V4(Ipv4Addr::LOCALHOST));
    let client = seo_google::GoogleClient::new(
        common::test_fetcher(resolver.clone()),
        mock.endpoints(),
        "fixture-client".into(),
        Secret::new("fixture-secret".into()),
        REDIRECT.into(),
    )
    .with_min_interval(Duration::from_millis(1));
    let deps = seo_worker::Deps::from_parts(
        common::test_fetcher(resolver),
        std::sync::Arc::new(seo_monitoring::StaticDns::default()),
        common::test_keys(),
        None,
    )
    .with_google(client);
    Worker::new(
        app.db.worker.clone(),
        seo_worker::registry(std::sync::Arc::new(deps), Duration::from_secs(86_400)),
        WorkerSettings {
            worker_id: "gsc-test".into(),
            concurrency: 2,
            lease: Duration::from_secs(60),
            poll_interval: Duration::from_millis(50),
            shutdown_grace: Duration::from_secs(5),
        },
    )
}

async fn drain(w: &Worker) {
    for _ in 0..6 {
        w.run_once(10).await.unwrap();
    }
}

fn page(p: &str) -> String {
    format!("https://www.{DOMAIN}{p}")
}

/// Synthetic facts over 70 days ending at the newest final day.
fn facts(end: NaiveDate) -> Vec<Fact> {
    let mut out = Vec::new();
    let f =
        |date, p: &str, q: &str, device: &str, clicks: f64, impressions: f64, position: f64| Fact {
            date,
            page: page(p),
            query: q.into(),
            country: "tza".into(),
            device: device.into(),
            appearance: None,
            clicks,
            impressions,
            position,
        };
    for i in 0..70 {
        let date = end - Days::days(i);
        let current = i < 28;
        // Baseline: five ordinary pages at position 3 with 10% click-through.
        for b in 0..5 {
            out.push(f(
                date,
                &format!("/b{b}"),
                &format!("base {b}"),
                "DESKTOP",
                1.0,
                10.0,
                3.0,
            ));
        }
        // Ranks well but is rarely clicked.
        out.push(f(
            date,
            "/prices",
            "safari prices",
            "MOBILE",
            if i % 10 == 0 { 1.0 } else { 0.0 },
            20.0,
            3.2,
        ));
        // Just off the first page.
        out.push(f(
            date,
            "/zanzibar",
            "zanzibar tour",
            "MOBILE",
            0.0,
            5.0,
            13.0,
        ));
        // Lost its clicks in the current period.
        out.push(f(
            date,
            "/serengeti",
            "serengeti safari",
            "MOBILE",
            if current { 0.0 } else { 3.0 },
            20.0,
            if current { 6.0 } else { 2.0 },
        ));
        // New this period.
        if current {
            out.push(f(
                date,
                "/ngorongoro",
                "ngorongoro crater",
                "MOBILE",
                0.0,
                5.0,
                8.0,
            ));
        }
    }
    out
}

fn in_range(f: &Fact, from: NaiveDate, to: NaiveDate) -> bool {
    f.date >= from && f.date <= to
}

async fn jobs_of(app: &TestApp, kind: &str) -> Vec<(String, Option<String>, Value)> {
    sqlx::query_as("SELECT status, last_error, payload FROM jobs WHERE kind = $1 ORDER BY id")
        .bind(kind)
        .fetch_all(&app.db.owner)
        .await
        .unwrap()
}

#[tokio::test]
async fn search_console_connect_sync_report_and_lifecycle() {
    let mock = MockGoogle::start(GOOGLE_HOST).await.unwrap();
    let app = TestApp::with_google(seo_api::GoogleSettings {
        client_id: "fixture-client".into(),
        redirect_uri: REDIRECT.into(),
        endpoints: mock.endpoints(),
    })
    .await;
    let w = worker(&app, &mock);
    let org = app.org("gsc-org").await;
    let (_, website) = app.site(&app.admin_token, org, DOMAIN).await;
    let viewer = app.member(org, "viewer@example.com", "viewer").await;
    let base = format!("/api/v1/orgs/{org}");

    // ---- authorize: PKCE + offline access, read-only scope
    let (s, b) = app
        .call(
            "POST",
            &format!("{base}/google/connections/authorize"),
            Some(&viewer),
            Some(json!({"label": "Main"})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{b}");
    let (s, auth) = app
        .call(
            "POST",
            &format!("{base}/google/connections/authorize"),
            Some(&app.admin_token),
            Some(json!({"label": "Main account"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{auth}");
    let url = Url::parse(auth["authorization_url"].as_str().unwrap()).unwrap();
    let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
    assert_eq!(q["code_challenge_method"], "S256");
    assert_eq!(q["access_type"], "offline");
    assert_eq!(q["redirect_uri"], REDIRECT);
    assert_eq!(q["scope"], seo_google::SCOPE_SEARCH_CONSOLE);
    mock.expect_code("fixture-code-1", &q["code_challenge"]);
    mock.add_site(PROPERTY, "siteOwner");
    mock.add_site("sc-domain:unrelated-site.net", "siteOwner");
    mock.add_site("https://www.fixture-safaris.net/", "siteUnverifiedUser");

    // ---- callback (no session; the state is the capability)
    let callback = format!(
        "/api/v1/integrations/google/callback?state={}&code=fixture-code-1",
        q["state"]
    );
    let res = app
        .router
        .clone()
        .oneshot(Request::get(&callback).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let csp = res.headers()["content-security-policy"]
        .to_str()
        .unwrap()
        .to_string();
    assert!(csp.contains("default-src 'none'"));
    let html =
        String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
    assert!(html.contains("Google account received") && !html.contains("<script"));
    // Single use.
    let (s, _) = app.call("GET", &callback, None, None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // Unknown state.
    let (s, _) = app
        .call(
            "GET",
            "/api/v1/integrations/google/callback?state=forged&code=x",
            None,
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // ---- worker exchanges the code and lists properties
    drain(&w).await;
    let (s, conns) = app
        .call(
            "GET",
            &format!("{base}/google/connections"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let conn = &conns[0];
    assert_eq!(
        conn["status"],
        "active",
        "{conns} {:?}",
        jobs_of(&app, "google.connect").await
    );
    assert_eq!(conn["available_sites"].as_array().unwrap().len(), 3);
    let text = conns.to_string();
    assert!(
        !text.contains("ciphertext")
            && !text.contains("mock-refresh")
            && !text.contains("mock-access")
    );
    let connection_id = conn["id"].as_str().unwrap().to_string();
    let (ct, kid): (Vec<u8>, String) = sqlx::query_as(
        "SELECT refresh_token_ciphertext, encryption_key_id FROM google_connections WHERE id = $1::uuid",
    )
    .bind(&connection_id)
    .fetch_one(&app.db.owner)
    .await
    .unwrap();
    assert!(!String::from_utf8_lossy(&ct).contains("mock-refresh"));
    assert_eq!(kid, common::test_keys().current.id);
    let leftovers: (Option<Vec<u8>>, Option<Vec<u8>>) = sqlx::query_as(
        "SELECT code_ciphertext, verifier_ciphertext FROM google_connections WHERE id = $1::uuid",
    )
    .bind(&connection_id)
    .fetch_one(&app.db.owner)
    .await
    .unwrap();
    assert!(
        leftovers.0.is_none() && leftovers.1.is_none(),
        "code and verifier are discarded after exchange"
    );

    // ---- link a property: only one the account can read and that covers the website
    let link = format!("{base}/websites/{website}/search-console");
    for (site, why) in [
        ("sc-domain:not-listed.net", "cannot read"),
        ("sc-domain:unrelated-site.net", "does not cover"),
        ("https://www.fixture-safaris.net/", "not a verified user"),
    ] {
        let (s, b) = app
            .call(
                "PUT",
                &link,
                Some(&app.admin_token),
                Some(json!({"connection_id": connection_id, "site_url": site})),
            )
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{site}: {b}");
        assert!(b.to_string().contains(why), "{b}");
    }
    let (s, _) = app
        .call(
            "PUT",
            &link,
            Some(&viewer),
            Some(json!({"connection_id": connection_id, "site_url": PROPERTY})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    let today = Utc::now().date_naive();
    let end = today - Days::days(3);
    let all = facts(end);
    // Facts newer than the final-data cutoff must never be requested.
    let mut with_recent = all.clone();
    with_recent.push(Fact {
        date: today - Days::days(1),
        ..all[0].clone()
    });
    mock.set_facts(PROPERTY, with_recent);
    mock.set_sitemaps(
        PROPERTY,
        json!({"sitemap": [{"path": "https://www.fixture-safaris.net/sitemap.xml",
        "lastSubmitted": "2026-11-01T10:00:00Z", "isPending": false, "isSitemapsIndex": false,
        "warnings": "0", "errors": "1", "contents": [{"type": "web", "submitted": "40"}]}]}),
    );

    let (s, prop) = app
        .call(
            "PUT",
            &link,
            Some(&app.admin_token),
            Some(json!({"connection_id": connection_id, "site_url": PROPERTY, "history_days": 90})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{prop}");
    drain(&w).await;

    let (s, status) = app.call("GET", &link, Some(&viewer), None).await;
    assert_eq!(s, StatusCode::OK, "{status}");
    let run = &status["recent_syncs"][0];
    assert_eq!(
        run["status"],
        "succeeded",
        "{status} {:?}",
        jobs_of(&app, "gsc.sync").await
    );
    assert_eq!(run["date_to"], end.to_string());
    assert_eq!(run["date_from"], (end - Days::days(89)).to_string());
    assert!(run["rows_stored"].as_i64().unwrap() > 0);
    assert_eq!(status["property"]["synced_through"], end.to_string());
    assert_eq!(status["latest_data_date"], end.to_string());
    assert_eq!(status["sitemaps"][0]["errors"], 1);
    for q in mock.queries() {
        assert_eq!(q["dataState"], "final");
        assert!(
            q["endDate"].as_str().unwrap() <= end.to_string().as_str(),
            "requested unfinished data: {q}"
        );
    }

    // ---- performance: exactly the stored fixture numbers, with comparison and notes
    let (s, perf) = app
        .call(
            "GET",
            &format!("{base}/websites/{website}/search/performance?days=28"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{perf}");
    let start = end - Days::days(27);
    let cur: Vec<&Fact> = all.iter().filter(|f| in_range(f, start, end)).collect();
    let clicks: f64 = cur.iter().map(|f| f.clicks).sum();
    let impressions: f64 = cur.iter().map(|f| f.impressions).sum();
    let pos: f64 = cur.iter().map(|f| f.position * f.impressions).sum::<f64>() / impressions;
    assert_eq!(perf["period"]["end"], end.to_string());
    assert_eq!(perf["period"]["start"], start.to_string());
    assert_eq!(perf["totals"]["clicks"], clicks as i64);
    assert_eq!(perf["totals"]["impressions"], impressions as i64);
    assert!((perf["totals"]["position"].as_f64().unwrap() - pos).abs() < 0.01);
    assert_eq!(perf["daily"].as_array().unwrap().len(), 28);
    assert!(
        perf["change"]["clicks_pct"].as_f64().unwrap() < 0.0,
        "serengeti lost its clicks: {}",
        perf["change"]
    );
    let devices: Vec<&str> = perf["devices"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["key"].as_str().unwrap())
        .collect();
    assert!(devices.contains(&"MOBILE") && devices.contains(&"DESKTOP"));
    assert_eq!(perf["countries"][0]["key"], "tza");
    assert!(perf["top_queries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|q| q["key"] == "safari prices"));
    let notes = perf["notes"].to_string();
    assert!(
        notes.contains("delay") && notes.contains("anonymized"),
        "{notes}"
    );

    // ---- opportunities: deterministic, evidence-based, own baselines
    let opp_url = format!("{base}/websites/{website}/search/opportunities");
    let (s, opps) = app.call("GET", &opp_url, Some(&viewer), None).await;
    assert_eq!(s, StatusCode::OK, "{opps}");
    let items = opps["items"].as_array().unwrap();
    let find = |kind: &str| {
        items
            .iter()
            .find(|o| o["kind"] == kind)
            .unwrap_or_else(|| panic!("no {kind}: {opps}"))
    };
    assert_eq!(find("low_ctr")["query"], "safari prices");
    assert!(find("low_ctr")["evidence"]["baseline"]
        .as_str()
        .unwrap()
        .contains("this site's own"));
    assert_eq!(find("near_first_page")["query"], "zanzibar tour");
    assert_eq!(find("declining_page")["page"], page("/serengeti"));
    assert_eq!(find("emerging_query")["query"], "ngorongoro crater");
    assert_eq!(find("content_refresh")["page"], page("/serengeti"));
    let scores: Vec<f64> = items.iter().map(|o| o["score"].as_f64().unwrap()).collect();
    assert!(scores.windows(2).all(|w| w[0] >= w[1]), "ranked by score");
    // Base pages perform normally and are not flagged.
    assert!(items
        .iter()
        .all(|o| !o["page"].as_str().unwrap_or("").contains("/b")));

    let low_ctr_id = find("low_ctr")["id"].as_str().unwrap().to_string();
    let patch = format!("{base}/search-opportunities/{low_ctr_id}");
    let (s, _) = app
        .call(
            "PATCH",
            &patch,
            Some(&app.admin_token),
            Some(json!({"status": "expired"})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = app
        .call(
            "PATCH",
            &patch,
            Some(&viewer),
            Some(json!({"status": "dismissed"})),
        )
        .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, b) = app
        .call(
            "PATCH",
            &patch,
            Some(&app.admin_token),
            Some(json!({"status": "dismissed"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");

    // ---- the website report carries the observed search section
    let (s, report) = app
        .call(
            "GET",
            &format!("{base}/websites/{website}/report/full?format=json"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{report}");
    let sr = &report["search"];
    assert_eq!(sr["source"], "Google Search Console");
    assert_eq!(sr["current"]["clicks"], clicks as i64);
    assert_eq!(sr["period_end"], end.to_string());
    assert!(sr["opportunities"]
        .as_array()
        .unwrap()
        .iter()
        .all(|o| o["status"] == "open"));
    assert!(
        !sr["opportunities"]
            .as_array()
            .unwrap()
            .iter()
            .any(|o| o["id"] == low_ctr_id.as_str()),
        "dismissed are left out"
    );
    let (s, html) = app
        .call(
            "GET",
            &format!("{base}/websites/{website}/report/full?format=html"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK);
    let html = html.as_str().unwrap();
    assert!(
        html.contains("Google Search performance")
            && html.contains("zanzibar tour")
            && !html.contains("<script")
    );
    if let Ok(path) = std::env::var("SEO_REPORT_SAMPLE") {
        std::fs::write(path, html).unwrap();
    }

    // ---- incremental sync re-checks recent days; dismissed stays dismissed
    let calls_before = mock.search_calls();
    let (s, b) = app
        .call(
            "POST",
            &format!("{link}/sync"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED, "{b}");
    drain(&w).await;
    let (_, status) = app.call("GET", &link, Some(&viewer), None).await;
    assert_eq!(status["recent_syncs"][0]["status"], "succeeded");
    assert_eq!(
        status["recent_syncs"][0]["date_from"],
        (end - Days::days(2)).to_string()
    );
    assert!(mock.search_calls() > calls_before);
    let (_, perf2) = app
        .call(
            "GET",
            &format!("{base}/websites/{website}/search/performance?days=28"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(
        perf2["totals"], perf["totals"],
        "re-syncing a range does not duplicate rows"
    );
    let (_, b) = app
        .call(
            "GET",
            &format!("{opp_url}?order=detected&status=dismissed"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(b["items"][0]["id"], low_ctr_id.as_str());

    // ---- rate limit: the run is recorded as failed and the job retries
    mock.throttle_next(1);
    let (s, _) = app
        .call(
            "POST",
            &format!("{link}/sync"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    drain(&w).await;
    let (_, status) = app.call("GET", &link, Some(&viewer), None).await;
    let failed = &status["recent_syncs"][0];
    assert_eq!(failed["status"], "failed");
    assert!(
        failed["error"].as_str().unwrap().contains("will retry"),
        "{failed}"
    );
    sqlx::query("UPDATE jobs SET run_at = now() WHERE kind = 'gsc.sync' AND status = 'queued'")
        .execute(&app.db.owner)
        .await
        .unwrap();
    drain(&w).await;
    let (_, status) = app.call("GET", &link, Some(&viewer), None).await;
    assert_eq!(status["recent_syncs"][0]["status"], "succeeded", "{status}");

    // ---- daily schedule picks the property up when due
    sqlx::query("UPDATE gsc_properties SET last_sync_at = now() - interval '1 day'")
        .execute(&app.db.owner)
        .await
        .unwrap();
    let before = jobs_of(&app, "gsc.sync").await.len();
    let mut c = app.db.worker.acquire().await.unwrap();
    enqueue(
        &mut c,
        &NewJob::new(None, "ops.dispatch", json!({})).idempotency_key(Uuid::now_v7().to_string()),
    )
    .await
    .unwrap();
    drop(c);
    drain(&w).await;
    let jobs = jobs_of(&app, "gsc.sync").await;
    assert_eq!(jobs.len(), before + 1);
    assert_eq!(jobs.last().unwrap().2["reason"], "scheduled");

    // ---- tenant isolation
    let other = app.org("gsc-other").await;
    let outsider = app.member(other, "outsider@example.com", "admin").await;
    let (s, _) = app
        .call(
            "GET",
            &format!("{base}/websites/{website}/search/performance"),
            Some(&outsider),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{other}/google/connections/{connection_id}"),
            Some(&outsider),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = app
        .call(
            "PATCH",
            &format!("/api/v1/orgs/{other}/search-opportunities/{low_ctr_id}"),
            Some(&outsider),
            Some(json!({"status": "open"})),
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // ---- revoked at Google: connection needs re-authorization, syncs stop
    mock.revoke_all();
    sqlx::query("UPDATE gsc_properties SET last_sync_at = NULL")
        .execute(&app.db.owner)
        .await
        .unwrap();
    let (s, _) = app
        .call(
            "POST",
            &format!("{link}/sync"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::ACCEPTED);
    drain(&w).await;
    let (_, c) = app
        .call(
            "GET",
            &format!("{base}/google/connections/{connection_id}"),
            Some(&viewer),
            None,
        )
        .await;
    assert_eq!(c["status"], "needs_reauth", "{c}");
    assert!(c["last_error"]
        .as_str()
        .unwrap()
        .contains("Connect the account again"));
    let (s, _) = app
        .call(
            "POST",
            &format!("{link}/sync"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::CONFLICT);

    // ---- deleting the connection removes the property and its data
    let (s, _) = app
        .call(
            "DELETE",
            &format!("{base}/google/connections/{connection_id}"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = app.call("GET", &link, Some(&viewer), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM gsc_query_daily")
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert_eq!(left, 0);
}

#[tokio::test]
async fn google_integration_reports_when_not_configured() {
    let app = TestApp::new().await;
    let org = app.org("no-google").await;
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/google/connections/authorize"),
            Some(&app.admin_token),
            Some(json!({"label": "x"})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(b.to_string().contains("not configured"), "{b}");
}
