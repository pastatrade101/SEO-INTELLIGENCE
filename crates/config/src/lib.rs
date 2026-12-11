//! Environment-based configuration. Every binary validates its configuration at
//! startup and refuses to run with an invalid or incomplete one.
//!
//! All variables are prefixed `SEO_`. See `deployment/env.example`.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::time::Duration;

use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use seo_core::Secret;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("missing required setting {0}")]
    Missing(&'static str),
    #[error("invalid value for {0}: {1}")]
    Invalid(&'static str, String),
}

/// Source of raw settings. Production uses the process environment; tests pass a map.
pub trait Source {
    fn get(&self, key: &str) -> Option<String>;
}

pub struct Env;
impl Source for Env {
    fn get(&self, key: &str) -> Option<String> {
        std::env::var(key).ok().filter(|v| !v.is_empty())
    }
}

impl Source for HashMap<String, String> {
    fn get(&self, key: &str) -> Option<String> {
        HashMap::get(self, key).cloned().filter(|v| !v.is_empty())
    }
}

fn required(src: &dyn Source, key: &'static str) -> Result<String, ConfigError> {
    src.get(key).ok_or(ConfigError::Missing(key))
}

fn parsed<T: std::str::FromStr>(
    src: &dyn Source,
    key: &'static str,
    default: T,
) -> Result<T, ConfigError>
where
    T::Err: std::fmt::Display,
{
    match src.get(key) {
        None => Ok(default),
        Some(v) => v
            .parse()
            .map_err(|e: T::Err| ConfigError::Invalid(key, e.to_string())),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    Json,
    Pretty,
}

#[derive(Debug, Clone)]
pub struct DatabaseConfig {
    pub url: Secret<String>,
    pub max_connections: u32,
    pub acquire_timeout: Duration,
}

impl DatabaseConfig {
    pub fn load(src: &dyn Source) -> Result<Self, ConfigError> {
        let url = required(src, "SEO_DATABASE_URL")?;
        if !url.starts_with("postgres://") && !url.starts_with("postgresql://") {
            return Err(ConfigError::Invalid(
                "SEO_DATABASE_URL",
                "must be a postgres:// URL".into(),
            ));
        }
        let max_connections = parsed(src, "SEO_DATABASE_MAX_CONNECTIONS", 10u32)?;
        if !(1..=500).contains(&max_connections) {
            return Err(ConfigError::Invalid(
                "SEO_DATABASE_MAX_CONNECTIONS",
                "must be 1-500".into(),
            ));
        }
        Ok(Self {
            url: Secret::new(url),
            max_connections,
            acquire_timeout: Duration::from_secs(parsed(
                src,
                "SEO_DATABASE_ACQUIRE_TIMEOUT_SECS",
                5u64,
            )?),
        })
    }
}

/// A 256-bit encryption key with an identifier stored next to every ciphertext,
/// so keys can be rotated without re-encrypting everything at once.
#[derive(Clone)]
pub struct MasterKey {
    pub id: String,
    pub key: Secret<[u8; 32]>,
}

impl std::fmt::Debug for MasterKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MasterKey")
            .field("id", &self.id)
            .field("key", &"[redacted]")
            .finish()
    }
}

/// Current key plus any retired keys still needed for decryption.
#[derive(Debug, Clone)]
pub struct KeyRing {
    pub current: MasterKey,
    pub retired: Vec<MasterKey>,
}

fn parse_key(id: &str, b64: &str, var: &'static str) -> Result<MasterKey, ConfigError> {
    let bytes = STANDARD
        .decode(b64.trim())
        .map_err(|_| ConfigError::Invalid(var, "must be base64".into()))?;
    let key: [u8; 32] = bytes
        .try_into()
        .map_err(|_| ConfigError::Invalid(var, "must decode to exactly 32 bytes".into()))?;
    if id.is_empty() || id.len() > 32 || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    {
        return Err(ConfigError::Invalid(
            var,
            "key id must be 1-32 chars of [A-Za-z0-9-]".into(),
        ));
    }
    Ok(MasterKey {
        id: id.to_string(),
        key: Secret::new(key),
    })
}

