//! Acceptance criterion #20: safe recovery from interrupted jobs and worker
//! failures, plus idempotency, retries, dead-lettering and scheduling.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use seo_job_engine::queue::{self, enqueue, FailOutcome};
use seo_job_engine::worker::Outcome;
use seo_job_engine::{JobContext, JobError, JobHandler, NewJob, Registry, Worker, WorkerSettings};
use seo_test_support::TestDb;
use serde_json::{json, Value};
use sqlx::PgPool;
use uuid::Uuid;

struct Succeed;
#[async_trait]
impl JobHandler for Succeed {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        Ok(json!({ "echo": ctx.job.payload }))
    }
}

struct AlwaysRetry;
#[async_trait]
impl JobHandler for AlwaysRetry {
    async fn handle(&self, _: &JobContext) -> Result<Value, JobError> {
        Err(JobError::Retryable("upstream timeout".into()))
    }
}

struct Permanent;
#[async_trait]
impl JobHandler for Permanent {
    async fn handle(&self, _: &JobContext) -> Result<Value, JobError> {
        Err(JobError::Permanent(
            "payload references a deleted website".into(),
        ))
    }
}

struct Panics;
#[async_trait]
impl JobHandler for Panics {
    #[allow(clippy::panic)]
    async fn handle(&self, _: &JobContext) -> Result<Value, JobError> {
        panic!("bug in handler")
    }
}

struct WaitsForCancel(Arc<AtomicUsize>);
#[async_trait]
impl JobHandler for WaitsForCancel {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        self.0.fetch_add(1, Ordering::SeqCst);
        ctx.cancel.cancelled().await;
        Ok(Value::Null)
    }
}

fn registry() -> Registry {
    Registry::new()
        .register("test.succeed", Succeed)
        .register("test.retry", AlwaysRetry)
        .register("test.permanent", Permanent)
        .register("test.panic", Panics)
}

fn worker(pool: &PgPool, id: &str, registry: Registry, lease: Duration) -> Worker {
    Worker::new(
        pool.clone(),
        registry,
        WorkerSettings {
            worker_id: id.into(),
            concurrency: 4,
            lease,
            poll_interval: Duration::from_millis(50),
            shutdown_grace: Duration::from_secs(5),
        },
    )
}

async fn org(db: &TestDb, slug: &str) -> Uuid {
    let mut conn = db.owner.acquire().await.unwrap();
    seo_db::orgs::create_organization(&mut conn, slug, slug)
        .await
        .unwrap()
        .id
}

async fn status(pool: &PgPool, id: Uuid) -> (String, i32) {
    sqlx::query_as("SELECT status, attempts FROM jobs WHERE id = $1")
        .bind(id)
        .fetch_one(pool)
        .await
        .unwrap()
}

async fn make_runnable(pool: &PgPool, id: Uuid) {
    sqlx::query("UPDATE jobs SET run_at = now() WHERE id = $1")
        .bind(id)
        .execute(pool)
        .await
        .unwrap();
}

async fn enqueue_one(pool: &PgPool, job: NewJob) -> Uuid {
    let mut conn = pool.acquire().await.unwrap();
    enqueue(&mut conn, &job).await.unwrap().id
}

#[tokio::test]
async fn enqueue_is_idempotent_per_org_and_kind() {
    let db = TestDb::new().await;
    let (a, b) = (org(&db, "org-a").await, org(&db, "org-b").await);
    let mut conn = db.worker.acquire().await.unwrap();
    let j = |o| NewJob::new(Some(o), "test.succeed", json!({})).idempotency_key("crawl:2026-12-11");
    let first = enqueue(&mut conn, &j(a)).await.unwrap();
    let again = enqueue(&mut conn, &j(a)).await.unwrap();
    assert!(first.created && !again.created);
    assert_eq!(first.id, again.id);
    let other_org = enqueue(&mut conn, &j(b)).await.unwrap();
    assert!(other_org.created && other_org.id != first.id);
    let no_key_1 = enqueue(&mut conn, &NewJob::new(Some(a), "test.succeed", json!({})))
        .await
        .unwrap();
    let no_key_2 = enqueue(&mut conn, &NewJob::new(Some(a), "test.succeed", json!({})))
        .await
        .unwrap();
    assert_ne!(
        no_key_1.id, no_key_2.id,
        "jobs without a key are never deduplicated"
    );
    // system jobs (no org) deduplicate too
    let s1 = enqueue(
        &mut conn,
        &NewJob::new(None, "test.succeed", json!({})).idempotency_key("k"),
    )
    .await
    .unwrap();
    let s2 = enqueue(
        &mut conn,
        &NewJob::new(None, "test.succeed", json!({})).idempotency_key("k"),
    )
    .await
    .unwrap();
    assert_eq!(s1.id, s2.id);
}

