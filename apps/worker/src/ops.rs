//! `ops.dispatch` (every minute): queues due monitor checks and scheduled
//! crawls and daily Search Console syncs, and sends reminders for unacknowledged critical incidents.
//! `monitor.check`: runs one monitor and turns state changes into
//! incidents and recoveries. A failed website (`http`) or form check is re-run
//! once after a short wait before it counts, and a confirmed outage is first
//! checked against well-known control URLs: when none of them answers either,
//! the checking server itself is offline, so one "monitor offline" incident
//! is raised instead of one "site down" per website.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use seo_db::incidents::Raise;
use seo_db::monitoring::{self, Monitor};
use seo_job_engine::{JobContext, JobError, JobHandler, NewJob};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::{alerts, db_err, Deps};

pub const DISPATCH: &str = "ops.dispatch";
pub const MONITOR_CHECK: &str = "monitor.check";
/// Incident key for "the checking server cannot reach the internet".
pub const MONITOR_OFFLINE_KEY: &str = "monitor-offline";
/// Time allowed for each control URL.
const CONTROL_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Dispatch {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl JobHandler for Dispatch {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;

        let due = monitoring::claim_due(&mut conn, 500)
            .await
            .map_err(db_err)?;
        for (id, org, next) in &due {
            seo_job_engine::queue::enqueue(
                &mut conn,
                &NewJob::new(Some(*org), MONITOR_CHECK, json!({"monitor_id": id}))
                    .idempotency_key(format!("monitor:{id}:{}", next.timestamp_micros()))
                    .max_attempts(2),
            )
            .await
            .map_err(db_err)?;
        }

        let mut crawls_started = 0;
        for website_id in seo_db::crawls::due_scheduled_crawls(&mut conn, 50)
            .await
            .map_err(db_err)?
        {
            match seo_crawler::run::start_crawl(&mut conn, website_id, "scheduled", None).await {
                Ok(_) => crawls_started += 1,
                Err(seo_crawler::run::StartError::Db(e)) => return Err(db_err(e)),
                // Not crawlable (archived, rendering requested) or raced: skip.
                Err(e) => tracing::info!(%website_id, reason = %e, "scheduled crawl skipped"),
            }
        }

        let mut syncs = 0;
        for (property_id, org) in seo_db::search::due_syncs(&mut conn, 50)
            .await
            .map_err(db_err)?
        {
            seo_job_engine::queue::enqueue(
                &mut conn,
                &crate::search::sync_job(org, property_id, "scheduled"),
            )
            .await
            .map_err(db_err)?;
            syncs += 1;
        }
        seo_db::search::prune_oauth_states(&mut conn)
            .await
            .map_err(db_err)?;

        let reminders = seo_db::incidents::claim_reminders(&mut conn)
            .await
            .map_err(db_err)?;
        for inc in &reminders {
            alerts::notify(&mut conn, &self.deps, inc, "reminder").await?;
        }
        Ok(
            json!({"monitors": due.len(), "crawls": crawls_started, "search_syncs": syncs, "reminders": reminders.len()}),
        )
    }
}

