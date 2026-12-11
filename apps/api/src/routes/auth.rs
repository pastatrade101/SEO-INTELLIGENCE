use axum::extract::State;
use axum::http::StatusCode;
use axum::Json;
use chrono::{DateTime, Utc};
use seo_core::{validate, Secret};
use seo_db::audit::Actor;
use serde::{Deserialize, Serialize};
use serde_json::json;
use utoipa::ToSchema;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use crate::error::{ApiError, ApiResult};
use crate::extract::{AuthUser, ClientIp, ReqId};
use crate::routes::audit;
use crate::AppState;

pub fn router() -> OpenApiRouter<AppState> {
    OpenApiRouter::new()
        .routes(routes!(login))
        .routes(routes!(logout))
        .routes(routes!(me))
}

#[derive(Deserialize, ToSchema)]
pub struct LoginRequest {
    pub email: String,
    pub password: String,
}

#[derive(Serialize, ToSchema)]
pub struct LoginResponse {
    /// Bearer token. Send as `Authorization: Bearer <token>`.
    pub token: String,
    pub expires_at: DateTime<Utc>,
    pub user: seo_db::users::User,
}

/// Exchange email and password for a session token.
#[utoipa::path(post, path = "/api/v1/auth/login", tag = "auth", request_body = LoginRequest,
    responses((status = 200, body = LoginResponse), (status = 401), (status = 429)))]
async fn login(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    ReqId(req_id): ReqId,
    Json(req): Json<LoginRequest>,
) -> ApiResult<Json<LoginResponse>> {
    let email = req.email.trim().to_lowercase();
    if !state.login_limiter.check(&format!("ip:{ip}"))
        || !state.login_limiter.check(&format!("email:{email}"))
    {
        return Err(ApiError::TooManyRequests);
    }
    if email.len() > 320 || req.password.len() > seo_security::MAX_PASSWORD_LEN * 4 {
        return Err(ApiError::Unauthorized);
    }
    let password = Secret::new(req.password);
    let creds = seo_db::users::credentials_by_email(&state.pool, &email).await?;
    // Hashing runs on the blocking pool: Argon2 is deliberately expensive.
    let (ok, user_id) = match creds {
        Some(c) => {
            let hash = c.password_hash.clone();
            let pw = password.clone();
            let valid =
                tokio::task::spawn_blocking(move || seo_security::verify_password(&pw, &hash))
                    .await
                    .map_err(ApiError::internal)?;
            (valid && !c.disabled, Some(c.id))
        }
        None => {
            let pw = password.clone();
            tokio::task::spawn_blocking(move || {
                seo_security::verify_password(&pw, seo_security::dummy_password_hash())
            })
            .await
            .map_err(ApiError::internal)?;
            (false, None)
        }
    };
    let Some(user_id) = user_id.filter(|_| ok) else {
        tracing::info!("login rejected");
        return Err(ApiError::Unauthorized);
    };

    let token = seo_security::generate_token("ses");
    let expires_at =
        Utc::now() + chrono::Duration::from_std(state.session_ttl).map_err(ApiError::internal)?;
    let session_id = seo_db::users::create_session(
        &state.pool,
        user_id,
        &seo_security::token_hash(&token),
        expires_at,
    )
    .await?;
    seo_db::users::record_login(&state.pool, user_id).await?;
    let mut conn = state.pool.acquire().await.map_err(ApiError::internal)?;
    audit(
        &mut conn,
        None,
        Actor::User(user_id),
        "auth.login",
        Some("session"),
        Some(session_id),
        json!({}),
        &req_id,
    )
    .await?;
    let user = seo_db::users::get_user(&state.pool, user_id)
        .await?
        .ok_or(ApiError::Unauthorized)?;
    Ok(Json(LoginResponse {
        token,
        expires_at,
        user,
    }))
}

/// Revoke the current session.
#[utoipa::path(post, path = "/api/v1/auth/logout", tag = "auth", security(("session" = [])),
    responses((status = 204), (status = 401)))]
async fn logout(State(state): State<AppState>, user: AuthUser) -> ApiResult<StatusCode> {
    seo_db::users::revoke_session(&state.pool, user.session_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The authenticated user.
#[utoipa::path(get, path = "/api/v1/auth/me", tag = "auth", security(("session" = [])),
    responses((status = 200, body = seo_db::users::User), (status = 401)))]
async fn me(State(state): State<AppState>, user: AuthUser) -> ApiResult<Json<seo_db::users::User>> {
    seo_db::users::get_user(&state.pool, user.user_id)
        .await?
        .map(Json)
        .ok_or(ApiError::Unauthorized)
}

/// Validate a new user's password against policy; shared with the admin route.
pub fn check_password(v: &mut crate::error::Validator, password: &str) {
    if let Err(m) = seo_security::password_policy(password) {
        v.fail("password", m);
    }
}

pub fn normalized_email(v: &mut crate::error::Validator, email: &str) -> Option<String> {
    v.check(validate::email("email", email))
        .map(|e| e.to_lowercase())
}
