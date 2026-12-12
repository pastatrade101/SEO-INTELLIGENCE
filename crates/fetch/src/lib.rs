//! Outbound HTTP for everything that contacts customer-controlled addresses:
//! the crawler, uptime monitors and notification webhooks.
//!
//! Protections (threat model T6, T7):
//! - Only `http`/`https`, no credentials in URLs, optional port allowlist.
//! - Hostnames are resolved by [`Resolve`] and every address is checked
//!   against [`IpPolicy`] *before* connecting. The HTTP client connects only
//!   to the checked addresses, so a second DNS answer cannot redirect the
//!   connection (DNS rebinding). IP-literal URLs are checked directly.
//! - Redirects are never followed by the HTTP client. [`Fetcher::get`]
//!   follows them itself, re-checking every hop, and reports chains and loops.
//! - Bodies are read as a stream and cut at `max_body_bytes` *after*
//!   decompression, which bounds decompression bombs.
//! - Environment proxies are ignored, so traffic cannot be routed around the
//!   address checks.

pub mod ip;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bytes::{Bytes, BytesMut};
use futures::StreamExt;
use http::{HeaderMap, HeaderValue, Method};
use url::{Host, Url};

pub use ip::{is_public, IpPolicy};
pub use ipnet::IpNet;

/// Hostname resolution. Production uses [`SystemResolver`]; tests and
/// fixtures use [`StaticResolver`] so that no real DNS is involved.
#[async_trait]
pub trait Resolve: Send + Sync + 'static {
    async fn resolve(&self, host: &str) -> std::io::Result<Vec<IpAddr>>;
}

/// The operating system resolver (getaddrinfo through Tokio).
pub struct SystemResolver;

#[async_trait]
impl Resolve for SystemResolver {
    async fn resolve(&self, host: &str) -> std::io::Result<Vec<IpAddr>> {
        let addrs = tokio::net::lookup_host((host, 0)).await?;
        Ok(addrs.map(|a| a.ip()).collect())
    }
}

/// Fixed host-to-address table. Unknown hosts fail to resolve.
#[derive(Default, Clone)]
pub struct StaticResolver {
    map: HashMap<String, Vec<IpAddr>>,
}

impl StaticResolver {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn with(mut self, host: &str, ip: IpAddr) -> Self {
        self.map
            .entry(host.to_ascii_lowercase())
            .or_default()
            .push(ip);
        self
    }
}

#[async_trait]
impl Resolve for StaticResolver {
    async fn resolve(&self, host: &str) -> std::io::Result<Vec<IpAddr>> {
        self.map
            .get(&host.to_ascii_lowercase())
            .cloned()
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "unknown host"))
    }
}

#[derive(Clone, Debug)]
pub struct FetchConfig {
    pub ip_policy: IpPolicy,
    /// `None` allows any port. Production default: 80, 443, 8080, 8443.
    pub allowed_ports: Option<Vec<u16>>,
    pub user_agent: String,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub max_body_bytes: usize,
    pub max_redirects: usize,
}

impl Default for FetchConfig {
    fn default() -> Self {
        Self {
            ip_policy: IpPolicy::default(),
            allowed_ports: Some(vec![80, 443, 8080, 8443]),
            user_agent: default_user_agent(),
            connect_timeout: Duration::from_secs(10),
            request_timeout: Duration::from_secs(30),
            max_body_bytes: 5 * 1024 * 1024,
            max_redirects: 10,
        }
    }
}

pub fn default_user_agent() -> String {
    format!(
        "SEOIntelligenceBot/{} (+self-hosted SEO monitoring)",
        env!("CARGO_PKG_VERSION")
    )
}

/// The product token robots.txt groups are matched against.
pub const ROBOTS_TOKEN: &str = "SEOIntelligenceBot";

#[derive(Debug, thiserror::Error)]
pub enum FetchError {
    #[error("invalid url: {0}")]
    InvalidUrl(String),
    /// The destination is not allowed (private address, port, scheme).
    #[error("blocked: {0}")]
    Blocked(String),
    #[error("dns resolution failed: {0}")]
    Dns(String),
    #[error("timed out")]
    Timeout,
    #[error("connection failed: {0}")]
    Connect(String),
    #[error("request failed: {0}")]
    Request(String),
    #[error("redirect loop")]
    RedirectLoop { hops: Vec<Hop> },
    #[error("too many redirects")]
    TooManyRedirects { hops: Vec<Hop> },
    #[error("redirect to a disallowed destination: {reason}")]
    RedirectBlocked { hops: Vec<Hop>, reason: String },
}