impl KeyRing {
    /// `SEO_MASTER_KEY` = base64 key, `SEO_MASTER_KEY_ID` = its id (default `k1`),
    /// `SEO_RETIRED_KEYS` = comma-separated `id:base64` pairs.
    pub fn load(src: &dyn Source) -> Result<Self, ConfigError> {
        let id = src.get("SEO_MASTER_KEY_ID").unwrap_or_else(|| "k1".into());
        let current = parse_key(&id, &required(src, "SEO_MASTER_KEY")?, "SEO_MASTER_KEY")?;
        let mut retired = Vec::new();
        if let Some(list) = src.get("SEO_RETIRED_KEYS") {
            for entry in list.split(',').filter(|e| !e.trim().is_empty()) {
                let (rid, rkey) = entry.trim().split_once(':').ok_or_else(|| {
                    ConfigError::Invalid("SEO_RETIRED_KEYS", "entries must be id:base64".into())
                })?;
                if rid == current.id {
                    return Err(ConfigError::Invalid(
                        "SEO_RETIRED_KEYS",
                        "retired key id equals current key id".into(),
                    ));
                }
                retired.push(parse_key(rid, rkey, "SEO_RETIRED_KEYS")?);
            }
        }
        Ok(Self { current, retired })
    }

    pub fn get(&self, id: &str) -> Option<&MasterKey> {
        std::iter::once(&self.current)
            .chain(self.retired.iter())
            .find(|k| k.id == id)
    }
}

#[derive(Debug, Clone)]
pub struct ApiConfig {
    pub bind: SocketAddr,
    pub database: DatabaseConfig,
    pub keys: KeyRing,
    pub log_format: LogFormat,
    pub session_ttl: Duration,
    pub session_idle_timeout: Duration,
    pub cors_allowed_origins: Vec<String>,
    pub request_body_limit_bytes: usize,
    pub request_timeout: Duration,
    pub max_concurrent_requests: usize,
    pub login_rate_per_minute: u32,
    pub agent_rate_per_minute: u32,
    /// Only trust `X-Forwarded-For` when the API sits behind the bundled Caddy.
    pub trust_forwarded_for: bool,
}

pub fn log_format(src: &dyn Source) -> Result<LogFormat, ConfigError> {
    match src.get("SEO_LOG_FORMAT").as_deref() {
        None | Some("json") => Ok(LogFormat::Json),
        Some("pretty") => Ok(LogFormat::Pretty),
        Some(other) => Err(ConfigError::Invalid(
            "SEO_LOG_FORMAT",
            format!("unknown format {other}"),
        )),
    }
}

