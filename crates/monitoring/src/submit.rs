//! Test-message monitor: sends one clearly labelled test enquiry through a
//! client's form and waits for the site's confirmation e-mail in the monitor
//! inbox. Only for clients who agreed in writing (the consent is part of the
//! config, and the API refuses a test monitor without it).
//!
//! Nothing is sent twice for one run: the inbox is opened first, and when it
//! already holds this run's reference (an earlier attempt of the same job got
//! that far), the check passes without sending again. A failed test is never
//! re-sent on the spot either.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use chrono::Utc;
use seo_db::monitoring::CheckResult;
use seo_fetch::Fetcher;
use serde::Deserialize;
use serde_json::{json, Map, Value};
use url::Url;

use crate::inbox::{Inbox, InboxSession};

/// Options of a `submit` monitor.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubmitConfig {
    /// The page the form is on: sent as Origin and Referer, as a browser would.
    #[serde(default)]
    pub page: Option<String>,
    #[serde(default)]
    pub format: SubmitFormat,
    /// Field name -> value. `{ref}` becomes this run's reference and
    /// `{mailbox}` the monitor inbox's address.
    pub fields: BTreeMap<String, String>,
    #[serde(default)]
    pub confirm: Confirm,
    /// How long to wait for the confirmation e-mail (default 600, at most
    /// 1800; the API asks for at least 60).
    #[serde(default)]
    pub wait_seconds: Option<u64>,
    /// The client's written OK: who agreed, on which day, and how.
    pub consent: Consent,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SubmitFormat {
    /// A JSON object of strings, as script-driven forms send.
    #[default]
    Json,
    /// A classic form post (application/x-www-form-urlencoded).
    Form,
}

#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Confirm {
    /// Wait for the confirmation e-mail in the monitor inbox.
    #[default]
    Mailbox,
    /// Only check that the site accepted the message.
    None,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Consent {
    pub agreed_by: String,
    /// YYYY-MM-DD.
    pub agreed_on: String,
    #[serde(default)]
    pub how: Option<String>,
}

/// How often the inbox is looked at while waiting.
pub const DEFAULT_POLL: Duration = Duration::from_secs(15);

fn result(
    outcome: &'static str,
    error: Option<String>,
    status: Option<i32>,
    latency_ms: Option<i32>,
    details: Value,
) -> CheckResult {
    CheckResult {
        outcome,
        latency_ms,
        status_code: status,
        error,
        details,
        fingerprint: None,
    }
}

/// A problem on our side (the monitor inbox), not the client's site.
fn not_sent(why: impl std::fmt::Display, details: Value) -> CheckResult {
    result(
        "degraded",
        Some(format!("{why}, so no test message was sent")),
        None,
        None,
        details,
    )
}

