//! TEST FIXTURE: a local stand-in for Google's OAuth token endpoint and the
//! Search Console API. It serves synthetic data that tests define; it is
//! never used outside tests and its numbers are not real search data.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use chrono::NaiveDate;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use url::Url;

use crate::Endpoints;

/// One synthetic fact: metrics for a (date, page, query, country, device).
#[derive(Debug, Clone)]
pub struct Fact {
    pub date: NaiveDate,
    pub page: String,
    pub query: String,
    pub country: String,
    pub device: String,
    pub appearance: Option<String>,
    pub clicks: f64,
    pub impressions: f64,
    pub position: f64,
}

#[derive(Default)]
pub struct MockState {
    /// code -> PKCE challenge expected for it.
    codes: HashMap<String, String>,
    refresh_tokens: HashSet<String>,
    access_tokens: HashSet<String>,
    sites: Vec<(String, String)>,
    facts: HashMap<String, Vec<Fact>>,
    sitemaps: HashMap<String, Value>,
    /// Number of upcoming Search Analytics calls to answer with 429.
    throttle_next: u32,
    pub search_calls: u32,
    pub token_calls: u32,
    /// Query bodies received (for assertions on date ranges).
    pub queries: Vec<Value>,
    next_token: u32,
}

#[derive(Clone)]
pub struct MockGoogle {
    pub addr: SocketAddr,
    pub host: String,
    state: Arc<Mutex<MockState>>,
}

impl MockGoogle {
    /// Starts the fixture on 127.0.0.1. `host` is the name the guarded
    /// fetcher must resolve to 127.0.0.1 (via a static resolver).
    pub async fn start(host: &str) -> std::io::Result<Self> {
        let state = Arc::new(Mutex::new(MockState::default()));
        let app = Router::new()
            .route("/token", post(token))
            .route("/webmasters/v3/sites", get(sites))
            .route(
                "/webmasters/v3/sites/{site}/searchAnalytics/query",
                post(query),
            )
            .route("/webmasters/v3/sites/{site}/sitemaps", get(sitemaps))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let addr = listener.local_addr()?;
        tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Self {
            addr,
            host: host.to_string(),
            state,
        })
    }

    pub fn endpoints(&self) -> Endpoints {
        let base = format!("http://{}:{}", self.host, self.addr.port());
        #[allow(clippy::expect_used, reason = "test fixture")]
        Endpoints {
            authorize: Url::parse(&format!("{base}/authorize")).expect("url"),
            token: Url::parse(&format!("{base}/token")).expect("url"),
            webmasters: Url::parse(&format!("{base}/webmasters/v3/")).expect("url"),
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut MockState) -> R) -> R {
        #[allow(clippy::expect_used, reason = "test fixture")]
        let mut s = self.state.lock().expect("mock state");
        f(&mut s)
    }

    /// Accept `code` once, for the PKCE `challenge` from the auth URL.
    pub fn expect_code(&self, code: &str, challenge: &str) {
        self.with(|s| {
            s.codes.insert(code.into(), challenge.into());
        });
    }
    pub fn add_site(&self, site_url: &str, permission: &str) {
        self.with(|s| s.sites.push((site_url.into(), permission.into())));
    }
    pub fn set_facts(&self, site_url: &str, facts: Vec<Fact>) {
        self.with(|s| {
            s.facts.insert(site_url.into(), facts);
        });
    }
    pub fn set_sitemaps(&self, site_url: &str, v: Value) {
        self.with(|s| {
            s.sitemaps.insert(site_url.into(), v);
        });
    }
    pub fn throttle_next(&self, n: u32) {
        self.with(|s| s.throttle_next = n);
    }
    /// Simulates the user revoking access in their Google account.
    pub fn revoke_all(&self) {
        self.with(|s| {
            s.refresh_tokens.clear();
            s.access_tokens.clear();
        });
    }
    pub fn search_calls(&self) -> u32 {
        self.with(|s| s.search_calls)
    }
    pub fn token_calls(&self) -> u32 {
        self.with(|s| s.token_calls)
    }
    pub fn queries(&self) -> Vec<Value> {
        self.with(|s| s.queries.clone())
    }
}

type Shared = Arc<Mutex<MockState>>;

fn lock(s: &Shared) -> std::sync::MutexGuard<'_, MockState> {
    s.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn err(status: StatusCode, body: Value) -> Response {
    (status, Json(body)).into_response()
}

