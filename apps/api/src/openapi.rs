//! OpenAPI document assembled from handler annotations (utoipa-axum), so the
//! spec and the routes cannot drift apart.

use utoipa::openapi::security::{ApiKey, ApiKeyValue, HttpAuthScheme, HttpBuilder, SecurityScheme};
use utoipa::{Modify, OpenApi};
use utoipa_axum::router::OpenApiRouter;

use crate::routes;
use crate::AppState;

#[derive(OpenApi)]
#[openapi(
    info(
        title = "SEO Intelligence Platform API",
        version = "1.0.0",
        description = "Administration API and Operations Agent Protocol v1. \
                       Agent endpoints require OAP HMAC signatures; see docs/agent-protocol.md."
    ),
    modifiers(&SecurityAddon),
    tags(
        (name = "auth", description = "Sessions"),
        (name = "organizations", description = "Organizations and members"),
        (name = "projects", description = "Workspaces, clients and projects"),
        (name = "websites", description = "Websites, domains and environments"),
        (name = "agents", description = "Connected agent administration"),
        (name = "agent-protocol", description = "Operations Agent Protocol v1 (called by agents)"),
        (name = "crawls", description = "Crawls, pages and snapshots"),
        (name = "findings", description = "Findings, action plan, website report and link suggestions"),
        (name = "monitoring", description = "Monitors, incidents, notification channels and maintenance windows"),
        (name = "search", description = "Google Search Console connection, performance and search opportunities"),
        (name = "jobs", description = "Background jobs"),
        (name = "audit", description = "Audit log"),
        (name = "admin", description = "Platform administration"),
    )
)]
pub struct ApiDoc;

struct SecurityAddon;

impl Modify for SecurityAddon {
    fn modify(&self, openapi: &mut utoipa::openapi::OpenApi) {
        let components = openapi.components.get_or_insert_with(Default::default);
        components.add_security_scheme(
            "session",
            SecurityScheme::Http(HttpBuilder::new().scheme(HttpAuthScheme::Bearer).build()),
        );
        components.add_security_scheme(
            "oap",
            SecurityScheme::ApiKey(ApiKey::Header(ApiKeyValue::with_description(
                "Authorization",
                "OAP-HMAC-SHA256 KeyId=<key_id>, plus X-OAP-Timestamp, X-OAP-Nonce and X-OAP-Signature headers",
            ))),
        );
    }
}

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::with_openapi(ApiDoc::openapi())
        .merge(routes::auth::router())
        .merge(routes::orgs::router())
        .merge(routes::hierarchy::router())
        .merge(routes::agents::router())
        .merge(routes::agent_protocol::router())
        .merge(routes::crawls::router())
        .merge(routes::findings::router())
        .merge(routes::monitoring::router())
        .merge(routes::search::router())
        .merge(routes::jobs::router())
        .merge(routes::audit::router())
}