/// The short reason a form handler gives, if it answers JSON or text.
fn reason(body: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(body);
    let msg = serde_json::from_str::<Value>(&text)
        .ok()
        .and_then(|v| {
            v.get("message")
                .or_else(|| v.get("error"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_else(|| text.trim().to_string());
    let msg: String = msg.chars().filter(|c| !c.is_control()).take(160).collect();
    (!msg.is_empty() && !msg.starts_with('<')).then_some(msg)
}

/// Sends the test message to `target` and confirms it arrived. `reference`
/// must be unique to this run (the worker derives it from the job).
pub async fn check_submit(
    fetcher: &Fetcher,
    target: &str,
    cfg: &SubmitConfig,
    inbox: Option<&dyn Inbox>,
    reference: &str,
    poll: Duration,
) -> CheckResult {
    let started = Instant::now();
    let mut details = json!({"reference": reference, "consent": {
        "agreed_by": cfg.consent.agreed_by, "agreed_on": cfg.consent.agreed_on}});
    let Ok(url) = Url::parse(target) else {
        return result(
            "down",
            Some("the form's address is not a valid URL".into()),
            None,
            None,
            details,
        );
    };
    let wait = Duration::from_secs(cfg.wait_seconds.unwrap_or(600).min(1800));

    // 1. The inbox first: when it cannot be read, nothing is sent.
    let mut session: Option<Box<dyn InboxSession>> = None;
    if cfg.confirm == Confirm::Mailbox {
        let Some(inbox) = inbox else {
            return not_sent("the monitor inbox is not set up", details);
        };
        let mut s = match inbox.open().await {
            Ok(s) => s,
            Err(e) => {
                return not_sent(
                    format!("the monitor inbox could not be read ({e})"),
                    details,
                )
            }
        };
        match s.find(reference, None).await {
            Ok(Some(at)) => {
                s.close().await;
                details["already_confirmed_at"] = json!(at);
                return result("up", None, None, None, details);
            }
            Ok(None) => {}
            Err(e) => {
                s.close().await;
                return not_sent(
                    format!("the monitor inbox could not be searched ({e})"),
                    details,
                );
            }
        }
        session = Some(s);
    }
    let address = inbox.map(|i| i.address().to_string()).unwrap_or_default();
    if address.is_empty() && cfg.fields.values().any(|v| v.contains("{mailbox}")) {
        return not_sent("the monitor inbox has no address", details);
    }

    // 2. One POST, as the page's own script or form would send it.
    let values: BTreeMap<&str, String> = cfg
        .fields
        .iter()
        .map(|(k, v)| {
            (
                k.as_str(),
                v.replace("{ref}", reference).replace("{mailbox}", &address),
            )
        })
        .collect();
    let (content_type, body) = match cfg.format {
        SubmitFormat::Json => {
            let obj: Map<String, Value> = values
                .iter()
                .map(|(k, v)| ((*k).to_string(), Value::String(v.clone())))
                .collect();
            (
                "application/json",
                serde_json::to_vec(&Value::Object(obj)).unwrap_or_default(),
            )
        }
        SubmitFormat::Form => {
            let mut ser = url::form_urlencoded::Serializer::new(String::new());
            for (k, v) in &values {
                ser.append_pair(k, v);
            }
            (
                "application/x-www-form-urlencoded",
                ser.finish().into_bytes(),
            )
        }
    };
    let mut headers: Vec<(&str, String)> = vec![(
        "accept",
        "application/json, text/html;q=0.9, */*;q=0.5".into(),
    )];
    if let Some(page) = cfg.page.as_deref().and_then(|p| Url::parse(p).ok()) {
        headers.push(("origin", page.origin().ascii_serialization()));
        headers.push(("referer", page.to_string()));
    }
    let sent_at = Utc::now();
    let new_from_uid = session.as_ref().and_then(|s| s.next_uid());
    let resp = match fetcher
        .post(&url, content_type, body, &headers, 64 * 1024)
        .await
    {
        Ok(r) => r,
        Err(e) => {
            if let Some(s) = session {
                s.close().await;
            }
            return result(
                "down",
                Some(format!("the form's address did not answer ({})", e.kind())),
                None,
                None,
                details,
            );
        }
    };
    let status = i32::from(resp.status);
    details["response_status"] = json!(status);
    details["sent_at"] = json!(sent_at);
    if !(200..300).contains(&resp.status) {
        if let Some(s) = session {
            s.close().await;
        }
        let why = reason(&resp.body)
            .map(|r| format!(": {r}"))
            .unwrap_or_default();
        return result(
            "down",
            Some(format!(
                "the site refused the test message (HTTP {status}{why})"
            )),
            Some(status),
            None,
            details,
        );
    }
    let Some(mut s) = session else {
        return result(
            "up",
            None,
            Some(status),
            Some(ms(started.elapsed())),
            details,
        );
    };

    // 3. Wait for the site's confirmation e-mail.
    let deadline = Instant::now() + wait;
    let mut reopened = false;
    loop {
        tokio::time::sleep(poll.min(deadline.saturating_duration_since(Instant::now()))).await;
        match s.find(reference, new_from_uid).await {
            Ok(Some(at)) => {
                s.close().await;
                let after = (at - sent_at).num_seconds().max(0);
                details["arrived_after_seconds"] = json!(after);
                return result(
                    "up",
                    None,
                    Some(status),
                    Some(i32::try_from(after * 1000).unwrap_or(i32::MAX)),
                    details,
                );
            }
            Ok(None) if Instant::now() >= deadline => break,
            Ok(None) => {}
            Err(e) if !reopened => {
                // One fresh session, in case the connection dropped.
                reopened = true;
                s.close().await;
                let again = match inbox {
                    Some(i) => i.open().await,
                    None => Err("no inbox".to_string()),
                };
                match again {
                    Ok(fresh) => s = fresh,
                    Err(_) => {
                        return result(
                            "degraded",
                            Some(format!("the test message was sent, but the monitor inbox could not be read afterwards ({e})")),
                            Some(status),
                            None,
                            details,
                        )
                    }
                }
            }
            Err(e) => {
                s.close().await;
                return result(
                    "degraded",
                    Some(format!("the test message was sent, but the monitor inbox could not be read afterwards ({e})")),
                    Some(status),
                    None,
                    details,
                );
            }
        }
    }
    s.close().await;
    let minutes = wait.as_secs().div_ceil(60);
    result(
        "down",
        Some(format!(
            "the site accepted the test message (HTTP {status}) but its confirmation e-mail did not reach the monitor inbox within {minutes} minutes"
        )),
        Some(status),
        None,
        details,
    )
}

fn ms(d: Duration) -> i32 {
    i32::try_from(d.as_millis()).unwrap_or(i32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_handlers_reason() {
        assert_eq!(
            reason(br#"{"message":"Email is invalid"}"#).as_deref(),
            Some("Email is invalid")
        );
        assert_eq!(
            reason(b"Too many requests").as_deref(),
            Some("Too many requests")
        );
        assert_eq!(reason(b"<html><body>500</body></html>"), None);
        assert_eq!(reason(b""), None);
    }

    #[test]
    fn config_needs_consent_and_reads_defaults() {
        let c: SubmitConfig = serde_json::from_value(json!({
            "fields": {"email": "{mailbox}"},
            "consent": {"agreed_by": "Owner", "agreed_on": "2026-12-15"}
        }))
        .expect("config");
        assert_eq!(c.format, SubmitFormat::Json);
        assert_eq!(c.confirm, Confirm::Mailbox);
        assert!(serde_json::from_value::<SubmitConfig>(json!({"fields": {}})).is_err());
    }
}
