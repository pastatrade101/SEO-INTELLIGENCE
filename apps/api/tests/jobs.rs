//! Jobs API and the scheduler → worker path for the Phase 1 maintenance jobs.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod common;

use std::time::Duration;

use axum::http::StatusCode;
use common::TestApp;
use seo_job_engine::queue::enqueue;
use seo_job_engine::worker::Outcome;
use seo_job_engine::{NewJob, Worker, WorkerSettings};
use serde_json::json;

fn worker(app: &TestApp) -> Worker {
    Worker::new(
        app.db.worker.clone(),
        seo_worker::registry(common::worker_deps(), Duration::from_secs(86_400)),
        WorkerSettings {
            worker_id: "test-worker".into(),
            concurrency: 2,
            lease: Duration::from_secs(30),
            poll_interval: Duration::from_millis(50),
            shutdown_grace: Duration::from_secs(5),
        },
    )
}

#[tokio::test]
async fn scheduled_maintenance_runs_end_to_end() {
    let app = TestApp::new().await;
    // stale data for the maintenance jobs to remove
    sqlx::query("INSERT INTO agent_nonces (key_id, nonce, seen_at) VALUES ('oap_x', 'n1', now() - interval '1 hour'), ('oap_x', 'n2', now())")
        .execute(&app.db.owner)
        .await
        .unwrap();
    sqlx::query("UPDATE user_sessions SET expires_at = now() - interval '2 days'")
        .execute(&app.db.owner)
        .await
        .unwrap();

    let enqueued = seo_job_engine::scheduler::tick(&app.db.worker)
        .await
        .unwrap();
    assert_eq!(
        enqueued, 5,
        "seeded schedules: three prune jobs, history pruning and the ops dispatcher"
    );
    let mut outcomes = worker(&app).run_once(10).await.unwrap();
    outcomes.sort_by_key(|(id, _)| *id);
    assert_eq!(outcomes.len(), 5);
    assert!(
        outcomes.iter().all(|(_, o)| *o == Outcome::Succeeded),
        "{outcomes:?}"
    );

    let nonces: Vec<String> = sqlx::query_scalar("SELECT nonce FROM agent_nonces")
        .fetch_all(&app.db.owner)
        .await
        .unwrap();
    assert_eq!(
        nonces,
        vec!["n2"],
        "only nonces older than the retention window are pruned"
    );
    let sessions: i64 = sqlx::query_scalar("SELECT count(*) FROM user_sessions")
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert_eq!(sessions, 0);
    let result: serde_json::Value =
        sqlx::query_scalar("SELECT result FROM jobs WHERE kind = 'maintenance.prune_agent_nonces'")
            .fetch_one(&app.db.owner)
            .await
            .unwrap();
    assert_eq!(result, json!({ "deleted": 1 }));
}

#[tokio::test]
async fn jobs_api_lists_and_cancels_only_own_jobs() {
    let app = TestApp::new().await;
    let a = app.org("jobs-a").await;
    let b = app.org("jobs-b").await;
    let (ja, jb) = {
        let mut conn = app.db.worker.acquire().await.unwrap();
        let ja = enqueue(
            &mut conn,
            &NewJob::new(Some(a), "maintenance.prune_sessions", json!({})),
        )
        .await
        .unwrap()
        .id;
        let jb = enqueue(
            &mut conn,
            &NewJob::new(Some(b), "maintenance.prune_sessions", json!({})),
        )
        .await
        .unwrap()
        .id;
        (ja, jb)
    };
    let t = app.admin_token.clone();

    let (s, list) = app
        .call("GET", &format!("/api/v1/orgs/{a}/jobs"), Some(&t), None)
        .await;
    assert_eq!(s, StatusCode::OK);
    let ids: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|j| j["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, vec![ja.to_string()]);

    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{a}/jobs/{jb}"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(
        s,
        StatusCode::NOT_FOUND,
        "org B's job is invisible from org A"
    );
    let (s, _) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{a}/jobs/{jb}/cancel"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, c) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{a}/jobs/{ja}/cancel"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(
        (s, c["outcome"].as_str()),
        (StatusCode::OK, Some("cancelled"))
    );
    let (s, c) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{a}/jobs/{ja}/cancel"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(
        (s, c["outcome"].as_str()),
        (StatusCode::OK, Some("not_cancellable"))
    );

    let (_, detail) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{a}/jobs/{ja}"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(detail["status"], "cancelled");
    assert_eq!(detail["attempt_history"], json!([]));

    let (s, _) = app
        .call(
            "GET",
            &format!("/api/v1/orgs/{a}/jobs?status=bogus"),
            Some(&t),
            None,
        )
        .await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // job B untouched
    let st: String = sqlx::query_scalar("SELECT status FROM jobs WHERE id = $1")
        .bind(jb)
        .fetch_one(&app.db.owner)
        .await
        .unwrap();
    assert_eq!(st, "queued");
}
