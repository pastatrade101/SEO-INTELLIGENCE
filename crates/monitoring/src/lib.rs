//! Website operations checks. Each check returns a
//! [`seo_db::monitoring::CheckResult`]: `up`, `degraded` or `down`, with
//! details. State changes, thresholds and incidents are handled by the
//! caller (worker).
//!
//! All network access uses the SSRF-protected fetcher, including the TLS
//! check, which connects only to addresses the fetcher's policy allows.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, RootCertStore, SignatureScheme};
use seo_db::monitoring::CheckResult;
use seo_fetch::{Fetcher, RequestOptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

pub mod form;
pub mod inbox;
pub mod submit;
pub use form::{check_form, FormConfig};
pub use inbox::{ImapInbox, ImapSettings, Inbox, InboxSession};
pub use submit::{check_submit, SubmitConfig};

fn down(error: impl Into<String>, latency: Option<i32>, details: Value) -> CheckResult {
    CheckResult {
        outcome: "down",
        latency_ms: latency,
        status_code: None,
        error: Some(error.into()),
        details,
        fingerprint: None,
    }
}

fn ms(d: Duration) -> i32 {
    d.as_millis().min(i32::MAX as u128) as i32
}

// -------------------------------------------------------------------- http

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HttpConfig {
    /// Accepted status codes. Default: any 2xx or 3xx (after redirects: 2xx).
    #[serde(default)]
    pub expected_status: Vec<u16>,
    /// Text that must appear in the response body (first 1 MiB).
    #[serde(default)]
    pub must_contain: Option<String>,
    /// Responses slower than this count as degraded. Default 5000 ms.
    #[serde(default)]
    pub slow_ms: Option<u32>,
}

pub async fn check_http(fetcher: &Fetcher, target: &str, cfg: &HttpConfig) -> CheckResult {
    let Ok(url) = Url::parse(target) else {
        return down("invalid url", None, json!({}));
    };
    let started = Instant::now();
    let opts = RequestOptions {
        max_body_bytes: Some(1024 * 1024),
        ..Default::default()
    };
    match fetcher.get(&url, &opts).await {
        Err(e) => down(
            e.kind(),
            Some(ms(started.elapsed())),
            json!({"error": e.to_string()}),
        ),
        Ok(f) => {
            let r = &f.response;
            let latency = ms(started.elapsed());
            let ok_status = if cfg.expected_status.is_empty() {
                (200..300).contains(&r.status)
            } else {
                cfg.expected_status.contains(&r.status)
            };
            let missing_text = cfg
                .must_contain
                .as_deref()
                .map(|t| !String::from_utf8_lossy(&r.body).contains(t))
                .unwrap_or(false);
            let slow = latency > cfg.slow_ms.unwrap_or(5000) as i32;
            let details = json!({
                "final_url": r.url.as_str(),
                "redirects": f.redirects.len(),
                "remote_ip": r.remote_addr.map(|a| a.ip().to_string()),
                "missing_text": missing_text,
                "slow": slow,
            });
            let (outcome, error) = if !ok_status {
                ("down", Some(format!("unexpected status {}", r.status)))
            } else if missing_text {
                ("down", Some("expected text not found".to_string()))
            } else if slow {
                ("degraded", Some(format!("slow response ({latency} ms)")))
            } else {
                ("up", None)
            };
            CheckResult {
                outcome,
                latency_ms: Some(latency),
                status_code: Some(i32::from(r.status)),
                error,
                details,
                fingerprint: None,
            }
        }
    }
}

// ----------------------------------------------------------------- content

/// robots.txt: up when reachable; the content hash is the fingerprint, so
/// any edit is reported as a change.
pub async fn check_robots(fetcher: &Fetcher, target: &str) -> CheckResult {
    let Ok(url) = Url::parse(target) else {
        return down("invalid url", None, json!({}));
    };
    let started = Instant::now();
    let opts = RequestOptions {
        max_body_bytes: Some(seo_crawler::robots::MAX_ROBOTS_BYTES),
        ..Default::default()
    };
    match fetcher.get(&url, &opts).await {
        Err(e) => down(e.kind(), Some(ms(started.elapsed())), json!({})),
        Ok(f) => {
            let r = f.response;
            let latency = ms(started.elapsed());
            let text = String::from_utf8_lossy(&r.body).to_string();
            let (outcome, fingerprint, error) = match r.status {
                200 => (
                    "up",
                    Some(hex::encode(Sha256::digest(text.as_bytes()))),
                    None,
                ),
                // No robots.txt is a valid state (everything allowed).
                400..=499 => ("up", Some(format!("status:{}", r.status)), None),
                s => ("down", None, Some(format!("HTTP {s}"))),
            };
            let policy =
                seo_crawler::robots::Robots::parse(&text).policy_for(seo_fetch::ROBOTS_TOKEN);
            CheckResult {
                outcome,
                latency_ms: Some(latency),
                status_code: Some(i32::from(r.status)),
                error,
                details: json!({
                    "bytes": r.body.len(),
                    "blocks_root": r.status == 200 && !policy.allowed("/"),
                    // Kept so a change can be shown as a diff.
                    "content": text.chars().take(20_000).collect::<String>(),
                }),
                fingerprint,
            }
        }
    }
}

pub async fn check_sitemap(fetcher: &Fetcher, target: &str) -> CheckResult {
    let Ok(url) = Url::parse(target) else {
        return down("invalid url", None, json!({}));
    };
    let started = Instant::now();
    let opts = RequestOptions {
        max_body_bytes: Some(20 * 1024 * 1024),
        ..Default::default()
    };
    match fetcher.get(&url, &opts).await {
        Err(e) => down(e.kind(), Some(ms(started.elapsed())), json!({})),
        Ok(f) => {
            let r = f.response;
            let latency = ms(started.elapsed());
            if r.status != 200 {
                return CheckResult {
                    outcome: "down",
                    latency_ms: Some(latency),
                    status_code: Some(i32::from(r.status)),
                    error: Some(format!("HTTP {}", r.status)),
                    details: json!({}),
                    fingerprint: None,
                };
            }
            let parsed =
                seo_crawler::sitemap::decode_body(&r.body, seo_crawler::sitemap::MAX_UNCOMPRESSED)
                    .and_then(|b| seo_crawler::sitemap::parse(&b));
            match parsed {
                Ok(s) => {
                    let (kind, n) = match &s {
                        seo_crawler::sitemap::Sitemap::UrlSet(v) => ("urlset", v.len()),
                        seo_crawler::sitemap::Sitemap::Index(v) => ("index", v.len()),
                    };
                    CheckResult {
                        outcome: if n == 0 { "degraded" } else { "up" },
                        latency_ms: Some(latency),
                        status_code: Some(200),
                        error: (n == 0).then(|| "sitemap is empty".to_string()),
                        details: json!({"kind": kind, "entries": n}),
                        fingerprint: None,
                    }
                }
                Err(e) => CheckResult {
                    outcome: "down",
                    latency_ms: Some(latency),
                    status_code: Some(200),
                    error: Some(e.to_string()),
                    details: json!({}),
                    fingerprint: None,
                },
            }
        }
    }
}

// --------------------------------------------------------------------- TLS

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SslConfig {
    /// Degraded when the certificate expires within this many days (default 14).
    #[serde(default)]
    pub warn_days: Option<i64>,
    #[serde(default)]
    pub port: Option<u16>,
}

/// Records the standard verification result but lets the handshake finish,
/// so the certificate can be inspected even when it is invalid. Used only
/// for an inspection connection that sends no application data.
#[derive(Debug)]
struct RecordingVerifier {
    inner: Arc<WebPkiServerVerifier>,
    result: Mutex<Option<String>>,
}

impl ServerCertVerifier for RecordingVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let r = self
            .inner
            .verify_server_cert(end_entity, intermediates, server_name, ocsp, now);
        if let Ok(mut slot) = self.result.lock() {
            *slot = Some(match r {
                Ok(_) => "valid".into(),
                Err(e) => e.to_string(),
            });
        }
        Ok(ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }
    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }
}

