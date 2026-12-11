//! Shared integration-test harness: a real router over a throwaway database.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::Router;
use http_body_util::BodyExt;
use seo_api::{build_router, AppState, HttpSettings};
use seo_auth::ratelimit::RateLimiter;
use seo_config::{KeyRing, MasterKey};
use seo_core::Secret;
use seo_test_support::TestDb;
use serde_json::{json, Value};
use tower::ServiceExt;
use uuid::Uuid;

pub const PASSWORD: &str = "correct horse battery staple";

pub fn test_keys() -> KeyRing {
    KeyRing {
        current: MasterKey {
            id: "k1".into(),
            key: Secret::new([42u8; 32]),
        },
        retired: vec![],
    }
}

/// Worker dependencies for tests: outbound requests resolve only through
/// `resolver` (nothing reaches the internet) and loopback is allow-listed so
/// local fixture servers can be crawled; DNS answers come from `dns`.
/// Guarded fetcher that may reach loopback fixtures named by `resolver`.
pub fn test_fetcher(resolver: seo_fetch::StaticResolver) -> seo_fetch::Fetcher {
    seo_fetch::Fetcher::new(
        seo_fetch::FetchConfig {
            ip_policy: seo_fetch::IpPolicy {
                allowed_private: vec!["127.0.0.0/8".parse().unwrap()],
            },
            allowed_ports: None,
            ..seo_fetch::FetchConfig::default()
        },
        Arc::new(resolver),
    )
    .unwrap()
}

pub fn worker_deps_with(
    resolver: seo_fetch::StaticResolver,
    dns: Arc<seo_monitoring::StaticDns>,
) -> Arc<seo_worker::Deps> {
    Arc::new(seo_worker::Deps::from_parts(
        test_fetcher(resolver),
        dns,
        test_keys(),
        None,
    ))
}

pub fn worker_deps() -> Arc<seo_worker::Deps> {
    worker_deps_with(seo_fetch::StaticResolver::new(), Arc::default())
}

pub struct TestApp {
    pub db: TestDb,
    pub router: Router,
    pub admin_token: String,
    pub admin_id: Uuid,
}

pub struct Limits {
    pub login_per_minute: u32,
    pub agent_per_minute: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            login_per_minute: 10_000,
            agent_per_minute: 10_000,
        }
    }
}

pub fn router_for(db: &TestDb, limits: Limits) -> Router {
    router_with(db, limits, None)
}

pub fn router_with(db: &TestDb, limits: Limits, google: Option<seo_api::GoogleSettings>) -> Router {
    let state = AppState {
        pool: db.app.clone(),
        keys: Arc::new(test_keys()),
        session_ttl: Duration::from_secs(3600),
        session_idle_timeout: Duration::from_secs(1800),
        login_limiter: Arc::new(RateLimiter::new(limits.login_per_minute)),
        agent_limiter: Arc::new(RateLimiter::new(limits.agent_per_minute)),
        trust_forwarded_for: false,
        metrics: None,
        email_enabled: false,
        google: google.map(Arc::new),
    };
    build_router(
        state,
        &HttpSettings {
            body_limit: 64 * 1024,
            timeout: Duration::from_secs(30),
            max_concurrency: 64,
            cors_origins: vec![],
        },
    )
}

/// Hash once per test binary; Argon2 is slow by design.
pub fn password_hash() -> String {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| seo_security::hash_password(&Secret::new(PASSWORD.to_string())).unwrap())
        .clone()
}

/// Insert a user directly (setup only; the API path is tested separately).
pub async fn insert_user(db: &TestDb, email: &str, platform_admin: bool) -> Uuid {
    let mut conn = db.owner.acquire().await.unwrap();
    seo_db::users::create_user(&mut conn, email, email, &password_hash(), platform_admin)
        .await
        .unwrap()
        .id
}

impl TestApp {
    pub async fn new() -> Self {
        Self::with_limits(Limits::default()).await
    }

    pub async fn with_limits(limits: Limits) -> Self {
        Self::build(limits, None).await
    }

    pub async fn with_google(google: seo_api::GoogleSettings) -> Self {
        Self::build(Limits::default(), Some(google)).await
    }

    async fn build(limits: Limits, google: Option<seo_api::GoogleSettings>) -> Self {
        let db = TestDb::new().await;
        let router = router_with(&db, limits, google);
        let admin_id = insert_user(&db, "admin@example.com", true).await;
        let mut app = TestApp {
            db,
            router,
            admin_token: String::new(),
            admin_id,
        };
        app.admin_token = app.login("admin@example.com").await;
        app
    }

    pub async fn login(&self, email: &str) -> String {
        let (status, body) = self
            .call(
                "POST",
                "/api/v1/auth/login",
                None,
                Some(json!({ "email": email, "password": PASSWORD })),
            )
            .await;
        assert_eq!(status, StatusCode::OK, "login failed: {body}");
        body["token"].as_str().unwrap().to_string()
    }

