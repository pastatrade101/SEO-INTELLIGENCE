//! Job handlers registered by the worker: maintenance, crawling and
//! analysis, monitoring, incident notifications.

pub mod alerts;
pub mod crawl;
pub mod ops;
pub mod search;

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use seo_job_engine::{JobContext, JobError, JobHandler, Registry};
use serde_json::{json, Value};

pub const PRUNE_NONCES: &str = "maintenance.prune_agent_nonces";
pub const PRUNE_SESSIONS: &str = "maintenance.prune_sessions";
pub const PRUNE_JOBS: &str = "maintenance.prune_jobs";
pub const PRUNE_HISTORY: &str = "maintenance.prune_history";

/// Everything handlers need besides the database.
pub struct Deps {
    pub fetcher: seo_fetch::Fetcher,
    pub crawler: seo_crawler::run::CrawlerDeps,
    pub roots: Arc<rustls::RootCertStore>,
    pub dns: Arc<dyn seo_monitoring::DnsLookup>,
    pub mailer: Option<seo_notify::Mailer>,
    pub keys: seo_config::KeyRing,
    pub app_url: Option<String>,
    pub crawl_history_keep: i64,
    pub monitor_check_retention_days: i64,
    /// Wait before re-running a failed website check (zero: no re-check).
    pub monitor_confirm: Duration,
    /// URLs probed when a website check fails; when none answers, the
    /// checking server itself is offline (empty: guard off).
    pub monitor_control_urls: Vec<String>,
    /// Google OAuth / Search Console client, when configured.
    pub google: Option<Arc<seo_google::GoogleClient>>,
    /// The monitor inbox for test messages, when configured.
    pub inbox: Option<Arc<dyn seo_monitoring::Inbox>>,
    /// How often a test message's confirmation is looked for.
    pub inbox_poll: Duration,
}

impl Deps {
    /// Production dependencies from configuration.
    pub fn from_config(cfg: &seo_config::WorkerConfig) -> anyhow::Result<Self> {
        let mut allowed = Vec::new();
        for c in &cfg.outbound.allowed_private_cidrs {
            allowed.push(c.parse::<seo_fetch::IpNet>()?);
        }
        let fetcher = seo_fetch::Fetcher::new(
            seo_fetch::FetchConfig {
                ip_policy: seo_fetch::IpPolicy {
                    allowed_private: allowed,
                },
                allowed_ports: cfg.outbound.allowed_ports.clone(),
                request_timeout: cfg.outbound.request_timeout,
                ..seo_fetch::FetchConfig::default()
            },
            Arc::new(seo_fetch::SystemResolver),
        )?;
        let mailer = match &cfg.smtp {
            Some(s) => Some(seo_notify::Mailer::new(s.url.expose(), &s.from)?),
            None => None,
        };
        let dns: Arc<dyn seo_monitoring::DnsLookup> =
            Arc::new(seo_monitoring::HickoryLookup::from_system().map_err(anyhow::Error::msg)?);
        let google = cfg.google.as_ref().map(|g| {
            Arc::new(seo_google::GoogleClient::new(
                fetcher.clone(),
                seo_google::Endpoints::google(),
                g.client_id.clone(),
                g.client_secret.clone(),
                g.redirect_uri.clone(),
            ))
        });
        Ok(Self {
            google,
            crawler: seo_crawler::run::CrawlerDeps::new(
                fetcher.clone(),
                cfg.crawler_global_concurrency,
            ),
            fetcher,
            roots: seo_monitoring::default_roots(),
            dns,
            mailer,
            keys: cfg.keys.clone(),
            app_url: cfg.app_url.clone(),
            crawl_history_keep: cfg.crawl_history_keep,
            monitor_check_retention_days: cfg.monitor_check_retention_days,
            monitor_confirm: cfg.monitor_confirm,
            monitor_control_urls: cfg.monitor_control_urls.clone(),
            inbox: cfg.monitor_inbox.as_ref().map(|i| {
                Arc::new(seo_monitoring::ImapInbox::new(
                    seo_monitoring::ImapSettings {
                        host: i.host.clone(),
                        port: i.port,
                        tls: i.tls,
                        user: i.user.clone(),
                        password: i.password.expose().clone(),
                        address: i.user.clone(),
                    },
                    seo_monitoring::default_roots(),
                )) as Arc<dyn seo_monitoring::Inbox>
            }),
            inbox_poll: seo_monitoring::submit::DEFAULT_POLL,
        })
    }
}