impl FetchError {
    /// Worth retrying later (network trouble), as opposed to a policy or
    /// content problem that will not change.
    pub fn is_transient(&self) -> bool {
        matches!(
            self,
            FetchError::Timeout
                | FetchError::Connect(_)
                | FetchError::Dns(_)
                | FetchError::Request(_)
        )
    }

    /// Short machine-readable kind, stored with crawl and check results.
    pub fn kind(&self) -> &'static str {
        match self {
            FetchError::InvalidUrl(_) => "invalid_url",
            FetchError::Blocked(_) => "blocked",
            FetchError::Dns(_) => "dns",
            FetchError::Timeout => "timeout",
            FetchError::Connect(_) => "connect",
            FetchError::Request(_) => "request",
            FetchError::RedirectLoop { .. } => "redirect_loop",
            FetchError::TooManyRedirects { .. } => "too_many_redirects",
            FetchError::RedirectBlocked { .. } => "redirect_blocked",
        }
    }
}

/// One step of a redirect chain.
#[derive(Clone, Debug, serde::Serialize)]
pub struct Hop {
    pub url: String,
    pub status: u16,
    pub location: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Response {
    pub url: Url,
    pub status: u16,
    pub headers: HeaderMap,
    pub body: Bytes,
    /// The body was longer than the limit and was cut.
    pub truncated: bool,
    pub elapsed: Duration,
    pub remote_addr: Option<SocketAddr>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|v| v.to_str().ok())
    }
    pub fn is_redirect(&self) -> bool {
        (300..400).contains(&self.status) && self.status != 304
    }
}

/// Result of a GET that followed redirects.
#[derive(Clone, Debug)]
pub struct Fetched {
    /// Redirect responses before the final one (empty when none).
    pub redirects: Vec<Hop>,
    pub response: Response,
}

#[derive(Clone, Debug, Default)]
pub struct RequestOptions {
    pub method_head: bool,
    pub if_none_match: Option<String>,
    pub if_modified_since: Option<String>,
    pub accept: Option<&'static str>,
    /// Overrides [`FetchConfig::max_body_bytes`] for this request.
    pub max_body_bytes: Option<usize>,
    pub extra_headers: Vec<(&'static str, String)>,
    /// Overrides [`FetchConfig::request_timeout`] for this request (it can
    /// only shorten it: the client-wide timeout still applies).
    pub timeout: Option<Duration>,
}

/// Adapts [`Resolve`] to reqwest, dropping disallowed addresses.
struct GuardedResolver {
    inner: Arc<dyn Resolve>,
    policy: IpPolicy,
}

impl reqwest::dns::Resolve for GuardedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let inner = self.inner.clone();
        let policy = self.policy.clone();
        let host = name.as_str().to_string();
        Box::pin(async move {
            let ips = inner.resolve(&host).await?;
            let allowed: Vec<SocketAddr> = ips
                .into_iter()
                .filter(|ip| policy.allows(*ip))
                .map(|ip| SocketAddr::new(ip, 0))
                .collect();
            if allowed.is_empty() {
                return Err(Box::new(BlockedAddress) as Box<dyn std::error::Error + Send + Sync>);
            }
            let addrs: reqwest::dns::Addrs = Box::new(allowed.into_iter());
            Ok(addrs)
        })
    }
}

#[derive(Debug)]
struct BlockedAddress;
impl std::fmt::Display for BlockedAddress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("host resolves only to non-public addresses")
    }
}
impl std::error::Error for BlockedAddress {}

#[derive(Clone)]
pub struct Fetcher {
    client: reqwest::Client,
    config: Arc<FetchConfig>,
    resolver: Arc<dyn Resolve>,
}