pub struct MonitorCheck {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl JobHandler for MonitorCheck {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let id: Uuid = ctx
            .job
            .payload
            .get("monitor_id")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| JobError::Permanent("missing monitor_id".into()))?;
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let m = match monitoring::load_monitor(&mut conn, id).await {
            Ok(m) => m,
            Err(seo_db::DbError::NotFound) => return Ok(json!({"skipped": "deleted"})),
            Err(e) => return Err(db_err(e)),
        };
        if !m.enabled {
            return Ok(json!({"skipped": "disabled"}));
        }
        drop(conn);
        let mut result = run_check(&self.deps, &m, ctx.job.id).await;
        // A test message is never re-sent on the spot: only page checks re-run.
        let page_kind = matches!(m.kind.as_str(), "http" | "form");
        if page_kind && result.outcome != "up" && !self.deps.monitor_confirm.is_zero() {
            // One-off blips never count: wait, then let a second check decide.
            tokio::select! {
                () = tokio::time::sleep(self.deps.monitor_confirm) => {}
                () = ctx.cancel.cancelled() => {
                    return Err(JobError::Retryable("cancelled while confirming a failed check".into()));
                }
            }
            let first = (result.outcome, result.error.clone());
            result = run_check(&self.deps, &m, ctx.job.id).await;
            if let Some(d) = result.details.as_object_mut() {
                d.insert(
                    "recheck".into(),
                    json!({"after_seconds": self.deps.monitor_confirm.as_secs(),
                           "first_outcome": first.0, "first_error": first.1}),
                );
            }
        }
        // Only when the site gave no HTTP answer at all: an answer (even a
        // 503) proves this server is online.
        if (page_kind || m.kind == "submit")
            && result.outcome == "down"
            && result.status_code.is_none()
            && !self.deps.monitor_control_urls.is_empty()
            && !control_reachable(&self.deps).await
        {
            // "Is it them or us?": nothing answers, so this server is
            // offline. The check is not recorded, so no site changes state.
            let mut conn = ctx
                .pool
                .acquire()
                .await
                .map_err(|e| JobError::Retryable(e.to_string()))?;
            alerts::raise(
                &mut conn,
                &self.deps,
                &Raise {
                    org_id: m.organization_id,
                    website_id: None,
                    dedup_key: MONITOR_OFFLINE_KEY,
                    source: "monitor",
                    title: "Monitor offline: the checking server cannot reach the internet",
                    severity: "critical",
                    event_kind: "down",
                    message: "Website checks are paused until the control URLs answer again",
                    details: &json!({"monitor_id": m.id, "target": m.target, "error": result.error,
                                     "control_urls": self.deps.monitor_control_urls}),
                },
            )
            .await?;
            metrics::counter!("monitor_checks_total", "kind" => m.kind.clone(), "outcome" => "offline").increment(1);
            return Ok(json!({"skipped": "monitor offline"}));
        }
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let t = monitoring::record_check(&mut conn, id, &result)
            .await
            .map_err(db_err)?;
        metrics::counter!("monitor_checks_total", "kind" => m.kind.clone(), "outcome" => result.outcome).increment(1);

        if m.kind == "http" && result.outcome == "up" {
            // A site answered, so this server is online: close a
            // "monitor offline" incident if one is open (no-op otherwise).
            alerts::recover(
                &mut conn,
                &self.deps,
                m.organization_id,
                MONITOR_OFFLINE_KEY,
                "The checking server reaches the internet again",
                &json!({"monitor_id": m.id}),
            )
            .await?;
        }

        let key = format!("monitor:{}", m.id);
        let details = json!({"monitor_id": m.id, "kind": m.kind, "target": m.target, "error": result.error, "check": result.details});
        if t.current != t.previous {
            match t.current.as_str() {
                "down" => {
                    let severity =
                        if matches!(m.kind.as_str(), "http" | "ssl" | "dns" | "form" | "submit") {
                            "critical"
                        } else {
                            "warning"
                        };
                    let n = m.failure_threshold;
                    let title = match m.kind.as_str() {
                        "form" if n > 1 && m.interval_seconds >= 86_400 => {
                            format!("Form check failed {n} days running: {}", m.name)
                        }
                        "form" => format!("Form check failed: {}", m.name),
                        "submit" => format!("Test message failed: {}", m.name),
                        _ => format!("{} is down: {}", label(&m.kind), m.name),
                    };
                    let message = result
                        .error
                        .clone()
                        .unwrap_or_else(|| "check failed".into());
                    alerts::raise(
                        &mut conn,
                        &self.deps,
                        &Raise {
                            org_id: m.organization_id,
                            website_id: Some(m.website_id),
                            dedup_key: &key,
                            source: "monitor",
                            title: &title,
                            severity,
                            event_kind: "down",
                            message: &message,
                            details: &details,
                        },
                    )
                    .await?;
                }
                "degraded" => {
                    let title = if m.kind == "submit" {
                        format!("Test message not sent: {}", m.name)
                    } else {
                        format!("{} degraded: {}", label(&m.kind), m.name)
                    };
                    let message = result.error.clone().unwrap_or_else(|| "degraded".into());
                    alerts::raise(
                        &mut conn,
                        &self.deps,
                        &Raise {
                            org_id: m.organization_id,
                            website_id: Some(m.website_id),
                            dedup_key: &key,
                            source: "monitor",
                            title: &title,
                            severity: "warning",
                            event_kind: "degraded",
                            message: &message,
                            details: &details,
                        },
                    )
                    .await?;
                }
                "up" if t.previous == "down" || t.previous == "degraded" => {
                    alerts::recover(
                        &mut conn,
                        &self.deps,
                        m.organization_id,
                        &key,
                        "Check is passing again",
                        &details,
                    )
                    .await?;
                }
                _ => {}
            }
        }