impl Deps {
    /// Dependencies built from parts, for tests and embedding: no SMTP
    /// unless a mailer is given, default TLS roots, no re-check delay and no
    /// control-URL guard (see [`Deps::with_monitor_guard`]).
    pub fn from_parts(
        fetcher: seo_fetch::Fetcher,
        dns: Arc<dyn seo_monitoring::DnsLookup>,
        keys: seo_config::KeyRing,
        mailer: Option<seo_notify::Mailer>,
    ) -> Self {
        Self {
            crawler: seo_crawler::run::CrawlerDeps::new(fetcher.clone(), 8),
            fetcher,
            roots: seo_monitoring::default_roots(),
            dns,
            mailer,
            keys,
            app_url: None,
            crawl_history_keep: 10,
            monitor_check_retention_days: 90,
            monitor_confirm: Duration::ZERO,
            monitor_control_urls: Vec::new(),
            google: None,
            inbox: None,
            inbox_poll: seo_monitoring::submit::DEFAULT_POLL,
        }
    }

    /// Uses this monitor inbox for test messages, looked at every `poll`.
    pub fn with_inbox(mut self, inbox: Arc<dyn seo_monitoring::Inbox>, poll: Duration) -> Self {
        self.inbox = Some(inbox);
        self.inbox_poll = poll;
        self
    }

    /// Sets the failed-check re-check delay and the control URLs.
    pub fn with_monitor_guard(mut self, confirm: Duration, control_urls: Vec<String>) -> Self {
        self.monitor_confirm = confirm;
        self.monitor_control_urls = control_urls;
        self
    }

    /// Uses this Google client (tests point it at a local mock).
    pub fn with_google(mut self, client: seo_google::GoogleClient) -> Self {
        self.google = Some(Arc::new(client));
        self
    }
}

pub(crate) fn db_err(e: seo_db::DbError) -> JobError {
    JobError::Retryable(e.to_string())
}

struct PruneNonces;

#[async_trait]
impl JobHandler for PruneNonces {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let n = seo_db::agents::prune_nonces(&mut conn, seo_agent_protocol::NONCE_RETENTION_SECS)
            .await
            .map_err(db_err)?;
        Ok(json!({ "deleted": n }))
    }
}

struct PruneSessions;

#[async_trait]
impl JobHandler for PruneSessions {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let n = seo_db::users::prune_sessions(&mut conn)
            .await
            .map_err(db_err)?;
        Ok(json!({ "deleted": n }))
    }
}

struct PruneJobs {
    retention: Duration,
}

#[async_trait]
impl JobHandler for PruneJobs {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let n = seo_job_engine::queue::prune_jobs(&mut conn, self.retention)
            .await
            .map_err(db_err)?;
        Ok(json!({ "deleted": n }))
    }
}

struct PruneHistory {
    deps: Arc<Deps>,
}

#[async_trait]
impl JobHandler for PruneHistory {
    async fn handle(&self, ctx: &JobContext) -> Result<Value, JobError> {
        let mut conn = ctx
            .pool
            .acquire()
            .await
            .map_err(|e| JobError::Retryable(e.to_string()))?;
        let n = seo_db::crawls::prune_history(
            &mut conn,
            self.deps.crawl_history_keep,
            self.deps.monitor_check_retention_days,
        )
        .await
        .map_err(db_err)?;
        Ok(json!({ "deleted": n }))
    }
}

pub fn registry(deps: Arc<Deps>, job_retention: Duration) -> Registry {
    Registry::new()
        .register(
            seo_crawler::run::CRAWL_JOB,
            crawl::CrawlRun { deps: deps.clone() },
        )
        .register(ops::DISPATCH, ops::Dispatch { deps: deps.clone() })
        .register(ops::MONITOR_CHECK, ops::MonitorCheck { deps: deps.clone() })
        .register(search::CONNECT, search::Connect { deps: deps.clone() })
        .register(
            search::REFRESH_SITES,
            search::RefreshSites { deps: deps.clone() },
        )
        .register(search::SYNC, search::Sync { deps: deps.clone() })
        .register(alerts::DELIVER, alerts::Deliver { deps: deps.clone() })
        .register(PRUNE_HISTORY, PruneHistory { deps })
        .register(PRUNE_NONCES, PruneNonces)
        .register(PRUNE_SESSIONS, PruneSessions)
        .register(
            PRUNE_JOBS,
            PruneJobs {
                retention: job_retention,
            },
        )
}