/// Mozilla's root store (webpki-roots).
pub fn default_roots() -> Arc<RootCertStore> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Arc::new(roots)
}

pub async fn check_ssl(
    fetcher: &Fetcher,
    host: &str,
    cfg: &SslConfig,
    roots: Arc<RootCertStore>,
) -> CheckResult {
    let started = Instant::now();
    let port = cfg.port.unwrap_or(443);
    let warn_days = cfg.warn_days.unwrap_or(14);
    let ips = match fetcher.resolve_allowed(host).await {
        Ok(ips) => ips,
        Err(e) => return down(e.kind(), None, json!({"error": e.to_string()})),
    };
    // ring is the provider used across this workspace (sqlx, reqwest); its
    // deprecation note is about post-quantum key exchange, which does not
    // matter for reading a certificate's validity.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let inner = match WebPkiServerVerifier::builder_with_provider(roots, provider.clone()).build() {
        Ok(v) => v,
        Err(e) => return down(format!("verifier: {e}"), None, json!({})),
    };
    let verifier = Arc::new(RecordingVerifier {
        inner,
        result: Mutex::new(None),
    });
    let config = match rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
    {
        Ok(b) => b
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_no_client_auth(),
        Err(e) => return down(format!("tls config: {e}"), None, json!({})),
    };
    let Ok(name) = ServerName::try_from(host.to_string()) else {
        return down("invalid host name", None, json!({}));
    };
    let addr = SocketAddr::new(ips[0], port);
    let connect = async {
        let tcp = tokio::net::TcpStream::connect(addr)
            .await
            .map_err(|e| format!("connect: {e}"))?;
        let tls = tokio_rustls::TlsConnector::from(Arc::new(config))
            .connect(name, tcp)
            .await
            .map_err(|e| format!("handshake: {e}"))?;
        let (_, session) = tls.get_ref();
        let certs: Vec<CertificateDer<'static>> = session
            .peer_certificates()
            .map(|c| c.iter().map(|x| x.clone().into_owned()).collect())
            .unwrap_or_default();
        let version = session.protocol_version().map(|v| format!("{v:?}"));
        Ok::<_, String>((certs, version))
    };
    let (certs, version) = match tokio::time::timeout(Duration::from_secs(15), connect).await {
        Err(_) => return down("timeout", Some(ms(started.elapsed())), json!({})),
        Ok(Err(e)) => return down(e, Some(ms(started.elapsed())), json!({})),
        Ok(Ok(x)) => x,
    };
    let latency = ms(started.elapsed());
    let verification = verifier
        .result
        .lock()
        .ok()
        .and_then(|r| r.clone())
        .unwrap_or_else(|| "not verified".into());
    let Some(leaf) = certs.first() else {
        return down("no certificate presented", Some(latency), json!({}));
    };
    let Ok((_, cert)) = x509_parser::parse_x509_certificate(leaf.as_ref()) else {
        return down("unparseable certificate", Some(latency), json!({}));
    };
    let not_after = cert.validity().not_after.timestamp();
    let now = chrono::Utc::now().timestamp();
    let days_remaining = (not_after - now).div_euclid(86_400);
    let sans: Vec<String> = cert
        .subject_alternative_name()
        .ok()
        .flatten()
        .map(|ext| {
            ext.value
                .general_names
                .iter()
                .filter_map(|n| match n {
                    x509_parser::extensions::GeneralName::DNSName(d) => Some((*d).to_string()),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default();
    let details = json!({
        "verification": verification,
        "subject": cert.subject().to_string(),
        "issuer": cert.issuer().to_string(),
        "not_before": chrono::DateTime::from_timestamp(cert.validity().not_before.timestamp(), 0),
        "not_after": chrono::DateTime::from_timestamp(not_after, 0),
        "days_remaining": days_remaining,
        "dns_names": sans,
        "protocol": version,
        "warn_days": warn_days,
    });
    let (outcome, error) = if verification != "valid" {
        ("down", Some(format!("certificate invalid: {verification}")))
    } else if days_remaining < warn_days {
        (
            "degraded",
            Some(format!("certificate expires in {days_remaining} day(s)")),
        )
    } else {
        ("up", None)
    };
    CheckResult {
        outcome,
        latency_ms: Some(latency),
        status_code: None,
        error,
        details,
        // Certificate rotation shows up as a change.
        fingerprint: Some(hex::encode(Sha256::digest(leaf.as_ref()))),
    }
}

// --------------------------------------------------------------------- DNS

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DnsConfig {
    /// Record types to watch (default A, AAAA, CNAME, MX, NS, TXT).
    #[serde(default)]
    pub record_types: Vec<String>,
}

pub const DEFAULT_RECORD_TYPES: &[&str] = &["A", "AAAA", "CNAME", "MX", "NS", "TXT"];

#[async_trait]
pub trait DnsLookup: Send + Sync + 'static {
    /// Records of one type as display strings. Ok(empty) when none exist.
    async fn lookup(&self, host: &str, record_type: &str) -> Result<Vec<String>, String>;
}

/// The system's configured resolvers, via hickory.
pub struct HickoryLookup {
    resolver: hickory_resolver::TokioResolver,
}

impl HickoryLookup {
    pub fn from_system() -> Result<Self, String> {
        let resolver = hickory_resolver::TokioResolver::builder_tokio()
            .map_err(|e| e.to_string())?
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Self { resolver })
    }
}

#[async_trait]
impl DnsLookup for HickoryLookup {
    async fn lookup(&self, host: &str, record_type: &str) -> Result<Vec<String>, String> {
        use hickory_resolver::proto::rr::RecordType;
        let rt: RecordType = record_type
            .parse()
            .map_err(|_| format!("unsupported record type {record_type}"))?;
        match self.resolver.lookup(host, rt).await {
            Ok(l) => Ok(l
                .answers()
                .iter()
                .filter(|r| r.record_type() == rt)
                .map(|r| r.data.to_string())
                .collect()),
            Err(e) if e.is_no_records_found() => Ok(vec![]),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// Fixed answers, for tests and fixtures.
#[derive(Default)]
pub struct StaticDns {
    pub records: Mutex<std::collections::HashMap<(String, String), Vec<String>>>,
}

#[async_trait]
impl DnsLookup for StaticDns {
    async fn lookup(&self, host: &str, record_type: &str) -> Result<Vec<String>, String> {
        Ok(self
            .records
            .lock()
            .map_err(|_| "poisoned".to_string())?
            .get(&(host.to_string(), record_type.to_string()))
            .cloned()
            .unwrap_or_default())
    }
}

/// Up when the name resolves; the sorted answers are the fingerprint, so
/// any change in records is reported.
pub async fn check_dns(dns: &dyn DnsLookup, host: &str, cfg: &DnsConfig) -> CheckResult {
    let started = Instant::now();
    let types: Vec<String> = if cfg.record_types.is_empty() {
        DEFAULT_RECORD_TYPES.iter().map(|s| s.to_string()).collect()
    } else {
        cfg.record_types
            .iter()
            .map(|s| s.to_ascii_uppercase())
            .collect()
    };
    let mut records = serde_json::Map::new();
    let mut errors = Vec::new();
    for t in &types {
        match dns.lookup(host, t).await {
            Ok(mut v) => {
                v.sort();
                records.insert(t.clone(), json!(v));
            }
            Err(e) => errors.push(format!("{t}: {e}")),
        }
    }
    let latency = ms(started.elapsed());
    let resolves = ["A", "AAAA", "CNAME"].iter().any(|t| {
        records
            .get(*t)
            .and_then(Value::as_array)
            .map(|a| !a.is_empty())
            .unwrap_or(false)
    });
    let canonical = serde_json::to_string(&records).unwrap_or_default();
    let (outcome, error) = if !errors.is_empty() && records.is_empty() {
        ("down", Some(errors.join("; ")))
    } else if !resolves {
        ("down", Some("no address records".to_string()))
    } else if !errors.is_empty() {
        ("degraded", Some(errors.join("; ")))
    } else {
        ("up", None)
    };
    CheckResult {
        outcome,
        latency_ms: Some(latency),
        status_code: None,
        error,
        details: json!({"records": records}),
        fingerprint: (!records.is_empty())
            .then(|| hex::encode(Sha256::digest(canonical.as_bytes()))),
    }
}
