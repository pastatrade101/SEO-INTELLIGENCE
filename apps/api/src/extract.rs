//! Request extractors: authenticated users, verified organization access,
//! signed agent requests, request ids and client addresses.

use std::collections::HashMap;
use std::net::SocketAddr;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, FromRef, FromRequest, FromRequestParts, Path, Query, Request};
use axum::http::request::Parts;
use axum::http::HeaderMap;
use chrono::Utc;
use seo_agent_protocol as oap;
use seo_auth::OrgAccess;
use seo_core::PageRequest;
use serde::de::DeserializeOwned;
use serde::Deserialize;
use uuid::Uuid;

use crate::error::ApiError;
use crate::AppState;

/// An authenticated user session (`Authorization: Bearer ses_...`).
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub user_id: Uuid,
    pub session_id: Uuid,
    pub is_platform_admin: bool,
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(axum::http::header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
        .map(str::trim)
        .filter(|t| t.starts_with("ses_") && t.len() <= 128)
}

impl<S> FromRequestParts<S> for AuthUser
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        if let Some(u) = parts.extensions.get::<AuthUser>() {
            return Ok(u.clone());
        }
        let state = AppState::from_ref(state);
        let token = bearer(&parts.headers).ok_or(ApiError::Unauthorized)?;
        let hash = seo_security::token_hash(token);
        let idle = state.session_idle_timeout.as_secs() as i64;
        let s = seo_db::users::session_user(&state.pool, &hash, idle)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let user = AuthUser {
            user_id: s.user_id,
            session_id: s.session_id,
            is_platform_admin: s.is_platform_admin,
        };
        parts.extensions.insert(user.clone());
        Ok(user)
    }
}

/// Verified access to the organization named by the `{org_id}` path segment.
/// Non-members receive 404 (not 403) so organization ids cannot be probed.
pub struct Org(pub OrgAccess);

impl<S> FromRequestParts<S> for Org
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let user = AuthUser::from_request_parts(parts, state).await?;
        let Path(params) = Path::<HashMap<String, String>>::from_request_parts(parts, state)
            .await
            .map_err(|_| ApiError::NotFound)?;
        let org_id: Uuid = params
            .get("org_id")
            .and_then(|s| s.parse().ok())
            .ok_or(ApiError::NotFound)?;
        let state = AppState::from_ref(state);
        if let Some(g) = seo_db::orgs::membership_grant(&state.pool, user.user_id, org_id).await? {
            return Ok(Org(OrgAccess::from_membership(
                org_id,
                user.user_id,
                g.role_key,
                g.rank,
                &g.permissions,
            )));
        }
        if user.is_platform_admin
            && seo_db::orgs::get_organization(&state.pool, org_id)
                .await?
                .is_some()
        {
            return Ok(Org(OrgAccess::platform_admin(org_id, user.user_id)));
        }
        Err(ApiError::NotFound)
    }
}

/// The request id set by the request-id middleware, for audit records.
pub struct ReqId(pub Option<String>);

impl<S: Send + Sync> FromRequestParts<S> for ReqId {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self, Self::Rejection> {
        Ok(ReqId(
            parts
                .headers
                .get("x-request-id")
                .and_then(|v| v.to_str().ok())
                .map(|s| s.chars().take(64).collect()),
        ))
    }
}

/// Client address for rate limiting. `X-Forwarded-For` is only used when the
/// deployment declares a trusted reverse proxy; the last entry is the one the
/// proxy itself appended.
pub struct ClientIp(pub String);

impl<S> FromRequestParts<S> for ClientIp
where
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        let state = AppState::from_ref(state);
        if state.trust_forwarded_for {
            if let Some(ip) = parts
                .headers
                .get("x-forwarded-for")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.rsplit(',').next())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
            {
                return Ok(ClientIp(ip));
            }
        }
        let ip = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|c| c.0.ip().to_string())
            .unwrap_or_else(|| "unknown".into());
        Ok(ClientIp(ip))
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
pub struct PageQuery {
    /// Page size, 1-200 (default 50).
    pub limit: Option<u32>,
    /// Opaque cursor from a previous page's `next_cursor`.
    pub cursor: Option<String>,
}

impl PageQuery {
    pub fn page(&self) -> Result<PageRequest, ApiError> {
        PageRequest::new(self.limit, self.cursor.as_deref())
            .ok_or_else(|| ApiError::BadRequest("invalid cursor".into()))
    }
}

