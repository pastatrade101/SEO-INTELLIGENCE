//! Monitor goes down → incident → signed webhook → recovery; maintenance
//! windows suppress notifications. The monitored "website" and the webhook
//! receiver are a local fixture server reached through a static resolver.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::{get, post};
use axum::Router;
use common::TestApp;
use seo_job_engine::queue::enqueue;
use seo_job_engine::{NewJob, Worker, WorkerSettings};
use serde_json::{json, Value};
use uuid::Uuid;

const HOST: &str = "monitor-fixture.net";

#[derive(Default)]
struct Fx {
    healthy: AtomicBool,
    hooks: Mutex<Vec<(HeaderMap, Bytes)>>,
}

async fn health(State(f): State<Arc<Fx>>) -> impl IntoResponse {
    if f.healthy.load(Ordering::SeqCst) {
        (StatusCode::OK, "ok")
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "down")
    }
}

async fn hook(State(f): State<Arc<Fx>>, headers: HeaderMap, body: Bytes) -> StatusCode {
    f.hooks.lock().unwrap().push((headers, body));
    StatusCode::NO_CONTENT
}

fn worker(app: &TestApp) -> Worker {
    let resolver = seo_fetch::StaticResolver::new().with(HOST, IpAddr::V4(Ipv4Addr::LOCALHOST));
    Worker::new(
        app.db.worker.clone(),
        seo_worker::registry(
            common::worker_deps_with(resolver, Arc::default()),
            Duration::from_secs(86_400),
        ),
        WorkerSettings {
            worker_id: "monitor-test".into(),
            concurrency: 2,
            lease: Duration::from_secs(30),
            poll_interval: Duration::from_millis(50),
            shutdown_grace: Duration::from_secs(5),
        },
    )
}

/// Makes every monitor due, runs the dispatcher, the checks and the
/// notification deliveries.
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