        // Content changes (DNS answers, robots.txt, certificate rotation).
        if t.content_changed {
            let blocks_root = m.kind == "robots" && result.details["blocks_root"] == json!(true);
            let severity = if blocks_root { "critical" } else { "info" };
            let title = if blocks_root {
                format!("robots.txt now blocks the whole site: {}", m.name)
            } else {
                format!("{} changed: {}", label(&m.kind), m.name)
            };
            let change_key = format!(
                "change:{}:{}",
                m.id,
                result.fingerprint.clone().unwrap_or_default()
            );
            alerts::raise(&mut conn, &self.deps, &Raise {
                org_id: m.organization_id,
                website_id: Some(m.website_id),
                dedup_key: &change_key,
                source: "monitor",
                title: &title,
                severity,
                event_kind: "changed",
                message: "Content differs from the previous check",
                details: &json!({"monitor_id": m.id, "kind": m.kind, "previous_fingerprint": t.previous_fingerprint, "current": result.details}),
            })
            .await?;
        }
        Ok(json!({"outcome": result.outcome, "state": t.current, "changed": t.content_changed}))
    }
}

fn label(kind: &str) -> &'static str {
    match kind {
        "http" => "Website",
        "ssl" => "TLS certificate",
        "dns" => "DNS",
        "robots" => "robots.txt",
        "sitemap" => "Sitemap",
        "form" => "Form",
        "submit" => "Test message",
        _ => "Monitor",
    }
}

/// True when at least one control URL gives any HTTP answer (the status does
/// not matter: an answer proves this server is online).
async fn control_reachable(deps: &Deps) -> bool {
    let opts = seo_fetch::RequestOptions {
        max_body_bytes: Some(4096),
        timeout: Some(CONTROL_TIMEOUT),
        ..Default::default()
    };
    for u in &deps.monitor_control_urls {
        let Ok(url) = url::Url::parse(u) else {
            continue;
        };
        if deps.fetcher.get(&url, &opts).await.is_ok() {
            return true;
        }
    }
    false
}

/// A test message's reference, the same for every attempt of one job, so a
/// retried job finds its own message instead of sending another.
fn test_reference(job_id: Uuid) -> String {
    let digest = Sha256::digest(job_id.as_bytes());
    format!("SM-{}", hex::encode_upper(&digest[..4]))
}

async fn run_check(deps: &Deps, m: &Monitor, job_id: Uuid) -> seo_db::monitoring::CheckResult {
    let bad_config = |e: serde_json::Error| seo_db::monitoring::CheckResult {
        outcome: "down",
        latency_ms: None,
        status_code: None,
        error: Some(format!("invalid monitor config: {e}")),
        details: json!({}),
        fingerprint: None,
    };
    match m.kind.as_str() {
        "http" => match serde_json::from_value(m.config.clone()) {
            Ok(c) => seo_monitoring::check_http(&deps.fetcher, &m.target, &c).await,
            Err(e) => bad_config(e),
        },
        "ssl" => match serde_json::from_value(m.config.clone()) {
            Ok(c) => {
                seo_monitoring::check_ssl(&deps.fetcher, &m.target, &c, deps.roots.clone()).await
            }
            Err(e) => bad_config(e),
        },
        "dns" => match serde_json::from_value(m.config.clone()) {
            Ok(c) => seo_monitoring::check_dns(deps.dns.as_ref(), &m.target, &c).await,
            Err(e) => bad_config(e),
        },
        "robots" => seo_monitoring::check_robots(&deps.fetcher, &m.target).await,
        "sitemap" => seo_monitoring::check_sitemap(&deps.fetcher, &m.target).await,
        "form" => match serde_json::from_value(m.config.clone()) {
            Ok(c) => seo_monitoring::check_form(&deps.fetcher, &m.target, &c).await,
            Err(e) => bad_config(e),
        },
        "submit" => match serde_json::from_value(m.config.clone()) {
            Ok(c) => {
                seo_monitoring::check_submit(
                    &deps.fetcher,
                    &m.target,
                    &c,
                    deps.inbox.as_deref(),
                    &test_reference(job_id),
                    deps.inbox_poll,
                )
                .await
            }
            Err(e) => bad_config(e),
        },
        other => seo_db::monitoring::CheckResult {
            outcome: "down",
            latency_ms: None,
            status_code: None,
            error: Some(format!("unknown monitor kind {other}")),
            details: json!({}),
            fingerprint: None,
        },
    }
}
