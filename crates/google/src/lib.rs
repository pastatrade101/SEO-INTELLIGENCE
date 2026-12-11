//! Google OAuth 2.0 (authorization code with PKCE) and the Search Console
//! API, over the SSRF-guarded fetcher. Endpoints are configurable so tests
//! can run against a local mock; production uses [`Endpoints::google`].
//!
//! Tokens are never logged. Access tokens live only in memory for one job.

use std::time::Duration;

use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngCore;
use seo_core::Secret;
use seo_fetch::{FetchError, Fetcher, RequestOptions};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use tokio::time::Instant;
use url::Url;

pub mod insights;
#[cfg(feature = "mock")]
pub mod mock;

/// Background job kinds (shared by the API, which enqueues them, and the
/// worker, which runs them).
pub mod jobs {
    pub const CONNECT: &str = "google.connect";
    pub const REFRESH_SITES: &str = "google.refresh_sites";
    pub const SYNC: &str = "gsc.sync";
}

pub const SCOPE_SEARCH_CONSOLE: &str = "https://www.googleapis.com/auth/webmasters.readonly";
pub const SCOPE_ANALYTICS: &str = "https://www.googleapis.com/auth/analytics.readonly";

/// Rows per Search Analytics request (the API maximum).
pub const ROW_LIMIT: usize = 25_000;

#[derive(Debug, Clone)]
pub struct Endpoints {
    /// Browser authorization page (never fetched by the server).
    pub authorize: Url,
    pub token: Url,
    /// Search Console API base, ending in `/`.
    pub webmasters: Url,
}

impl Endpoints {
    #[allow(clippy::expect_used, reason = "constant URLs")]
    pub fn google() -> Self {
        Self {
            authorize: Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
                .expect("valid url"),
            token: Url::parse("https://oauth2.googleapis.com/token").expect("valid url"),
            webmasters: Url::parse("https://www.googleapis.com/webmasters/v3/").expect("valid url"),
        }
    }
}

// --------------------------------------------------------------- OAuth/PKCE

/// Random `state` for one authorization request (sent to Google, echoed back).
pub fn new_state() -> String {
    random_token(32)
}

