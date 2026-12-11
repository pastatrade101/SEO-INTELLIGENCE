//! Incident notifications: message rendering, SMTP e-mail and signed
//! webhooks.
//!
//! Webhook requests go through [`seo_fetch::Fetcher`], so a webhook URL
//! cannot target private networks (SSRF). Each request carries
//! `X-SEO-Timestamp` and `X-SEO-Signature: v1=<hex>` where the signature is
//! HMAC-SHA256 over `"<timestamp>.<body>"` with the channel's secret.

use std::time::Duration;

use lettre::message::{header::ContentType, Mailbox};
use lettre::transport::smtp::authentication::Credentials;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use seo_db::incidents::Incident;
use seo_fetch::Fetcher;
use serde_json::{json, Value};
use url::Url;

#[derive(Debug, thiserror::Error)]
pub enum NotifyError {
    #[error("invalid configuration: {0}")]
    Config(String),
    /// Worth retrying (network, 5xx).
    #[error("delivery failed: {0}")]
    Transient(String),
    /// Will not succeed on retry (4xx, invalid address, blocked URL).
    #[error("delivery rejected: {0}")]
    Permanent(String),
}

// ------------------------------------------------------------------ e-mail

/// SMTP transport built from `SEO_SMTP_URL`:
/// - `smtps://user:pass@host:465` — implicit TLS;
/// - `smtp://user:pass@host:587` — STARTTLS, required;
/// - `smtp+insecure://host:25` — no TLS, only for a local relay or tests.
#[derive(Clone)]
pub struct Mailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

impl Mailer {
    pub fn new(smtp_url: &str, from: &str) -> Result<Self, NotifyError> {
        let from: Mailbox = from
            .parse()
            .map_err(|_| NotifyError::Config("SEO_SMTP_FROM is not a valid address".into()))?;
        let u = Url::parse(smtp_url)
            .map_err(|_| NotifyError::Config("SEO_SMTP_URL is not a valid URL".into()))?;
        let host = u
            .host_str()
            .ok_or_else(|| NotifyError::Config("SEO_SMTP_URL has no host".into()))?
            .to_string();
        let creds = (!u.username().is_empty()).then(|| {
            Credentials::new(
                percent_decode(u.username()),
                percent_decode(u.password().unwrap_or_default()),
            )
        });
        let builder = match u.scheme() {
            "smtps" => AsyncSmtpTransport::<Tokio1Executor>::relay(&host)
                .map_err(|e| NotifyError::Config(e.to_string()))?
                .port(u.port().unwrap_or(465)),
            "smtp" => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host)
                .map_err(|e| NotifyError::Config(e.to_string()))?
                .port(u.port().unwrap_or(587)),
            "smtp+insecure" => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&host)
                .port(u.port().unwrap_or(25)),
            other => {
                return Err(NotifyError::Config(format!(
                    "unsupported SMTP scheme {other}"
                )))
            }
        };
        let builder = builder.timeout(Some(Duration::from_secs(20)));
        let builder = match creds {
            Some(c) => builder.credentials(c),
            None => builder,
        };
        Ok(Self {
            transport: builder.build(),
            from,
        })
    }

    pub async fn send(&self, to: &[String], subject: &str, body: &str) -> Result<(), NotifyError> {
        if to.is_empty() {
            return Err(NotifyError::Permanent("no recipients".into()));
        }
        let mut builder = Message::builder().from(self.from.clone()).subject(subject);
        for r in to {
            let mb: Mailbox = r
                .parse()
                .map_err(|_| NotifyError::Permanent("invalid recipient address".into()))?;
            builder = builder.to(mb);
        }
        let msg = builder
            .header(ContentType::TEXT_PLAIN)
            .body(body.to_string())
            .map_err(|e| NotifyError::Permanent(e.to_string()))?;
        self.transport.send(msg).await.map(|_| ()).map_err(|e| {
            if e.is_permanent() {
                NotifyError::Permanent(short(&e.to_string()))
            } else {
                NotifyError::Transient(short(&e.to_string()))
            }
        })
    }
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={s}").as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

fn short(s: &str) -> String {
    s.chars().take(300).collect()
}

// ----------------------------------------------------------------- content

/// What a notification says. `app_url` (optional) is the public base URL
/// of the dashboard, used for a link back to the incident.
pub struct Rendered {
    pub subject: String,
    pub text: String,
    pub payload: Value,
}

