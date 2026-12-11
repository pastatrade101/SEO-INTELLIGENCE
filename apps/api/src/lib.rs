//! HTTP API: administration endpoints, the Operations Agent Protocol, health
//! and metrics. `build_router` is used by both `main` and the integration tests.

pub mod error;
pub mod extract;
pub mod openapi;
pub mod routes;

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{DefaultBodyLimit, MatchedPath, Request};
use axum::http::{header, HeaderName, HeaderValue, Method};
use axum::middleware::Next;
use axum::response::Response;
use axum::Router;
use metrics_exporter_prometheus::PrometheusHandle;
use seo_auth::ratelimit::RateLimiter;
use seo_config::{ApiConfig, KeyRing};
use sqlx::PgPool;
use tower::limit::GlobalConcurrencyLimitLayer;
use tower::ServiceBuilder;
use tower_http::cors::{AllowOrigin, CorsLayer};
use tower_http::request_id::{MakeRequestUuid, PropagateRequestIdLayer, SetRequestIdLayer};
use tower_http::sensitive_headers::SetSensitiveRequestHeadersLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;
use tower_http::trace::TraceLayer;

#[derive(Clone)]
pub struct AppState {
    pub pool: PgPool,
    pub keys: Arc<KeyRing>,
    pub session_ttl: Duration,
    pub session_idle_timeout: Duration,
    pub login_limiter: Arc<RateLimiter>,
    pub agent_limiter: Arc<RateLimiter>,
    pub trust_forwarded_for: bool,
    pub metrics: Option<PrometheusHandle>,
    /// SMTP is configured on the worker, so email channels can deliver.
    pub email_enabled: bool,
    /// Google OAuth client settings, when the integration is configured.
    pub google: Option<Arc<GoogleSettings>>,
}

/// What the API needs to start a Google authorization (it never calls
/// Google itself; the worker exchanges the code).
#[derive(Debug, Clone)]
pub struct GoogleSettings {
    pub client_id: String,
    pub redirect_uri: String,
    pub endpoints: seo_google::Endpoints,
}

#[derive(Debug, Clone)]
pub struct HttpSettings {
    pub body_limit: usize,
    pub timeout: Duration,
    pub max_concurrency: usize,
    pub cors_origins: Vec<String>,
}

impl AppState {
    pub fn from_config(pool: PgPool, cfg: &ApiConfig, metrics: Option<PrometheusHandle>) -> Self {
        Self {
            pool,
            keys: Arc::new(cfg.keys.clone()),
            session_ttl: cfg.session_ttl,
            session_idle_timeout: cfg.session_idle_timeout,
            login_limiter: Arc::new(RateLimiter::new(cfg.login_rate_per_minute)),
            agent_limiter: Arc::new(RateLimiter::new(cfg.agent_rate_per_minute)),
            trust_forwarded_for: cfg.trust_forwarded_for,
            metrics,
            email_enabled: cfg.email_enabled,
            google: cfg.google.as_ref().map(|g| {
                Arc::new(GoogleSettings {
                    client_id: g.client_id.clone(),
                    redirect_uri: g.redirect_uri.clone(),
                    endpoints: seo_google::Endpoints::google(),
                })
            }),
        }
    }
}

impl HttpSettings {
    pub fn from_config(cfg: &ApiConfig) -> Self {
        Self {
            body_limit: cfg.request_body_limit_bytes,
            timeout: cfg.request_timeout,
            max_concurrency: cfg.max_concurrent_requests,
            cors_origins: cfg.cors_allowed_origins.clone(),
        }
    }
}

async fn record_metrics(req: Request, next: Next) -> Response {
    let start = Instant::now();
    let route = req
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "unmatched".into());
    let method = req.method().to_string();
    let res = next.run(req).await;
    let status = res.status().as_u16().to_string();
    let labels = [("method", method), ("route", route), ("status", status)];
    metrics::counter!("http_requests_total", &labels).increment(1);
    metrics::histogram!("http_request_duration_seconds", &labels)
        .record(start.elapsed().as_secs_f64());
    res
}

pub fn build_router(state: AppState, http: &HttpSettings) -> Router {
    let (api, openapi) = openapi::router().split_for_parts();
    let openapi = Arc::new(openapi);

    let cors = if http.cors_origins.is_empty() {
        None
    } else {
        let origins: Vec<HeaderValue> = http
            .cors_origins
            .iter()
            .filter_map(|o| o.parse().ok())
            .collect();
        Some(
            CorsLayer::new()
                .allow_origin(AllowOrigin::list(origins))
                .allow_methods([
                    Method::GET,
                    Method::POST,
                    Method::PATCH,
                    Method::PUT,
                    Method::DELETE,
                ])
                .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE])
                .max_age(Duration::from_secs(600)),
        )
    };

    let x_request_id = HeaderName::from_static("x-request-id");
    let middleware = ServiceBuilder::new()
        .layer(SetSensitiveRequestHeadersLayer::new([
            header::AUTHORIZATION,
            header::COOKIE,
            HeaderName::from_static("x-oap-signature"),
        ]))
        .layer(SetRequestIdLayer::new(x_request_id.clone(), MakeRequestUuid))
        .layer(
            TraceLayer::new_for_http().make_span_with(|req: &Request| {
                let id = req
                    .headers()
                    .get("x-request-id")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("");
                tracing::info_span!("http", method = %req.method(), path = %req.uri().path(), request_id = %id)
            }),
        )
        .layer(PropagateRequestIdLayer::new(x_request_id))
        .layer(SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        .layer(SetResponseHeaderLayer::overriding(
            header::CACHE_CONTROL,
            HeaderValue::from_static("no-store"),
        ))
        .layer(TimeoutLayer::with_status_code(axum::http::StatusCode::REQUEST_TIMEOUT, http.timeout))
        .layer(GlobalConcurrencyLimitLayer::new(http.max_concurrency));

    let mut router = api
        .merge(routes::health::router())
        .route(
            "/api/v1/openapi.json",
            axum::routing::get(move || {
                let doc = openapi.clone();
                async move { axum::Json(doc.as_ref().clone()) }
            }),
        )
        .layer(axum::middleware::from_fn(record_metrics))
        .layer(DefaultBodyLimit::max(http.body_limit))
        .with_state(state);
    if let Some(cors) = cors {
        router = router.layer(cors);
    }
    router.layer(middleware)
}
