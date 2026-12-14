//! Fewer false alarms for website (`http`) monitors: a failed check is re-run
//! once before it counts, and when the checking server itself cannot reach
//! the internet (no control URL answers) one "monitor offline" incident is
//! raised instead of one "site down" per website, and no monitor changes
//! state. Sites and control URLs are a local fixture server reached through a
//! static resolver, so nothing here touches the internet.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::get;
use axum::Router;
use common::TestApp;
use seo_job_engine::queue::enqueue;
use seo_job_engine::{NewJob, Worker, WorkerSettings};
use serde_json::{json, Value};
use uuid::Uuid;

const HOST: &str = "guard-fixture.net";
const CONTROL: &str = "control-fixture.net";

#[derive(Default)]
struct Fx {
    healthy: AtomicBool,
    /// Requests to /flaky so far; only the first one fails.
    flaky_hits: AtomicUsize,
}

async fn health(State(f): State<Arc<Fx>>) -> impl IntoResponse {
    if f.healthy.load(Ordering::SeqCst) {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "down")
    }
}

async fn flaky(State(f): State<Arc<Fx>>) -> impl IntoResponse {
    if f.flaky_hits.fetch_add(1, Ordering::SeqCst) == 0 {
        (StatusCode::BAD_GATEWAY, "blip")
    } else {
        (StatusCode::OK, "ok")
    }
}

/// Stands in for the well-known control URLs.
async fn control() -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn serve(fx: Arc<Fx>) -> u16 {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = Router::new()
        .route("/health", get(health))
        .route("/status", get(health))
        .route("/flaky", get(flaky))
        .route("/control", get(control))
        .with_state(fx);
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    port
}

/// A worker whose outbound requests reach only `hosts` (the fixture); every
/// other name fails to resolve. With no hosts it behaves like a server that
/// has lost its internet connection.
fn worker(app: &TestApp, hosts: &[&str], confirm: Duration, control_urls: Vec<String>) -> Worker {
    let resolver = hosts.iter().fold(seo_fetch::StaticResolver::new(), |r, h| {
        r.with(h, IpAddr::V4(Ipv4Addr::LOCALHOST))
    });
    let deps = seo_worker::Deps::from_parts(
        common::test_fetcher(resolver),
        Arc::new(seo_monitoring::StaticDns::default()),
        common::test_keys(),
        None,
    )
    .with_monitor_guard(confirm, control_urls);
    Worker::new(
        app.db.worker.clone(),
        seo_worker::registry(Arc::new(deps), Duration::from_secs(86_400)),
        WorkerSettings {
            worker_id: "guard-test".into(),
            concurrency: 2,
            lease: Duration::from_secs(30),
            poll_interval: Duration::from_millis(50),
            shutdown_grace: Duration::from_secs(5),
        },
    )
}

/// Makes every monitor due and runs the dispatcher and the checks.
async fn tick(app: &TestApp, w: &Worker) {
    sqlx::query("UPDATE monitors SET next_check_at = now() - interval '1 second'")
        .execute(&app.db.owner)
        .await
        .unwrap();
    let mut conn = app.db.worker.acquire().await.unwrap();
    enqueue(
        &mut conn,
        &NewJob::new(None, "ops.dispatch", json!({})).idempotency_key(Uuid::now_v7().to_string()),
    )
    .await
    .unwrap();
    drop(conn);
    for _ in 0..4 {
        w.run_once(10).await.unwrap();
    }
}

