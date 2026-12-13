//! Uniform JSON error responses. Internal details are logged, never returned.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::Json;
use seo_core::validate::ValidationError;
use seo_db::DbError;
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    pub error: ErrorDetail,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorDetail {
    /// Stable machine-readable code, e.g. `validation_failed`, `not_found`.
    pub code: &'static str,
    pub message: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fields: Vec<FieldError>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct FieldError {
    pub field: String,
    pub message: String,
}

#[derive(Debug)]
pub enum ApiError {
    Validation(Vec<FieldError>),
    BadRequest(String),
    Unauthorized,
    Forbidden(String),
    NotFound,
    Conflict(String),
    /// Well-formed, but cannot be carried out in the resource's current
    /// configuration (422).
    Unprocessable(String),
    TooManyRequests,
    UpgradeRequired(String),
    Internal(anyhow::Error),
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn internal(e: impl Into<anyhow::Error>) -> Self {
        ApiError::Internal(e.into())
    }
}

impl From<ValidationError> for ApiError {
    fn from(e: ValidationError) -> Self {
        ApiError::Validation(vec![FieldError {
            field: e.field.to_string(),
            message: e.message,
        }])
    }
}

impl From<DbError> for ApiError {
    fn from(e: DbError) -> Self {
        match e {
            DbError::NotFound => ApiError::NotFound,
            DbError::Conflict(c) => ApiError::Conflict(conflict_message(&c)),
            DbError::InvalidReference(_) => {
                ApiError::BadRequest("a referenced resource does not exist".into())
            }
            DbError::Constraint(_) => {
                ApiError::BadRequest("a value is outside its allowed range".into())
            }
            DbError::Sqlx(e) => ApiError::Internal(e.into()),
        }
    }
}

impl From<seo_auth::Forbidden> for ApiError {
    fn from(f: seo_auth::Forbidden) -> Self {
        ApiError::Forbidden(format!("missing permission {}", f.0))
    }
}

fn conflict_message(constraint: &str) -> String {
    match constraint {
        "organizations_slug_key" => "an organization with this slug already exists",
        "users_email_key" => "a user with this email already exists",
        "websites_organization_id_primary_domain_key" => {
            "this domain is already registered in the organization"
        }
        "website_domains_website_id_hostname_key" => {
            "this hostname is already attached to the website"
        }
        "website_has_active_crawl" => "the website has a crawl in progress; stop it first",
        c if c.ends_with("_name_key") => "a resource with this name already exists",
        _ => "the resource already exists",
    }
    .to_string()
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let (status, code, message, fields) = match self {
            ApiError::Validation(f) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                "validation_failed",
                "request validation failed".to_string(),
                f,
            ),
            ApiError::BadRequest(m) => (StatusCode::BAD_REQUEST, "bad_request", m, vec![]),
            ApiError::Unauthorized => (
                StatusCode::UNAUTHORIZED,
                "unauthorized",
                "authentication required".into(),
                vec![],
            ),
            ApiError::Forbidden(m) => (StatusCode::FORBIDDEN, "forbidden", m, vec![]),
            ApiError::NotFound => (
                StatusCode::NOT_FOUND,
                "not_found",
                "resource not found".into(),
                vec![],
            ),
            ApiError::Conflict(m) => (StatusCode::CONFLICT, "conflict", m, vec![]),
            ApiError::Unprocessable(m) => {
                (StatusCode::UNPROCESSABLE_ENTITY, "unprocessable", m, vec![])
            }
            ApiError::TooManyRequests => (
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "too many requests".into(),
                vec![],
            ),
            ApiError::UpgradeRequired(m) => (
                StatusCode::UPGRADE_REQUIRED,
                "unsupported_protocol_version",
                m,
                vec![],
            ),
            ApiError::Internal(e) => {
                tracing::error!(error = ?e, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "internal server error".into(),
                    vec![],
                )
            }
        };
        (
            status,
            Json(ErrorBody {
                error: ErrorDetail {
                    code,
                    message,
                    fields,
                },
            }),
        )
            .into_response()
    }
}

/// Collects validation errors across fields so a client sees all of them at once.
#[derive(Default)]
pub struct Validator {
    errors: Vec<FieldError>,
}

impl Validator {
    pub fn check<T>(&mut self, r: Result<T, ValidationError>) -> Option<T> {
        match r {
            Ok(v) => Some(v),
            Err(e) => {
                self.errors.push(FieldError {
                    field: e.field.to_string(),
                    message: e.message,
                });
                None
            }
        }
    }

    pub fn fail(&mut self, field: &str, message: impl Into<String>) {
        self.errors.push(FieldError {
            field: field.to_string(),
            message: message.into(),
        });
    }

    pub fn finish(self) -> ApiResult<()> {
        if self.errors.is_empty() {
            Ok(())
        } else {
            Err(ApiError::Validation(self.errors))
        }
    }
}