async fn incidents(app: &TestApp, org: Uuid) -> Vec<Value> {
    let (s, b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/incidents"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    b["items"].as_array().unwrap().clone()
}

#[tokio::test]
async fn downtime_raises_one_incident_notifies_signed_and_recovers() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fx::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = Router::new()
        .route("/health", get(health))
        .route("/hook", post(hook))
        .with_state(fx.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });

    let org = app.org("mon-org").await;
    let (_, website) = app.site(&app.admin_token, org, HOST).await;
    let w = worker(&app);

    // E-mail channels are refused while the server has no SMTP settings.
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/notification-channels"),
            Some(&app.admin_token),
            Some(json!({"name": "Ops mail", "kind": "email", "recipients": ["ops@monitor-fixture.net"]})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    // Webhooks must be https.
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/notification-channels"),
            Some(&app.admin_token),
            Some(json!({"name": "Hook", "kind": "webhook", "url": format!("http://{HOST}/hook")})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, ch) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/notification-channels"),
            Some(&app.admin_token),
            Some(json!({"name": "Hook", "kind": "webhook", "url": format!("https://{HOST}/hook"), "min_severity": "warning"})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{ch}");
    let secret = ch["signing_secret"].as_str().unwrap().to_string();
    // The secret is shown once and never listed again.
    let (_, list) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/notification-channels"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert!(!list.to_string().contains(&secret));
    // Test-only: the fixture receiver speaks plain HTTP, so point the
    // (validated) channel at it directly in the database.
    sqlx::query("UPDATE notification_channels SET config = jsonb_build_object('url', $1::text)")
        .bind(format!("http://{HOST}:{port}/hook"))
        .execute(&app.db.owner)
        .await
        .unwrap();

    // Monitors can only target the website's own hosts.
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/monitors"),
            Some(&app.admin_token),
            Some(json!({"kind": "http", "name": "Other", "target": "https://unrelated-site.net/"})),
        )
        .await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    let (s, m) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/websites/{website}/monitors"),
            Some(&app.admin_token),
            Some(json!({"kind": "http", "name": "Homepage", "target": format!("http://{HOST}:{port}/health"),
                        "failure_threshold": 1, "interval_seconds": 60})),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    let monitor = m["id"].as_str().unwrap().to_string();

    // ---- healthy: no incident
    fx.healthy.store(true, Ordering::SeqCst);
    tick(&app, &w).await;
    assert!(incidents(&app, org).await.is_empty());

    // ---- down: one critical incident, one signed webhook
    fx.healthy.store(false, Ordering::SeqCst);
    tick(&app, &w).await;
    tick(&app, &w).await; // still down: no duplicate incident or notification
    let list = incidents(&app, org).await;
    if list.len() != 1 {
        let jobs: Vec<(String, String, Option<Value>, Option<String>)> =
            sqlx::query_as("SELECT kind, status, result, last_error FROM jobs ORDER BY id")
                .fetch_all(&app.db.owner)
                .await
                .unwrap();
        let checks: Vec<(String, Option<String>)> =
            sqlx::query_as("SELECT outcome, error FROM monitor_checks ORDER BY id")
                .fetch_all(&app.db.owner)
                .await
                .unwrap();
        panic!("incidents {list:?}\njobs {jobs:#?}\nchecks {checks:?}");
    }
    assert_eq!(list[0]["severity"], "critical");
    assert_eq!(list[0]["status"], "open");
    let incident = list[0]["id"].as_str().unwrap().to_string();
    {
        let hooks = fx.hooks.lock().unwrap();
        assert_eq!(hooks.len(), 1, "exactly one notification while down");
        let (h, body) = &hooks[0];
        let ts: i64 = h["x-seo-timestamp"].to_str().unwrap().parse().unwrap();
        let sig = h["x-seo-signature"].to_str().unwrap();
        assert_eq!(
            sig,
            seo_notify::sign(secret.as_bytes(), ts, body),
            "valid HMAC signature"
        );
        let payload: Value = serde_json::from_slice(body).unwrap();
        assert_eq!(payload["incident"]["id"], incident.as_str(), "{payload}");
    }

    // Check history is recorded, newest first.
    let (_, checks) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/monitors/{monitor}/checks"),
            Some(&app.admin_token),
            None,
        )
        .await;
    let outcomes: Vec<&str> = checks["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["outcome"].as_str().unwrap())
        .collect();
    assert_eq!(outcomes, ["down", "down", "up"]);

    // ---- recovery closes the incident and notifies
    fx.healthy.store(true, Ordering::SeqCst);
    tick(&app, &w).await;
    let (_, detail) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/incidents/{incident}"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(detail["status"], "resolved", "{detail}");
    let sent = detail["notifications"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|n| n["status"] == "sent")
        .count();
    assert_eq!(sent, 2, "{detail}");
    assert_eq!(fx.hooks.lock().unwrap().len(), 2);

    // ---- maintenance window: incident recorded, notification suppressed
    let now = chrono::Utc::now();
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/maintenance-windows"),
            Some(&app.admin_token),
            Some(
                json!({"website_id": website, "starts_at": now - chrono::Duration::minutes(1),
                        "ends_at": now + chrono::Duration::hours(1), "reason": "Server migration"}),
            ),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{b}");
    fx.healthy.store(false, Ordering::SeqCst);
    tick(&app, &w).await;
    let list = incidents(&app, org).await;
    let open: Vec<&Value> = list.iter().filter(|i| i["status"] == "open").collect();
    assert_eq!(open.len(), 1);
    let id = open[0]["id"].as_str().unwrap();
    let (_, detail) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{org}/incidents/{id}"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert!(
        detail["notifications"]
            .as_array()
            .unwrap()
            .iter()
            .all(|n| n["status"] == "suppressed"),
        "{detail}"
    );
    assert_eq!(
        fx.hooks.lock().unwrap().len(),
        2,
        "nothing sent during maintenance"
    );

    // Acknowledge and resolve by hand.
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/incidents/{id}/acknowledge"),
            Some(&app.admin_token),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["status"], "acknowledged");
    let (s, b) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/incidents/{id}/resolve"),
            Some(&app.admin_token),
            Some(json!({"note": "Migration finished"})),
        )
        .await;
    assert_eq!(s, StatusCode::OK, "{b}");
    assert_eq!(b["status"], "resolved");

    // ---- isolation
    let other = app.org("mon-other").await;
    let outsider = app.member(other, "outsider@monitor.test", "admin").await;
    for path in [
        format!("/api/v1/orgs/{other}/incidents/{incident}"),
        format!("/api/v1/orgs/{other}/monitors/{monitor}"),
    ] {
        let (s, _) = app.call("GET", &path, Some(&outsider), None).await;
        assert_eq!(s, StatusCode::NOT_FOUND, "{path}");
    }
    let (_, b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{other}/incidents"),
            Some(&outsider),
            None,
        )
        .await;
    assert!(b["items"].as_array().unwrap().is_empty());
    let (_, b) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{other}/notification-channels"),
            Some(&outsider),
            None,
        )
        .await;
    assert!(b.as_array().unwrap().is_empty());
}