async fn monitor(app: &TestApp, org: Uuid, website: Uuid, name: &str, target: String) -> Uuid {
    let (s, m) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/monitors"),
            Some(&app.admin_token),
            Some(json!({"kind": "http", "name": name, "target": target,
                        "failure_threshold": 1, "interval_seconds": 60})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    m["id"].as_str().unwrap().parse().unwrap()
}

/// (dedup_key, status, website_id) of every incident, oldest first.
async fn incidents(app: &TestApp) -> Vec<(String, String, Option<Uuid>)> {
    sqlx::query_as("SELECT dedup_key, status, website_id FROM incidents ORDER BY opened_at, id")
        .fetch_all(&app.db.owner)
        .await
        .unwrap()
}

async fn state(app: &TestApp, id: Uuid) -> (String, i32) {
    sqlx::query_as("SELECT state, consecutive_failures FROM monitors WHERE id = $1")
        .bind(id)
        .fetch_one(&app.db.owner)
        .await
        .unwrap()
}

async fn checks(app: &TestApp, id: Uuid) -> Vec<(String, Value)> {
    sqlx::query_as("SELECT outcome, details FROM monitor_checks WHERE monitor_id = $1 ORDER BY id")
        .bind(id)
        .fetch_all(&app.db.owner)
        .await
        .unwrap()
}

#[tokio::test]
async fn recheck_ignores_a_blip_but_still_catches_a_real_outage() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fx::default());
    let port = serve(fx.clone()).await;
    let org = app.org("recheck-org").await;
    let (_, website) = app.site(&app.admin_token, org, HOST).await;
    let blip = monitor(
        &app,
        org,
        website,
        "Booking page",
        format!("http://{HOST}:{port}/flaky"),
    )
    .await;
    let home = monitor(
        &app,
        org,
        website,
        "Homepage",
        format!("http://{HOST}:{port}/health"),
    )
    .await;
    let w = worker(&app, &[HOST], Duration::from_millis(50), Vec::new());

    fx.healthy.store(false, Ordering::SeqCst);
    tick(&app, &w).await;

    // The one-off 502 is re-checked, so only the passing result is stored.
    let blip_checks = checks(&app, blip).await;
    assert_eq!(blip_checks.len(), 1, "{blip_checks:?}");
    assert_eq!(blip_checks[0].0, "up");
    assert_eq!(
        blip_checks[0].1["recheck"]["first_outcome"], "down",
        "{blip_checks:?}"
    );
    assert_eq!(fx.flaky_hits.load(Ordering::SeqCst), 2, "checked twice");
    assert_eq!(state(&app, blip).await.0, "up");

    // A real outage fails the re-check too: the homepage is down, one incident.
    assert_eq!(state(&app, home).await.0, "down");
    let list = incidents(&app).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].0, format!("monitor:{home}"));
    assert_eq!(list[0].1, "open");
}

#[tokio::test]
async fn offline_server_raises_one_incident_and_changes_no_site() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fx::default());
    let port = serve(fx.clone()).await;
    let org = app.org("offline-org").await;
    let (_, website) = app.site(&app.admin_token, org, HOST).await;
    let a = monitor(
        &app,
        org,
        website,
        "Homepage",
        format!("http://{HOST}:{port}/health"),
    )
    .await;
    let b = monitor(
        &app,
        org,
        website,
        "Status page",
        format!("http://{HOST}:{port}/status"),
    )
    .await;
    // One fixture, three network situations: all reachable; nothing
    // reachable (this server is offline); the site reachable but the
    // control URL blocked.
    let control = vec![format!("http://{CONTROL}:{port}/control")];
    let online = worker(&app, &[HOST, CONTROL], Duration::ZERO, control.clone());
    let offline = worker(&app, &[], Duration::ZERO, control.clone());
    let control_blocked = worker(&app, &[HOST], Duration::ZERO, control);

    // ---- all fine
    fx.healthy.store(true, Ordering::SeqCst);
    tick(&app, &online).await;
    assert_eq!(state(&app, a).await, ("up".into(), 0));
    assert!(incidents(&app).await.is_empty());

    // ---- this server loses its connection: no site and no control URL answers
    tick(&app, &offline).await;
    tick(&app, &offline).await;
    let list = incidents(&app).await;
    assert_eq!(list.len(), 1, "one incident, not one per site: {list:?}");
    assert_eq!(list[0], ("monitor-offline".into(), "open".into(), None));
    for m in [a, b] {
        assert_eq!(state(&app, m).await, ("up".into(), 0), "state unchanged");
        assert_eq!(
            checks(&app, m).await.len(),
            1,
            "offline checks are not recorded"
        );
    }

    // ---- back online: the offline incident closes, no site incident
    tick(&app, &online).await;
    let list = incidents(&app).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].1, "resolved");

    // ---- a site that answers with an error is a real outage, even when the
    // control URL happens to be unreachable: the answer proves we are online.
    fx.healthy.store(false, Ordering::SeqCst);
    tick(&app, &control_blocked).await;
    let open: Vec<String> = incidents(&app)
        .await
        .into_iter()
        .filter(|i| i.1 == "open")
        .map(|i| i.0)
        .collect();
    assert_eq!(open.len(), 2, "{open:?}");
    assert!(open.contains(&format!("monitor:{a}")) && open.contains(&format!("monitor:{b}")));
}