impl Fetcher {
    pub fn new(config: FetchConfig, resolver: Arc<dyn Resolve>) -> Result<Self, FetchError> {
        let client = reqwest::Client::builder()
            .user_agent(config.user_agent.clone())
            .redirect(reqwest::redirect::Policy::none())
            .no_proxy()
            .connect_timeout(config.connect_timeout)
            .timeout(config.request_timeout)
            .pool_idle_timeout(Duration::from_secs(30))
            .pool_max_idle_per_host(4)
            .https_only(false)
            .dns_resolver(Arc::new(GuardedResolver {
                inner: resolver.clone(),
                policy: config.ip_policy.clone(),
            }))
            .build()
            .map_err(|e| FetchError::Request(e.to_string()))?;
        Ok(Self {
            client,
            config: Arc::new(config),
            resolver,
        })
    }

    pub fn config(&self) -> &FetchConfig {
        &self.config
    }

    pub fn resolver(&self) -> Arc<dyn Resolve> {
        self.resolver.clone()
    }

    /// Checks scheme, credentials, port and IP-literal hosts. Hostnames are
    /// checked at connect time by the guarded resolver.
    pub fn check_url(&self, url: &Url) -> Result<(), FetchError> {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(FetchError::Blocked(format!("scheme {}", url.scheme())));
        }
        if !url.username().is_empty() || url.password().is_some() {
            return Err(FetchError::Blocked("credentials in url".into()));
        }
        if url.as_str().len() > 4096 {
            return Err(FetchError::InvalidUrl("url too long".into()));
        }
        let port = url
            .port_or_known_default()
            .ok_or_else(|| FetchError::InvalidUrl("no port".into()))?;
        if let Some(ports) = &self.config.allowed_ports {
            if !ports.contains(&port) {
                return Err(FetchError::Blocked(format!("port {port}")));
            }
        }
        match url.host() {
            None => Err(FetchError::InvalidUrl("no host".into())),
            Some(Host::Ipv4(a)) => self.check_ip(IpAddr::V4(a)),
            Some(Host::Ipv6(a)) => self.check_ip(IpAddr::V6(a)),
            Some(Host::Domain(_)) => Ok(()),
        }
    }

    fn check_ip(&self, ip: IpAddr) -> Result<(), FetchError> {
        if self.config.ip_policy.allows(ip) {
            Ok(())
        } else {
            Err(FetchError::Blocked("non-public address".into()))
        }
    }

    /// Resolves a hostname and returns only the allowed addresses; used by
    /// non-HTTP checks (TLS certificate inspection) that connect themselves.
    pub async fn resolve_allowed(&self, host: &str) -> Result<Vec<IpAddr>, FetchError> {
        if let Ok(ip) = host.trim_matches(['[', ']']).parse::<IpAddr>() {
            self.check_ip(ip)?;
            return Ok(vec![ip]);
        }
        let ips = self
            .resolver
            .resolve(host)
            .await
            .map_err(|e| FetchError::Dns(e.to_string()))?;
        let allowed: Vec<IpAddr> = ips
            .into_iter()
            .filter(|ip| self.config.ip_policy.allows(*ip))
            .collect();
        if allowed.is_empty() {
            return Err(FetchError::Blocked("non-public address".into()));
        }
        Ok(allowed)
    }

    /// One request, no redirect handling.
    pub async fn request(&self, url: &Url, opts: &RequestOptions) -> Result<Response, FetchError> {
        self.check_url(url)?;
        let method = if opts.method_head {
            Method::HEAD
        } else {
            Method::GET
        };
        let mut req = self.client.request(method, url.clone());
        if let Some(a) = opts.accept {
            req = req.header(http::header::ACCEPT, a);
        }
        if let Some(v) = &opts.if_none_match {
            if let Ok(h) = HeaderValue::from_str(v) {
                req = req.header(http::header::IF_NONE_MATCH, h);
            }
        }
        if let Some(v) = &opts.if_modified_since {
            if let Ok(h) = HeaderValue::from_str(v) {
                req = req.header(http::header::IF_MODIFIED_SINCE, h);
            }
        }
        for (k, v) in &opts.extra_headers {
            req = req.header(*k, v);
        }
        if let Some(t) = opts.timeout {
            req = req.timeout(t);
        }
        let started = Instant::now();
        let resp = req.send().await.map_err(map_reqwest)?;
        let max = opts.max_body_bytes.unwrap_or(self.config.max_body_bytes);
        read_response(url.clone(), resp, max, started).await
    }

    /// GET (or HEAD) following redirects up to `max_redirects`, checking
    /// every hop.
    pub async fn get(&self, url: &Url, opts: &RequestOptions) -> Result<Fetched, FetchError> {
        let mut current = url.clone();
        let mut redirects: Vec<Hop> = Vec::new();
        let mut seen = vec![current.as_str().to_string()];
        loop {
            let resp = self.request(&current, opts).await?;
            if !resp.is_redirect() {
                return Ok(Fetched {
                    redirects,
                    response: resp,
                });
            }
            let location = resp.header("location").map(str::to_string);
            redirects.push(Hop {
                url: current.to_string(),
                status: resp.status,
                location: location.clone(),
            });
            let Some(loc) = location else {
                // A 3xx without Location is the final answer.
                redirects.pop();
                return Ok(Fetched {
                    redirects,
                    response: resp,
                });
            };
            let next = current
                .join(&loc)
                .map_err(|e| FetchError::RedirectBlocked {
                    hops: redirects.clone(),
                    reason: format!("invalid location: {e}"),
                })?;
            if let Err(e) = self.check_url(&next) {
                return Err(FetchError::RedirectBlocked {
                    hops: redirects,
                    reason: e.to_string(),
                });
            }
            let key = next.as_str().to_string();
            if seen.contains(&key) {
                return Err(FetchError::RedirectLoop { hops: redirects });
            }
            if redirects.len() >= self.config.max_redirects {
                return Err(FetchError::TooManyRedirects { hops: redirects });
            }
            seen.push(key);
            current = next;
        }
    }

    /// POST a JSON body. Redirects are not followed.
    pub async fn post_json(
        &self,
        url: &Url,
        body: Vec<u8>,
        headers: &[(&str, String)],
    ) -> Result<Response, FetchError> {
        self.post(url, "application/json", body, headers, 64 * 1024)
            .await
    }

    /// POST without following redirects; the response body is capped at
    /// `max_body` bytes (after decompression).
    pub async fn post(
        &self,
        url: &Url,
        content_type: &str,
        body: Vec<u8>,
        headers: &[(&str, String)],
        max_body: usize,
    ) -> Result<Response, FetchError> {
        self.check_url(url)?;
        let mut req = self
            .client
            .post(url.clone())
            .header(http::header::CONTENT_TYPE, content_type)
            .body(body);
        for (k, v) in headers {
            req = req.header(*k, v);
        }
        let started = Instant::now();
        let resp = req.send().await.map_err(map_reqwest)?;
        read_response(url.clone(), resp, max_body, started).await
    }
}