/// The contact page the form monitor watches: the form, or (when broken)
/// the page without it.
async fn contact(State(f): State<Arc<Fx>>) -> axum::response::Html<&'static str> {
    axum::response::Html(if f.healthy.load(Ordering::SeqCst) {
        r#"<form id="enquiry" method="post"><input name="name"><textarea name="message"></textarea></form>"#
    } else {
        "<p>Call us instead.</p>"
    })
}

#[tokio::test]
async fn form_check_alerts_after_two_failing_days_and_keeps_its_time() {
    let app = TestApp::new().await;
    let fx = Arc::new(Fx::default());
    fx.healthy.store(true, Ordering::SeqCst);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let router = Router::new()
        .route("/contact", get(contact))
        .with_state(fx.clone());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let org = app.org("form-org").await;
    let (_, website) = app.site(&app.admin_token, org, HOST).await;
    let w = worker(&app);
    let url = format!("/api/v1/orgs/{org}/websites/{website}/monitors");
    let target = format!("http://{HOST}:{port}/contact");

    // Options are checked: a broken selector and unknown keys are refused,
    // and so is a first check more than 8 days ahead.
    for bad in [
        json!({"kind": "form", "name": "Contact form", "target": target, "config": {"selector": "#["}}),
        json!({"kind": "form", "name": "Contact form", "target": target, "config": {"submit": true}}),
        json!({"kind": "form", "name": "Contact form", "target": target,
               "first_check_at": (chrono::Utc::now() + chrono::Duration::days(9)).to_rfc3339()}),
    ] {
        let (s, b) = app
            .call("POST", &url, Some(&app.admin_token), Some(bad))
            .await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{b}");
    }
    let first = chrono::Utc::now() + chrono::Duration::hours(5);
    let (s, m) = app
        .call(
            "POST",
            &url,
            Some(&app.admin_token),
            Some(
                json!({"kind": "form", "name": "Contact form", "target": target,
                        "config": {"selector": "#enquiry", "fields": ["name", "message"]},
                        "interval_seconds": 86_400, "failure_threshold": 2,
                        "first_check_at": first.to_rfc3339()}),
            ),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{m}");
    let next: chrono::DateTime<chrono::Utc> = m["next_check_at"].as_str().unwrap().parse().unwrap();
    assert!(
        (next - first).num_milliseconds().abs() < 1,
        "first check at {next}, asked {first}"
    );

    // Passing, then one failing day: no incident yet.
    tick(&app, &w).await;
    assert!(incidents(&app, org).await.is_empty());
    fx.healthy.store(false, Ordering::SeqCst);
    tick(&app, &w).await;
    assert!(
        incidents(&app, org).await.is_empty(),
        "one failing day is not an incident"
    );
    // The second failing day: one critical incident with the reason.
    tick(&app, &w).await;
    let list = incidents(&app, org).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["severity"], "critical");
    assert_eq!(
        list[0]["title"],
        "Form check failed 2 days running: Contact form"
    );
    // Back: resolved.
    fx.healthy.store(true, Ordering::SeqCst);
    tick(&app, &w).await;
    let list = incidents(&app, org).await;
    assert_eq!(list[0]["status"], "resolved", "{list:?}");

    // A daily form check keeps its time of day: due 2 days and 3 hours ago,
    // the next one is 3 days after that (21 hours from now), not a day from now.
    let due: chrono::DateTime<chrono::Utc> = sqlx::query_scalar(
        "UPDATE monitors SET next_check_at = now() - interval '51 hours' RETURNING next_check_at",
    )
    .fetch_one(&app.db.owner)
    .await
    .unwrap();
    let mut conn = app.db.worker.acquire().await.unwrap();
    let claimed = seo_db::monitoring::claim_due(&mut conn, 10).await.unwrap();
    assert_eq!(claimed.len(), 1);
    assert_eq!((claimed[0].2 - due).num_seconds(), 3 * 86_400);
}