pub type PageParams = Query<PageQuery>;

// ------------------------------------------------------------- agent auth

/// A verified agent identity.
#[derive(Debug, Clone)]
pub struct AgentPrincipal {
    pub agent_id: Uuid,
    pub org_id: Uuid,
    pub website_id: Uuid,
    pub project_id: Uuid,
    pub credential_id: Uuid,
    pub key_id: String,
}

/// A request body from a verified agent: signature, timestamp window, nonce
/// replay protection, credential status and agent status are all checked
/// before the body is parsed. Every failure returns the same 401.
pub struct SignedAgent<T> {
    pub agent: AgentPrincipal,
    pub body: T,
}

fn header<'a>(h: &'a HeaderMap, name: &str) -> Option<&'a str> {
    h.get(name)?.to_str().ok()
}

impl<T, S> FromRequest<S> for SignedAgent<T>
where
    T: DeserializeOwned,
    AppState: FromRef<S>,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        let app = AppState::from_ref(state);
        let (parts, body) = req.into_parts();
        let key_id = header(&parts.headers, "authorization")
            .and_then(oap::parse_authorization)
            .ok_or(ApiError::Unauthorized)?
            .to_string();
        if !app.agent_limiter.check(&key_id) {
            return Err(ApiError::TooManyRequests);
        }
        let ts: i64 = header(&parts.headers, oap::HEADER_TIMESTAMP)
            .and_then(|v| v.parse().ok())
            .ok_or(ApiError::Unauthorized)?;
        let nonce = header(&parts.headers, oap::HEADER_NONCE)
            .filter(|n| oap::valid_nonce(n))
            .ok_or(ApiError::Unauthorized)?
            .to_string();
        let signature = header(&parts.headers, oap::HEADER_SIGNATURE)
            .ok_or(ApiError::Unauthorized)?
            .to_string();
        if (Utc::now().timestamp() - ts).abs() > oap::MAX_CLOCK_SKEW_SECS {
            return Err(ApiError::Unauthorized);
        }
        let bytes = Bytes::from_request(Request::from_parts(parts.clone(), body), state)
            .await
            .map_err(|_| ApiError::BadRequest("request body too large or unreadable".into()))?;

        let cred = seo_db::agents::active_credential(&app.pool, &key_id)
            .await?
            .ok_or(ApiError::Unauthorized)?;
        let key = app.keys.get(&cred.encryption_key_id).ok_or_else(|| {
            ApiError::internal(anyhow::anyhow!(
                "encryption key {} not configured",
                cred.encryption_key_id
            ))
        })?;
        let secret = seo_security::decrypt(
            key.key.expose(),
            &cred.secret_ciphertext,
            cred.key_id.as_bytes(),
        )
        .map_err(|_| ApiError::internal(anyhow::anyhow!("credential decryption failed")))?;
        let path = parts
            .uri
            .path_and_query()
            .map(|p| p.as_str())
            .unwrap_or("/");
        let canonical = oap::canonical_request(parts.method.as_str(), path, ts, &nonce, &bytes);
        if !seo_security::verify_hmac_sha256_hex(&secret, canonical.as_bytes(), &signature) {
            return Err(ApiError::Unauthorized);
        }
        // Record the nonce only after the signature verified, so unauthenticated
        // callers cannot fill the nonce table.
        if !seo_db::agents::record_nonce(&app.pool, &key_id, &nonce).await? {
            return Err(ApiError::Unauthorized);
        }
        let mut tx = seo_db::TenantTx::begin(&app.pool, cred.organization_id).await?;
        let ident = seo_db::agents::agent_identity(&mut tx, cred.agent_id)
            .await?
            .filter(|a| a.status == "active")
            .ok_or(ApiError::Unauthorized)?;
        tx.commit().await?;

        let body: T = serde_json::from_slice(&bytes)
            .map_err(|e| ApiError::BadRequest(format!("invalid JSON body: {e}")))?;
        Ok(SignedAgent {
            agent: AgentPrincipal {
                agent_id: ident.id,
                org_id: cred.organization_id,
                website_id: ident.website_id,
                project_id: ident.project_id,
                credential_id: cred.id,
                key_id,
            },
            body,
        })
    }
}