#[tokio::test]
async fn success_records_result_and_attempt() {
    let db = TestDb::new().await;
    let o = org(&db, "ok").await;
    let id = enqueue_one(
        &db.worker,
        NewJob::new(Some(o), "test.succeed", json!({ "n": 1 })),
    )
    .await;
    let out = worker(&db.worker, "w1", registry(), Duration::from_secs(30))
        .run_once(10)
        .await
        .unwrap();
    assert_eq!(out, vec![(id, Outcome::Succeeded)]);
    let (st, attempts, result): (String, i32, Value) =
        sqlx::query_as("SELECT status, attempts, result FROM jobs WHERE id = $1")
            .bind(id)
            .fetch_one(&db.worker)
            .await
            .unwrap();
    assert_eq!((st.as_str(), attempts), ("succeeded", 1));
    assert_eq!(result, json!({ "echo": { "n": 1 } }));
    let outcomes: Vec<String> =
        sqlx::query_scalar("SELECT outcome FROM job_attempts WHERE job_id = $1")
            .bind(id)
            .fetch_all(&db.worker)
            .await
            .unwrap();
    assert_eq!(outcomes, vec!["succeeded"]);
}

#[tokio::test]
async fn retries_with_backoff_then_dead_letters() {
    let db = TestDb::new().await;
    let id = enqueue_one(
        &db.worker,
        NewJob::new(None, "test.retry", json!({})).max_attempts(3),
    )
    .await;
    let w = worker(&db.worker, "w1", registry(), Duration::from_secs(30));

    assert_eq!(w.run_once(1).await.unwrap(), vec![(id, Outcome::Retrying)]);
    let delay: f64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM run_at - now())::float8 FROM jobs WHERE id = $1",
    )
    .bind(id)
    .fetch_one(&db.worker)
    .await
    .unwrap();
    assert!(
        (5.0..=15.0).contains(&delay),
        "first retry after ~10s, got {delay}"
    );
    assert!(
        w.run_once(1).await.unwrap().is_empty(),
        "not runnable before backoff elapses"
    );

    make_runnable(&db.worker, id).await;
    assert_eq!(w.run_once(1).await.unwrap(), vec![(id, Outcome::Retrying)]);
    make_runnable(&db.worker, id).await;
    assert_eq!(w.run_once(1).await.unwrap(), vec![(id, Outcome::Dead)]);
    assert_eq!(status(&db.worker, id).await, ("dead".into(), 3));
    let errs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM job_attempts WHERE job_id = $1 AND outcome = 'failed'",
    )
    .bind(id)
    .fetch_one(&db.worker)
    .await
    .unwrap();
    assert_eq!(errs, 3);
    make_runnable(&db.worker, id).await;
    assert!(
        w.run_once(1).await.unwrap().is_empty(),
        "dead jobs are never claimed again"
    );
}

#[tokio::test]
async fn permanent_errors_and_panics() {
    let db = TestDb::new().await;
    let w = worker(&db.worker, "w1", registry(), Duration::from_secs(30));
    let p = enqueue_one(&db.worker, NewJob::new(None, "test.permanent", json!({}))).await;
    assert_eq!(w.run_once(1).await.unwrap(), vec![(p, Outcome::Failed)]);
    assert_eq!(status(&db.worker, p).await, ("failed".into(), 1));

    let x = enqueue_one(&db.worker, NewJob::new(None, "test.panic", json!({}))).await;
    assert_eq!(
        w.run_once(1).await.unwrap(),
        vec![(x, Outcome::Retrying)],
        "a panic is isolated and retried"
    );
    let err: String = sqlx::query_scalar("SELECT last_error FROM jobs WHERE id = $1")
        .bind(x)
        .fetch_one(&db.worker)
        .await
        .unwrap();
    assert_eq!(err, "handler panicked");
}

