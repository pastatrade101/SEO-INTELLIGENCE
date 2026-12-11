//! Turning events into incidents and notifications, and delivering them.

use std::sync::Arc;

use async_trait::async_trait;
use seo_db::incidents::{self, Incident, Raise};
use seo_job_engine::{JobContext, JobError, JobHandler, NewJob};
use serde_json::{json, Value};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::{db_err, Deps};

pub const DELIVER: &str = "notification.deliver";
const DELIVERY_ATTEMPTS: i32 = 5;

/// Creates the deliveries for an incident event and queues them.
pub async fn notify(
    conn: &mut PgConnection,
    deps: &Deps,
    incident: &Incident,
    event: &str,
) -> Result<(), JobError> {
    let ids = incidents::plan_notifications(conn, incident, event, deps.mailer.is_some())
        .await
        .map_err(db_err)?;
    for id in ids {
        seo_job_engine::queue::enqueue(
            conn,
            &NewJob::new(
                Some(incident.organization_id),
                DELIVER,
                json!({"notification_id": id}),
            )
            .idempotency_key(format!("notify:{id}"))
            .max_attempts(DELIVERY_ATTEMPTS),
        )
        .await
        .map_err(db_err)?;
    }
    Ok(())
}

/// Raises (or joins) an incident and notifies only when something new
/// happened: a new incident, or a higher severity. Repeated events on an
/// open incident are recorded without notifying again.
pub async fn raise(
    conn: &mut PgConnection,
    deps: &Deps,
    r: &Raise<'_>,
) -> Result<Incident, JobError> {
    let out = incidents::raise(conn, r).await.map_err(db_err)?;
    if out.created {
        notify(conn, deps, &out.incident, "opened").await?;
    } else if out.escalated {
        notify(conn, deps, &out.incident, "escalated").await?;
    }
    Ok(out.incident)
}

/// Resolves the open incident for `key` (recovery) and sends a recovery
/// notification.
pub async fn recover(
    conn: &mut PgConnection,
    deps: &Deps,
    org: Uuid,
    key: &str,
    message: &str,
    details: &Value,
) -> Result<(), JobError> {
    if let Some(inc) = incidents::resolve_by_key(conn, org, key, message, details)
        .await
        .map_err(db_err)?
    {
        notify(conn, deps, &inc, "resolved").await?;
    }
    Ok(())
}

pub struct Deliver {
    pub deps: Arc<Deps>,
}

#[async_trait]
impl JobHandler for Deliver {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let id: Uuid = ctx
            .job
            .payload
            .get("notification_id")
            .and_then(Value::as_str)
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| JobError::Permanent("missing notification_id".into()))?;
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let d = incidents::load_delivery(&mut conn, id)
            .await
            .map_err(db_err)?;
        if d.status != "pending" {
            return Ok(json!({"skipped": d.status}));
        }
        let incident = incidents::load_incident(&mut conn, d.incident_id)
            .await
            .map_err(db_err)?;
        let msg = seo_notify::render(&incident, &d.event, self.deps.app_url.as_deref());
        let result = match d.channel_kind.as_str() {
            "email" => match &self.deps.mailer {
                Some(m) => m.send(&d.recipients, &msg.subject, &msg.text).await,
                None => Err(seo_notify::NotifyError::Permanent(
                    "e-mail is not configured".into(),
                )),
            },
            "webhook" => {
                let url = d
                    .channel_config
                    .as_ref()
                    .and_then(|c| c.get("url"))
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                let secret = match (&d.secret_ciphertext, &d.encryption_key_id, d.channel_id) {
                    (Some(ct), Some(kid), Some(cid)) => self
                        .deps
                        .keys
                        .get(kid)
                        .ok_or_else(|| "encryption key not available".to_string())
                        .and_then(|k| {
                            seo_security::decrypt(k.key.expose(), ct, cid.as_bytes())
                                .map_err(|_| "secret cannot be decrypted".to_string())
                        }),
                    _ => Err("webhook secret missing".to_string()),
                };
                match secret {
                    Ok(s) => seo_notify::send_webhook(&self.deps.fetcher, &url, &s, &msg.payload)
                        .await
                        .map(|_| ()),
                    Err(e) => Err(seo_notify::NotifyError::Permanent(e)),
                }
            }
            other => Err(seo_notify::NotifyError::Permanent(format!(
                "unknown channel kind {other}"
            ))),
        };
        match result {
            Ok(()) => {
                incidents::mark_delivery(&mut conn, id, true, None, false)
                    .await
                    .map_err(db_err)?;
                metrics::counter!("notifications_sent_total", "kind" => d.channel_kind.clone())
                    .increment(1);
                Ok(json!({"sent": true}))
            }
            Err(seo_notify::NotifyError::Transient(e)) => {
                let last = ctx.job.attempts >= ctx.job.max_attempts;
                incidents::mark_delivery(&mut conn, id, false, Some(&e), last)
                    .await
                    .map_err(db_err)?;
                Err(JobError::Retryable(e))
            }
            Err(e) => {
                let e = e.to_string();
                incidents::mark_delivery(&mut conn, id, false, Some(&e), true)
                    .await
                    .map_err(db_err)?;
                metrics::counter!("notifications_failed_total", "kind" => d.channel_kind.clone())
                    .increment(1);
                Err(JobError::Permanent(e))
            }
        }
    }
}