pub fn render(incident: &Incident, event: &str, app_url: Option<&str>) -> Rendered {
    let verb = match event {
        "opened" => "New incident",
        "escalated" => "Incident escalated",
        "reminder" => "Still unacknowledged",
        "resolved" => "Resolved",
        _ => "Incident update",
    };
    let subject = format!(
        "[{}] {}: {}",
        incident.severity.to_uppercase(),
        verb,
        incident.title
    );
    let link = app_url.map(|u| {
        format!(
            "{}/orgs/{}/incidents/{}",
            u.trim_end_matches('/'),
            incident.organization_id,
            incident.id
        )
    });
    let mut text = format!(
        "{verb}: {}\n\nSeverity: {}\nStatus: {}\nOpened: {}\nEvents: {}\n",
        incident.title,
        incident.severity,
        incident.status,
        incident.opened_at.to_rfc3339(),
        incident.event_count
    );
    if let Some(r) = incident.resolved_at {
        text.push_str(&format!("Resolved: {}\n", r.to_rfc3339()));
    }
    if let Some(l) = &link {
        text.push_str(&format!("\nDetails: {l}\n"));
    }
    text.push_str("\nSent by SEO Intelligence incident monitoring.\n");
    let payload = json!({
        "event": event,
        "incident": {
            "id": incident.id,
            "organization_id": incident.organization_id,
            "website_id": incident.website_id,
            "title": incident.title,
            "severity": incident.severity,
            "status": incident.status,
            "source": incident.source,
            "opened_at": incident.opened_at,
            "resolved_at": incident.resolved_at,
            "event_count": incident.event_count,
        },
        "url": link,
        "sent_at": chrono::Utc::now(),
    });
    Rendered {
        subject,
        text,
        payload,
    }
}

// ---------------------------------------------------------------- webhooks

pub const SIGNATURE_HEADER: &str = "x-seo-signature";
pub const TIMESTAMP_HEADER: &str = "x-seo-timestamp";

pub fn sign(secret: &[u8], timestamp: i64, body: &[u8]) -> String {
    let mut msg = format!("{timestamp}.").into_bytes();
    msg.extend_from_slice(body);
    format!("v1={}", seo_security::hmac_sha256_hex(secret, &msg))
}

/// POSTs the payload. 2xx is success; 4xx (except 408/429) is permanent.
pub async fn send_webhook(
    fetcher: &Fetcher,
    url: &str,
    secret: &[u8],
    payload: &Value,
) -> Result<u16, NotifyError> {
    let u = Url::parse(url).map_err(|_| NotifyError::Permanent("invalid webhook URL".into()))?;
    let body = serde_json::to_vec(payload).map_err(|e| NotifyError::Permanent(e.to_string()))?;
    let ts = chrono::Utc::now().timestamp();
    let sig = sign(secret, ts, &body);
    let headers = [
        (TIMESTAMP_HEADER, ts.to_string()),
        (SIGNATURE_HEADER, sig),
        ("user-agent", seo_fetch::default_user_agent()),
    ];
    match fetcher.post_json(&u, body, &headers).await {
        Ok(r) if (200..300).contains(&r.status) => Ok(r.status),
        Ok(r) if r.status == 408 || r.status == 429 || r.status >= 500 => {
            Err(NotifyError::Transient(format!("HTTP {}", r.status)))
        }
        Ok(r) => Err(NotifyError::Permanent(format!("HTTP {}", r.status))),
        Err(e) if e.is_transient() => Err(NotifyError::Transient(e.to_string())),
        Err(e) => Err(NotifyError::Permanent(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signature_is_stable() {
        let a = sign(b"secret", 1_700_000_000, b"{}");
        assert_eq!(a, sign(b"secret", 1_700_000_000, b"{}"));
        assert_ne!(a, sign(b"other", 1_700_000_000, b"{}"));
        assert!(a.starts_with("v1="));
    }

    #[test]
    fn smtp_urls() {
        assert!(Mailer::new("smtps://u:p%40ss@mail.example.org", "alerts@example.org").is_ok());
        assert!(Mailer::new("smtp+insecure://127.0.0.1:2525", "alerts@example.org").is_ok());
        assert!(Mailer::new("http://mail.example.org", "alerts@example.org").is_err());
        assert!(Mailer::new("smtps://mail.example.org", "not an address").is_err());
        assert_eq!(percent_decode("p%40ss"), "p@ss");
    }
}