#[tokio::test]
async fn crashed_worker_job_is_reclaimed_and_stale_worker_cannot_overwrite() {
    let db = TestDb::new().await;
    let id = enqueue_one(&db.worker, NewJob::new(None, "test.succeed", json!({}))).await;
    // w1 claims with a short lease and then "crashes" (never reports back).
    let claimed = queue::claim(
        &db.worker,
        "w1",
        Duration::from_secs(1),
        1,
        &["test.succeed".into()],
    )
    .await
    .unwrap();
    assert_eq!(claimed.len(), 1);
    let stale = claimed[0].clone();
    let w2 = worker(&db.worker, "w2", registry(), Duration::from_secs(30));
    assert!(
        w2.run_once(1).await.unwrap().is_empty(),
        "lease still valid"
    );

    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(
        w2.run_once(1).await.unwrap(),
        vec![(id, Outcome::Succeeded)]
    );
    assert_eq!(status(&db.worker, id).await, ("succeeded".into(), 2));
    let outcomes: Vec<(i32, String, String)> = sqlx::query_as(
        "SELECT attempt, worker_id, outcome FROM job_attempts WHERE job_id = $1 ORDER BY attempt",
    )
    .bind(id)
    .fetch_all(&db.worker)
    .await
    .unwrap();
    assert_eq!(
        outcomes,
        vec![
            (1, "w1".into(), "lease_lost".into()),
            (2, "w2".into(), "succeeded".into())
        ]
    );

    // the crashed worker comes back and tries to report: refused
    assert!(
        !queue::complete(&db.worker, &stale, "w1", &json!({ "late": true }))
            .await
            .unwrap()
    );
    assert_eq!(
        queue::fail(&db.worker, &stale, "w1", "late", true)
            .await
            .unwrap(),
        FailOutcome::LeaseLost
    );
    assert_eq!(status(&db.worker, id).await.0, "succeeded");
}

#[tokio::test]
async fn lease_expiry_on_final_attempt_dead_letters() {
    let db = TestDb::new().await;
    let id = enqueue_one(
        &db.worker,
        NewJob::new(None, "test.succeed", json!({})).max_attempts(1),
    )
    .await;
    queue::claim(
        &db.worker,
        "w1",
        Duration::from_secs(1),
        1,
        &["test.succeed".into()],
    )
    .await
    .unwrap();
    tokio::time::sleep(Duration::from_millis(1300)).await;
    let w2 = worker(&db.worker, "w2", registry(), Duration::from_secs(30));
    assert!(w2.run_once(1).await.unwrap().is_empty());
    assert_eq!(status(&db.worker, id).await.0, "dead");
}

#[tokio::test]
async fn concurrent_claims_never_double_claim() {
    let db = TestDb::new().await;
    {
        let mut conn = db.worker.acquire().await.unwrap();
        for i in 0..60 {
            enqueue(
                &mut conn,
                &NewJob::new(None, "test.succeed", json!({ "i": i })),
            )
            .await
            .unwrap();
        }
    }
    let mut handles = vec![];
    for w in 0..4 {
        let pool = db.worker.clone();
        handles.push(tokio::spawn(async move {
            let mut ids = vec![];
            loop {
                let got = queue::claim(
                    &pool,
                    &format!("w{w}"),
                    Duration::from_secs(60),
                    7,
                    &["test.succeed".into()],
                )
                .await
                .unwrap();
                if got.is_empty() {
                    break;
                }
                ids.extend(got.into_iter().map(|j| j.id));
            }
            ids
        }));
    }
    let mut all = vec![];
    for h in handles {
        all.extend(h.await.unwrap());
    }
    let unique: HashSet<_> = all.iter().collect();
    assert_eq!(all.len(), 60);
    assert_eq!(unique.len(), 60);
}