async fn read_response(
    url: Url,
    resp: reqwest::Response,
    max: usize,
    started: Instant,
) -> Result<Response, FetchError> {
    let status = resp.status().as_u16();
    let headers = resp.headers().clone();
    let remote_addr = resp.remote_addr();
    let mut buf = BytesMut::new();
    let mut truncated = false;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(map_reqwest)?;
        let room = max.saturating_sub(buf.len());
        if chunk.len() > room {
            buf.extend_from_slice(&chunk[..room]);
            truncated = true;
            break;
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(Response {
        url,
        status,
        headers,
        body: buf.freeze(),
        truncated,
        elapsed: started.elapsed(),
        remote_addr,
    })
}

fn map_reqwest(e: reqwest::Error) -> FetchError {
    if e.is_timeout() {
        return FetchError::Timeout;
    }
    // Walk the source chain for the guarded resolver's refusal.
    let mut src: Option<&dyn std::error::Error> = Some(&e);
    while let Some(s) = src {
        if s.downcast_ref::<BlockedAddress>().is_some() {
            return FetchError::Blocked("non-public address".into());
        }
        if let Some(io) = s.downcast_ref::<std::io::Error>() {
            if io.kind() == std::io::ErrorKind::NotFound {
                return FetchError::Dns("host not found".into());
            }
        }
        src = s.source();
    }
    if e.is_connect() {
        return FetchError::Connect(short_error(&e));
    }
    FetchError::Request(short_error(&e))
}

/// Error text without the URL (which may contain customer query strings).
fn short_error(e: &reqwest::Error) -> String {
    let mut msg = e.to_string();
    if let Some(u) = e.url() {
        msg = msg.replace(u.as_str(), "<url>");
    }
    let mut src = std::error::Error::source(e);
    while let Some(s) = src {
        msg.push_str(": ");
        msg.push_str(&s.to_string());
        src = s.source();
    }
    msg.chars().take(300).collect()
}