impl ApiConfig {
    pub fn load(src: &dyn Source) -> Result<Self, ConfigError> {
        let origins = src
            .get("SEO_CORS_ALLOWED_ORIGINS")
            .map(|v| {
                v.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        for o in &origins {
            if o == "*" || !(o.starts_with("https://") || o.starts_with("http://")) {
                return Err(ConfigError::Invalid(
                    "SEO_CORS_ALLOWED_ORIGINS",
                    "list explicit http(s) origins; '*' is not allowed".into(),
                ));
            }
        }
        Ok(Self {
            bind: parsed(src, "SEO_API_BIND", SocketAddr::from(([0, 0, 0, 0], 8080)))?,
            database: DatabaseConfig::load(src)?,
            keys: KeyRing::load(src)?,
            log_format: log_format(src)?,
            session_ttl: Duration::from_secs(parsed(src, "SEO_SESSION_TTL_SECS", 12 * 3600u64)?),
            session_idle_timeout: Duration::from_secs(parsed(
                src,
                "SEO_SESSION_IDLE_SECS",
                2 * 3600u64,
            )?),
            cors_allowed_origins: origins,
            request_body_limit_bytes: parsed(
                src,
                "SEO_REQUEST_BODY_LIMIT_BYTES",
                1024 * 1024usize,
            )?,
            request_timeout: Duration::from_secs(parsed(src, "SEO_REQUEST_TIMEOUT_SECS", 30u64)?),
            max_concurrent_requests: parsed(src, "SEO_MAX_CONCURRENT_REQUESTS", 512usize)?,
            login_rate_per_minute: parsed(src, "SEO_LOGIN_RATE_PER_MINUTE", 10u32)?,
            agent_rate_per_minute: parsed(src, "SEO_AGENT_RATE_PER_MINUTE", 600u32)?,
            trust_forwarded_for: parsed(src, "SEO_TRUST_FORWARDED_FOR", false)?,
        })
    }
}

#[derive(Debug, Clone)]
pub struct WorkerConfig {
    pub database: DatabaseConfig,
    pub keys: KeyRing,
    pub log_format: LogFormat,
    pub worker_id: String,
    pub concurrency: usize,
    pub lease: Duration,
    pub poll_interval: Duration,
    pub shutdown_grace: Duration,
    pub job_retention: Duration,
}

impl WorkerConfig {
    pub fn load(src: &dyn Source) -> Result<Self, ConfigError> {
        let concurrency = parsed(src, "SEO_WORKER_CONCURRENCY", 8usize)?;
        if !(1..=256).contains(&concurrency) {
            return Err(ConfigError::Invalid(
                "SEO_WORKER_CONCURRENCY",
                "must be 1-256".into(),
            ));
        }
        let lease = Duration::from_secs(parsed(src, "SEO_WORKER_LEASE_SECS", 60u64)?);
        if lease < Duration::from_secs(15) {
            return Err(ConfigError::Invalid(
                "SEO_WORKER_LEASE_SECS",
                "must be at least 15".into(),
            ));
        }
        let default_id = format!(
            "worker-{}",
            src.get("HOSTNAME").unwrap_or_else(|| "local".into())
        );
        Ok(Self {
            database: DatabaseConfig::load(src)?,
            keys: KeyRing::load(src)?,
            log_format: log_format(src)?,
            worker_id: src.get("SEO_WORKER_ID").unwrap_or(default_id),
            concurrency,
            lease,
            poll_interval: Duration::from_millis(parsed(src, "SEO_WORKER_POLL_MS", 1000u64)?),
            shutdown_grace: Duration::from_secs(parsed(
                src,
                "SEO_WORKER_SHUTDOWN_GRACE_SECS",
                30u64,
            )?),
            job_retention: Duration::from_secs(
                parsed(src, "SEO_JOB_RETENTION_DAYS", 30u64)? * 86_400,
            ),
        })
    }
}

#[derive(Debug, Clone)]
pub struct SchedulerConfig {
    pub database: DatabaseConfig,
    pub log_format: LogFormat,
    pub tick: Duration,
}

impl SchedulerConfig {
    pub fn load(src: &dyn Source) -> Result<Self, ConfigError> {
        Ok(Self {
            database: DatabaseConfig::load(src)?,
            log_format: log_format(src)?,
            tick: Duration::from_secs(parsed(src, "SEO_SCHEDULER_TICK_SECS", 15u64)?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> HashMap<String, String> {
        HashMap::from([
            (
                "SEO_DATABASE_URL".into(),
                "postgres://u:p@localhost/db".into(),
            ),
            ("SEO_MASTER_KEY".into(), STANDARD.encode([7u8; 32])),
        ])
    }

    #[test]
    fn api_defaults_load() {
        let cfg = ApiConfig::load(&base()).expect("valid config");
        assert_eq!(cfg.bind.port(), 8080);
        assert_eq!(cfg.keys.current.id, "k1");
        assert!(!cfg.trust_forwarded_for);
        // database url never printed
        assert!(!format!("{cfg:?}").contains("u:p@"));
    }

    #[test]
    fn rejects_bad_values() {
        let mut m = base();
        m.insert("SEO_MASTER_KEY".into(), STANDARD.encode([1u8; 16]));
        assert!(matches!(
            ApiConfig::load(&m),
            Err(ConfigError::Invalid("SEO_MASTER_KEY", _))
        ));

        let mut m = base();
        m.insert("SEO_CORS_ALLOWED_ORIGINS".into(), "*".into());
        assert!(ApiConfig::load(&m).is_err());

        let mut m = base();
        m.remove("SEO_DATABASE_URL");
        assert!(matches!(
            ApiConfig::load(&m),
            Err(ConfigError::Missing("SEO_DATABASE_URL"))
        ));

        let mut m = base();
        m.insert("SEO_WORKER_LEASE_SECS".into(), "5".into());
        assert!(WorkerConfig::load(&m).is_err());
    }

    #[test]
    fn keyring_with_retired_keys() {
        let mut m = base();
        m.insert("SEO_MASTER_KEY_ID".into(), "k2".into());
        m.insert(
            "SEO_RETIRED_KEYS".into(),
            format!("k1:{}", STANDARD.encode([9u8; 32])),
        );
        let ring = KeyRing::load(&m).expect("valid");
        assert!(ring.get("k1").is_some());
        assert!(ring.get("k2").is_some());
        assert!(ring.get("k3").is_none());
    }
}