#[tokio::test]
async fn cancellation_of_queued_and_running_jobs() {
    let db = TestDb::new().await;
    let o = org(&db, "cancel").await;
    let started = Arc::new(AtomicUsize::new(0));
    let reg = registry().register("test.wait", WaitsForCancel(started.clone()));

    // queued: cancelled immediately and never runs
    let q = enqueue_one(&db.worker, NewJob::new(Some(o), "test.succeed", json!({}))).await;
    let mut tx = seo_db::TenantTx::begin(&db.app, o).await.unwrap();
    assert_eq!(
        queue::cancel(&mut tx, q).await.unwrap(),
        queue::CancelOutcome::Cancelled
    );
    tx.commit().await.unwrap();

    // running: flagged, observed at the next heartbeat (lease 3s → every 1s)
    let r = enqueue_one(&db.worker, NewJob::new(Some(o), "test.wait", json!({}))).await;
    let w = worker(&db.worker, "w1", reg, Duration::from_secs(3));
    let run = tokio::spawn(async move { w.run_once(5).await.unwrap() });
    while started.load(Ordering::SeqCst) == 0 {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let mut tx = seo_db::TenantTx::begin(&db.app, o).await.unwrap();
    assert_eq!(
        queue::cancel(&mut tx, r).await.unwrap(),
        queue::CancelOutcome::CancelRequested
    );
    tx.commit().await.unwrap();
    let out = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("worker observed cancellation")
        .unwrap();
    assert_eq!(out, vec![(r, Outcome::Cancelled)]);
    assert_eq!(status(&db.worker, q).await.0, "cancelled");
    assert_eq!(status(&db.worker, r).await.0, "cancelled");

    // the API role cannot cancel another organization's job
    let other = org(&db, "other").await;
    let mut tx = seo_db::TenantTx::begin(&db.app, other).await.unwrap();
    assert!(matches!(
        queue::cancel(&mut tx, r).await,
        Err(seo_db::DbError::NotFound)
    ));
}

#[tokio::test]
async fn graceful_shutdown_drains_in_flight_work() {
    let db = TestDb::new().await;
    for _ in 0..5 {
        enqueue_one(&db.worker, NewJob::new(None, "test.succeed", json!({}))).await;
    }
    let w = worker(&db.worker, "w1", registry(), Duration::from_secs(30));
    let shutdown = tokio_util::sync::CancellationToken::new();
    let token = shutdown.clone();
    let handle = tokio::spawn(async move { w.run(token).await });
    for _ in 0..100 {
        let left: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE status <> 'succeeded'")
            .fetch_one(&db.worker)
            .await
            .unwrap();
        if left == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    shutdown.cancel();
    tokio::time::timeout(Duration::from_secs(5), handle)
        .await
        .expect("worker stops promptly")
        .unwrap();
    let done: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE status = 'succeeded'")
        .fetch_one(&db.worker)
        .await
        .unwrap();
    assert_eq!(done, 5);
}

#[tokio::test]
async fn scheduler_enqueues_once_per_tick_and_skips_missed_intervals() {
    let db = TestDb::new().await;
    let o = org(&db, "sched").await;
    let sid = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO schedules (id, organization_id, name, kind, interval_seconds, next_run_at)
         VALUES ($1, $2, 'daily crawl', 'test.succeed', 3600, now() - interval '5 hours 10 minutes')",
    )
    .bind(sid)
    .bind(o)
    .execute(&db.worker)
    .await
    .unwrap();
    let original: chrono::DateTime<chrono::Utc> =
        sqlx::query_scalar("SELECT next_run_at FROM schedules WHERE id = $1")
            .bind(sid)
            .fetch_one(&db.worker)
            .await
            .unwrap();
    // the five seeded schedules (maintenance, history pruning, ops
    // dispatcher) are also due on a fresh database
    let first = seo_job_engine::scheduler::tick(&db.worker).await.unwrap();
    assert_eq!(first, 6);
    assert_eq!(
        seo_job_engine::scheduler::tick(&db.worker).await.unwrap(),
        0,
        "nothing due twice"
    );

    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'test.succeed'")
        .fetch_one(&db.worker)
        .await
        .unwrap();
    assert_eq!(jobs, 1, "missed intervals are not replayed as a burst");
    let ahead: f64 = sqlx::query_scalar(
        "SELECT extract(epoch FROM next_run_at - now())::float8 FROM schedules WHERE id = $1",
    )
    .bind(sid)
    .fetch_one(&db.worker)
    .await
    .unwrap();
    assert!(
        ahead > 0.0 && ahead <= 3600.0,
        "next run is the next future slot, got {ahead}"
    );

    // A second scheduler that read the same due tick cannot double-enqueue.
    sqlx::query("UPDATE schedules SET next_run_at = $2 WHERE id = $1")
        .bind(sid)
        .bind(original)
        .execute(&db.worker)
        .await
        .unwrap();
    seo_job_engine::scheduler::tick(&db.worker).await.unwrap();
    let jobs: i64 = sqlx::query_scalar("SELECT count(*) FROM jobs WHERE kind = 'test.succeed'")
        .fetch_one(&db.worker)
        .await
        .unwrap();
    assert_eq!(jobs, 1, "same tick → same idempotency key");
}