async fn token(State(st): State<Shared>, body: String) -> Response {
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect();
    let mut s = lock(&st);
    s.token_calls += 1;
    if form.get("client_id").is_none_or(String::is_empty)
        || form.get("client_secret").is_none_or(String::is_empty)
    {
        return err(StatusCode::UNAUTHORIZED, json!({"error": "invalid_client"}));
    }
    let grant = form.get("grant_type").map(String::as_str);
    let ok = match grant {
        Some("authorization_code") => {
            let code = form.get("code").cloned().unwrap_or_default();
            let verifier = form.get("code_verifier").cloned().unwrap_or_default();
            s.codes
                .remove(&code)
                .is_some_and(|ch| URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes())) == ch)
        }
        Some("refresh_token") => form
            .get("refresh_token")
            .is_some_and(|r| s.refresh_tokens.contains(r)),
        _ => {
            return err(
                StatusCode::BAD_REQUEST,
                json!({"error": "unsupported_grant_type"}),
            )
        }
    };
    if !ok {
        return err(StatusCode::BAD_REQUEST, json!({"error": "invalid_grant"}));
    }
    s.next_token += 1;
    let at = format!("mock-access-{}", s.next_token);
    s.access_tokens.insert(at.clone());
    let mut out = json!({"access_token": at, "expires_in": 3599, "token_type": "Bearer",
        "scope": crate::SCOPE_SEARCH_CONSOLE});
    if grant == Some("authorization_code") {
        let rt = format!("mock-refresh-{}", s.next_token);
        s.refresh_tokens.insert(rt.clone());
        out["refresh_token"] = json!(rt);
    }
    Json(out).into_response()
}

fn authorized(s: &MockState, h: &HeaderMap) -> bool {
    h.get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .is_some_and(|t| s.access_tokens.contains(t))
}

fn unauthorized() -> Response {
    err(
        StatusCode::UNAUTHORIZED,
        json!({"error": {"code": 401, "status": "UNAUTHENTICATED",
        "message": "Request had invalid authentication credentials."}}),
    )
}

async fn sites(State(st): State<Shared>, h: HeaderMap) -> Response {
    let s = lock(&st);
    if !authorized(&s, &h) {
        return unauthorized();
    }
    let entries: Vec<Value> = s
        .sites
        .iter()
        .map(|(u, p)| json!({"siteUrl": u, "permissionLevel": p}))
        .collect();
    Json(json!({ "siteEntry": entries })).into_response()
}

async fn sitemaps(State(st): State<Shared>, h: HeaderMap, Path(site): Path<String>) -> Response {
    let s = lock(&st);
    if !authorized(&s, &h) {
        return unauthorized();
    }
    Json(s.sitemaps.get(&site).cloned().unwrap_or_else(|| json!({}))).into_response()
}

async fn query(
    State(st): State<Shared>,
    h: HeaderMap,
    Path(site): Path<String>,
    Json(b): Json<Value>,
) -> Response {
    let mut s = lock(&st);
    if !authorized(&s, &h) {
        return unauthorized();
    }
    s.search_calls += 1;
    s.queries.push(b.clone());
    if s.throttle_next > 0 {
        s.throttle_next -= 1;
        return err(
            StatusCode::TOO_MANY_REQUESTS,
            json!({"error": {"code": 429,
            "message": "Quota exceeded", "errors": [{"reason": "rateLimitExceeded"}]}}),
        );
    }
    if !s.sites.iter().any(|(u, _)| *u == site) {
        return err(
            StatusCode::FORBIDDEN,
            json!({"error": {"code": 403,
            "message": "User does not have sufficient permission for site", "errors": [{"reason": "forbidden"}]}}),
        );
    }
    let parse = |k: &str| {
        b[k].as_str()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok())
    };
    let (Some(start), Some(end)) = (parse("startDate"), parse("endDate")) else {
        return err(
            StatusCode::BAD_REQUEST,
            json!({"error": {"code": 400, "message": "bad dates"}}),
        );
    };
    let dims: Vec<String> = b["dimensions"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let row_limit = b["rowLimit"].as_u64().unwrap_or(1000) as usize;
    let start_row = b["startRow"].as_u64().unwrap_or(0) as usize;

    // key -> (clicks, impressions, position*impressions)
    let mut agg: BTreeMap<Vec<String>, (f64, f64, f64)> = BTreeMap::new();
    for f in s.facts.get(&site).into_iter().flatten() {
        if f.date < start || f.date > end {
            continue;
        }
        let mut key = Vec::new();
        let mut skip = false;
        for d in &dims {
            key.push(match d.as_str() {
                "date" => f.date.to_string(),
                "page" => f.page.clone(),
                "query" => f.query.clone(),
                "country" => f.country.clone(),
                "device" => f.device.clone(),
                "searchAppearance" => match &f.appearance {
                    Some(a) => a.clone(),
                    None => {
                        skip = true;
                        String::new()
                    }
                },
                _ => {
                    return err(
                        StatusCode::BAD_REQUEST,
                        json!({"error": {"code": 400, "message": "bad dimension"}}),
                    )
                }
            });
        }
        if skip {
            continue;
        }
        let e = agg.entry(key).or_default();
        e.0 += f.clicks;
        e.1 += f.impressions;
        e.2 += f.position * f.impressions;
    }
    let rows: Vec<Value> = agg
        .into_iter()
        .skip(start_row)
        .take(row_limit)
        .map(|(k, (c, i, p))| {
            json!({"keys": k, "clicks": c, "impressions": i,
                "ctr": if i > 0.0 { c / i } else { 0.0 },
                "position": if i > 0.0 { p / i } else { 0.0 }})
        })
        .collect();
    if rows.is_empty() {
        return Json(json!({"responseAggregationType": "byPage"})).into_response();
    }
    Json(json!({"rows": rows, "responseAggregationType": "byPage"})).into_response()
}