    pub async fn call(
        &self,
        method: &str,
        uri: &str,
        token: Option<&str>,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        if let Some(t) = token {
            req = req.header("authorization", format!("Bearer {t}"));
        }
        let req = match body {
            Some(b) => req
                .header("content-type", "application/json")
                .body(Body::from(b.to_string()))
                .unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        self.send(req).await
    }

    pub async fn send(&self, req: Request<Body>) -> (StatusCode, Value) {
        let res = self.router.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into()))
        };
        (status, value)
    }

    /// As admin: create an organization.
    pub async fn org(&self, slug: &str) -> Uuid {
        let (s, b) = self
            .call(
                "POST",
                "/api/v1/orgs",
                Some(&self.admin_token),
                Some(json!({ "name": slug, "slug": slug })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{b}");
        b["id"].as_str().unwrap().parse().unwrap()
    }

    /// As `token`: create workspace + project + website in `org`; returns (project, website).
    pub async fn site(&self, token: &str, org: Uuid, domain: &str) -> (Uuid, Uuid) {
        let (s, ws) = self
            .call(
                "POST",
                &format!("/api/v1/orgs/{org}/workspaces"),
                Some(token),
                Some(json!({ "name": format!("ws-{domain}") })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{ws}");
        let (s, p) = self
            .call(
                "POST",
                &format!("/api/v1/orgs/{org}/projects"),
                Some(token),
                Some(json!({ "workspace_id": ws["id"], "name": format!("p-{domain}") })),
            )
            .await;
        assert_eq!(s, StatusCode::CREATED, "{p}");
        let (s, w) = self
            .call("POST", &format!("/api/v1/orgs/{org}/websites"), Some(token),
                Some(json!({ "project_id": p["id"], "name": domain, "primary_domain": domain, "industry": "tourism" })))
            .await;
        assert_eq!(s, StatusCode::CREATED, "{w}");
        (
            p["id"].as_str().unwrap().parse().unwrap(),
            w["id"].as_str().unwrap().parse().unwrap(),
        )
    }

    /// Create a user and add them to `org` with `role`; returns their session token.
    pub async fn member(&self, org: Uuid, email: &str, role: &str) -> String {
        insert_user(&self.db, email, false).await;
        let (s, b) = self
            .call(
                "PUT",
                &format!("/api/v1/orgs/{org}/members"),
                Some(&self.admin_token),
                Some(json!({ "email": email, "role": role })),
            )
            .await;
        assert_eq!(s, StatusCode::NO_CONTENT, "{b}");
        self.login(email).await
    }
}

// ------------------------------------------------------------- agent client

pub struct AgentClient {
    pub key_id: String,
    pub secret: String,
    pub agent_id: Uuid,
}

pub fn nonce() -> String {
    Uuid::new_v4().simple().to_string()
}

impl AgentClient {
    pub fn signed_request(
        &self,
        method: &str,
        path: &str,
        body: &Value,
        ts: i64,
        nonce: &str,
    ) -> Request<Body> {
        let bytes = body.to_string();
        let canonical =
            seo_agent_protocol::canonical_request(method, path, ts, nonce, bytes.as_bytes());
        let sig = seo_security::hmac_sha256_hex(self.secret.as_bytes(), canonical.as_bytes());
        Request::builder()
            .method(method)
            .uri(path)
            .header(
                "authorization",
                format!("OAP-HMAC-SHA256 KeyId={}", self.key_id),
            )
            .header("x-oap-timestamp", ts.to_string())
            .header("x-oap-nonce", nonce)
            .header("x-oap-signature", sig)
            .header("content-type", "application/json")
            .body(Body::from(bytes))
            .unwrap()
    }

    pub fn request(&self, path: &str, body: &Value) -> Request<Body> {
        self.signed_request("POST", path, body, chrono::Utc::now().timestamp(), &nonce())
    }
}

/// Create an enrollment token for `website` and enroll an agent with it.
pub async fn enroll_agent(app: &TestApp, org: Uuid, website: Uuid) -> AgentClient {
    let (s, t) = app
        .call(
            "POST",
            &format!("/api/v1/orgs/{org}/agents/enrollment-tokens"),
            Some(&app.admin_token),
            Some(json!({ "website_id": website, "name": "pilot agent" })),
        )
        .await;
    assert_eq!(s, StatusCode::CREATED, "{t}");
    let (s, e) = app
        .call("POST", "/api/v1/agents/enroll", None,
            Some(json!({ "enrollment_token": t["enrollment_token"], "agent_name": "site-agent", "agent_version": "1.4.2", "protocol_version": "1", "runtime": "node-22" })))
        .await;
    assert_eq!(s, StatusCode::OK, "{e}");
    AgentClient {
        key_id: e["key_id"].as_str().unwrap().into(),
        secret: e["secret"].as_str().unwrap().into(),
        agent_id: e["agent_id"].as_str().unwrap().parse().unwrap(),
    }
}