/// PKCE (RFC 7636, S256): returns (verifier, challenge).
pub fn pkce_pair() -> (String, String) {
    let verifier = random_token(48);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

fn random_token(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::rngs::OsRng.fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

/// The URL to send the user's browser to. `access_type=offline` plus
/// `prompt=consent` makes Google return a refresh token.
pub fn authorization_url(
    endpoints: &Endpoints,
    client_id: &str,
    redirect_uri: &str,
    scopes: &[&str],
    state: &str,
    code_challenge: &str,
) -> String {
    let mut u = endpoints.authorize.clone();
    u.query_pairs_mut()
        .append_pair("response_type", "code")
        .append_pair("client_id", client_id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("scope", &scopes.join(" "))
        .append_pair("state", state)
        .append_pair("code_challenge", code_challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("access_type", "offline")
        .append_pair("prompt", "consent")
        .append_pair("include_granted_scopes", "true");
    u.to_string()
}

#[derive(Debug, thiserror::Error)]
pub enum GoogleError {
    /// The grant is no longer valid (revoked, expired, wrong client): a
    /// person has to reconnect the account.
    #[error("Google rejected the authorization; reconnect the account ({0})")]
    Reauth(String),
    /// The account lacks access to the resource.
    #[error("access denied by Google: {0}")]
    Forbidden(String),
    /// Quota or rate limit; retry later.
    #[error("Google rate limit or quota reached: {0}")]
    RateLimited(String),
    /// Network problem or Google server error; retry.
    #[error("temporary error talking to Google: {0}")]
    Transient(String),
    /// A request or response we cannot use; retrying will not help.
    #[error("{0}")]
    Permanent(String),
}

impl GoogleError {
    pub fn is_retryable(&self) -> bool {
        matches!(
            self,
            GoogleError::RateLimited(_) | GoogleError::Transient(_)
        )
    }
}

impl From<FetchError> for GoogleError {
    fn from(e: FetchError) -> Self {
        if e.is_transient() {
            GoogleError::Transient(e.to_string())
        } else {
            GoogleError::Permanent(e.to_string())
        }
    }
}

#[derive(Debug, Clone)]
pub struct TokenResponse {
    pub access_token: Secret<String>,
    pub refresh_token: Option<Secret<String>>,
    pub expires_in: Option<u64>,
    pub scope: Option<String>,
}

// ---------------------------------------------------------------- client

pub struct GoogleClient {
    fetcher: Fetcher,
    endpoints: Endpoints,
    client_id: String,
    client_secret: Secret<String>,
    redirect_uri: String,
    /// Minimum spacing between API calls from this client (quota courtesy).
    min_interval: Duration,
    last_call: Mutex<Option<Instant>>,
}

impl GoogleClient {
    pub fn new(
        fetcher: Fetcher,
        endpoints: Endpoints,
        client_id: String,
        client_secret: Secret<String>,
        redirect_uri: String,
    ) -> Self {
        Self {
            fetcher,
            endpoints,
            client_id,
            client_secret,
            redirect_uri,
            min_interval: Duration::from_millis(100),
            last_call: Mutex::new(None),
        }
    }

    pub fn endpoints(&self) -> &Endpoints {
        &self.endpoints
    }

    pub fn with_min_interval(mut self, d: Duration) -> Self {
        self.min_interval = d;
        self
    }

    async fn pace(&self) {
        let mut last = self.last_call.lock().await;
        if let Some(t) = *last {
            let next = t + self.min_interval;
            if next > Instant::now() {
                tokio::time::sleep_until(next).await;
            }
        }
        *last = Some(Instant::now());
    }

    async fn token_request(&self, form: &[(&str, &str)]) -> Result<TokenResponse, GoogleError> {
        self.pace().await;
        let body = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(form)
            .finish()
            .into_bytes();
        let res = self
            .fetcher
            .post(
                &self.endpoints.token,
                "application/x-www-form-urlencoded",
                body,
                &[],
                64 * 1024,
            )
            .await?;
        if (200..300).contains(&res.status) {
            return serde_json::from_slice::<TokenWire>(&res.body)
                .map(TokenWire::into_response)
                .map_err(|_| {
                    GoogleError::Permanent("unexpected token response from Google".into())
                });
        }
        let err = google_error_code(&res.body);
        Err(match (res.status, err.as_deref()) {
            (400 | 401, Some("invalid_grant" | "unauthorized_client" | "invalid_client")) => {
                GoogleError::Reauth(err.unwrap_or_default())
            }
            (429, _) => GoogleError::RateLimited("token endpoint".into()),
            (s, _) if s >= 500 => GoogleError::Transient(format!("token endpoint returned {s}")),
            (s, e) => {
                GoogleError::Permanent(format!("token endpoint returned {s} {}", e.unwrap_or("")))
            }
        })
    }

    /// Exchanges an authorization code (from the redirect) for tokens.
    pub async fn exchange_code(
        &self,
        code: &str,
        verifier: &str,
    ) -> Result<TokenResponse, GoogleError> {
        self.token_request(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", verifier),
            ("client_id", &self.client_id),
            ("client_secret", self.client_secret.expose()),
            ("redirect_uri", &self.redirect_uri),
        ])
        .await
    }

    /// A fresh access token from a stored refresh token.
    pub async fn access_token(&self, refresh_token: &str) -> Result<Secret<String>, GoogleError> {
        Ok(self
            .token_request(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("client_id", &self.client_id),
                ("client_secret", self.client_secret.expose()),
            ])
            .await?
            .access_token)
    }

    async fn api(
        &self,
        token: &Secret<String>,
        url: &Url,
        body: Option<&Value>,
        max_body: usize,
    ) -> Result<Value, GoogleError> {
        self.pace().await;
        let auth = vec![("authorization", format!("Bearer {}", token.expose()))];
        let res = match body {
            Some(b) => {
                let bytes =
                    serde_json::to_vec(b).map_err(|e| GoogleError::Permanent(e.to_string()))?;
                self.fetcher
                    .post(url, "application/json", bytes, &auth, max_body)
                    .await?
            }
            None => {
                let opts = RequestOptions {
                    accept: Some("application/json"),
                    max_body_bytes: Some(max_body),
                    extra_headers: vec![("authorization", auth[0].1.clone())],
                    ..RequestOptions::default()
                };
                self.fetcher.request(url, &opts).await?
            }
        };
        if res.truncated {
            return Err(GoogleError::Permanent(
                "response from Google exceeded the size limit".into(),
            ));
        }
        let status = res.status;
        if (200..300).contains(&status) {
            return serde_json::from_slice(&res.body)
                .map_err(|_| GoogleError::Permanent("unexpected response from Google".into()));
        }
        let reason = google_api_reason(&res.body);
        Err(match status {
            401 => GoogleError::Reauth(reason),
            403 if reason.contains("rateLimit")
                || reason.contains("quota")
                || reason.contains("Quota") =>
            {
                GoogleError::RateLimited(reason)
            }
            403 => GoogleError::Forbidden(reason),
            429 => GoogleError::RateLimited(reason),
            s if s >= 500 => GoogleError::Transient(format!("{s} {reason}")),
            s => GoogleError::Permanent(format!("{s} {reason}")),
        })
    }

    fn site_url(&self, site: &str, tail: &[&str]) -> Result<Url, GoogleError> {
        let mut u = self.endpoints.webmasters.clone();
        {
            let mut seg = u
                .path_segments_mut()
                .map_err(|_| GoogleError::Permanent("invalid Search Console base URL".into()))?;
            seg.pop_if_empty().push("sites").push(site);
            for t in tail {
                seg.push(t);
            }
        }
        Ok(u)
    }

    /// Search Console properties the account can access.
    pub async fn list_sites(&self, token: &Secret<String>) -> Result<Vec<SiteEntry>, GoogleError> {
        let mut u = self.endpoints.webmasters.clone();
        u.path_segments_mut()
            .map_err(|_| GoogleError::Permanent("invalid Search Console base URL".into()))?
            .pop_if_empty()
            .push("sites");
        let v = self.api(token, &u, None, 1024 * 1024).await?;
        Ok(v.get("siteEntry")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| GoogleError::Permanent("unexpected sites.list response".into()))?
            .unwrap_or_default())
    }

    /// One page of Search Analytics rows.
    pub async fn search_analytics(
        &self,
        token: &Secret<String>,
        site: &str,
        req: &SearchAnalyticsRequest,
    ) -> Result<Vec<SaRow>, GoogleError> {
        let u = self.site_url(site, &["searchAnalytics", "query"])?;
        let mut body = json!({
            "startDate": req.start_date.to_string(),
            "endDate": req.end_date.to_string(),
            "dimensions": req.dimensions,
            "rowLimit": req.row_limit.min(ROW_LIMIT),
            "startRow": req.start_row,
            "dataState": "final",
        });
        if let Some(t) = &req.search_type {
            body["type"] = json!(t);
        }
        let v = self.api(token, &u, Some(&body), 64 * 1024 * 1024).await?;
        Ok(v.get("rows")
            .cloned()
            .map(serde_json::from_value)
            .transpose()
            .map_err(|_| GoogleError::Permanent("unexpected searchAnalytics response".into()))?
            .unwrap_or_default())
    }

    /// All rows for a request, following `startRow` pagination.
    /// Returns the rows and the number of API calls made.
    pub async fn search_analytics_all(
        &self,
        token: &Secret<String>,
        site: &str,
        req: &SearchAnalyticsRequest,
        max_rows: usize,
    ) -> Result<(Vec<SaRow>, u32), GoogleError> {
        let mut out = Vec::new();
        let mut calls = 0;
        let mut r = req.clone();
        loop {
            let page = self.search_analytics(token, site, &r).await?;
            calls += 1;
            let n = page.len();
            out.extend(page);
            if n < r.row_limit.min(ROW_LIMIT) || out.len() >= max_rows {
                break;
            }
            r.start_row += n;
        }
        out.truncate(max_rows);
        Ok((out, calls))
    }

    pub async fn list_sitemaps(
        &self,
        token: &Secret<String>,
        site: &str,
    ) -> Result<Vec<Value>, GoogleError> {
        let u = self.site_url(site, &["sitemaps"])?;
        let v = self.api(token, &u, None, 4 * 1024 * 1024).await?;
        Ok(v.get("sitemap")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }
}

#[derive(Deserialize)]
struct TokenWire {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
}

impl TokenWire {
    fn into_response(self) -> TokenResponse {
        TokenResponse {
            access_token: Secret::new(self.access_token),
            refresh_token: self.refresh_token.map(Secret::new),
            expires_in: self.expires_in,
            scope: self.scope,
        }
    }
}

fn google_error_code(body: &[u8]) -> Option<String> {
    serde_json::from_slice::<Value>(body)
        .ok()?
        .get("error")?
        .as_str()
        .map(str::to_string)
}

/// `error.errors[0].reason` or `error.status`, plus the message, for
/// classification and operator-facing errors (never includes tokens).
fn google_api_reason(body: &[u8]) -> String {
    let Ok(v) = serde_json::from_slice::<Value>(body) else {
        return "no error details".into();
    };
    let e = &v["error"];
    let reason = e["errors"][0]["reason"]
        .as_str()
        .or_else(|| e["status"].as_str())
        .unwrap_or("");
    let msg: String = e["message"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(300)
        .collect();
    format!("{reason}: {msg}")
        .trim_matches([' ', ':'])
        .to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SiteEntry {
    pub site_url: String,
    #[serde(default)]
    pub permission_level: String,
}

#[derive(Debug, Clone)]
pub struct SearchAnalyticsRequest {
    pub start_date: chrono::NaiveDate,
    pub end_date: chrono::NaiveDate,
    /// e.g. `["date", "page", "query"]`.
    pub dimensions: Vec<&'static str>,
    pub row_limit: usize,
    pub start_row: usize,
    /// `web` (default), `image`, `video`, `news`, `discover`, `googleNews`.
    pub search_type: Option<String>,
}

impl SearchAnalyticsRequest {
    pub fn new(
        start: chrono::NaiveDate,
        end: chrono::NaiveDate,
        dimensions: Vec<&'static str>,
    ) -> Self {
        Self {
            start_date: start,
            end_date: end,
            dimensions,
            row_limit: ROW_LIMIT,
            start_row: 0,
            search_type: None,
        }
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq)]
pub struct SaRow {
    #[serde(default)]
    pub keys: Vec<String>,
    pub clicks: f64,
    pub impressions: f64,
    #[serde(default)]
    pub ctr: f64,
    #[serde(default)]
    pub position: f64,
}

/// Does a Search Console property cover this hostname? `sc-domain:` covers
/// the domain and all subdomains; a URL-prefix property covers its host.
pub fn property_covers_host(site_url: &str, host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if let Some(domain) = site_url.strip_prefix("sc-domain:") {
        let d = domain.to_ascii_lowercase();
        return host == d || host.ends_with(&format!(".{d}"));
    }
    Url::parse(site_url)
        .ok()
        .and_then(|u| u.host_str().map(|h| h.to_ascii_lowercase()))
        .is_some_and(|h| h == host || h == format!("www.{host}") || host == format!("www.{h}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_challenge_is_s256_of_verifier() {
        let (v, c) = pkce_pair();
        assert!(v.len() >= 43);
        assert_eq!(c, URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())));
    }

    #[test]
    fn authorization_url_has_pkce_offline_and_state() {
        let u = authorization_url(
            &Endpoints::google(),
            "cid",
            "https://app.test/cb",
            &[SCOPE_SEARCH_CONSOLE],
            "st",
            "ch",
        );
        let parsed = Url::parse(&u).unwrap_or_else(|_| Endpoints::google().authorize);
        let q: std::collections::HashMap<_, _> = parsed.query_pairs().into_owned().collect();
        assert_eq!(
            q.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(q.get("access_type").map(String::as_str), Some("offline"));
        assert_eq!(q.get("state").map(String::as_str), Some("st"));
        assert_eq!(
            q.get("scope").map(String::as_str),
            Some(SCOPE_SEARCH_CONSOLE)
        );
    }

    #[test]
    fn property_coverage() {
        assert!(property_covers_host(
            "sc-domain:example.com",
            "www.example.com"
        ));
        assert!(property_covers_host("sc-domain:example.com", "example.com"));
        assert!(!property_covers_host(
            "sc-domain:example.com",
            "badexample.com"
        ));
        assert!(property_covers_host(
            "https://www.example.com/",
            "example.com"
        ));
        assert!(!property_covers_host(
            "https://shop.example.com/",
            "example.com"
        ));
    }

    #[test]
    fn api_reason_extraction() {
        let b = br#"{"error":{"code":403,"message":"Quota exceeded","errors":[{"reason":"quotaExceeded"}]}}"#;
        assert_eq!(google_api_reason(b), "quotaExceeded: Quota exceeded");
    }
}
