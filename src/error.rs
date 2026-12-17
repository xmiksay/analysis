//! Application error → client JSON `{"code": "..."}`.
//!
//! Internal causes (database, I/O, bugs) are logged server-side and reach the
//! client only as the generic `internal` code — never the underlying message.

use std::collections::BTreeMap;

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use sea_orm::DbErr;
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    /// Malformed request (unparsable JSON body, missing content type).
    #[error("bad request")]
    BadRequest,

    /// No valid session or API token.
    #[error("unauthenticated")]
    Unauthenticated,

    /// Authenticated, but the role or a rule does not allow it (also a failed CSRF check).
    #[error("forbidden")]
    Forbidden,

    /// Also "exists, but not yours": a space never reveals itself to non-members.
    #[error("not found")]
    NotFound,

    /// The request conflicts with the current state; the code names the rule.
    #[error("conflict: {0}")]
    Conflict(&'static str),

    /// The request is well-formed but cannot be carried out; the code says why
    /// (`oidc_discovery_failed`, `smtp_failed`, `smtp_not_configured`).
    #[error("unprocessable: {0}")]
    Unprocessable(&'static str),

    /// Invalid input: field name → reason code.
    #[error("validation failed")]
    Validation(BTreeMap<String, String>),

    #[error("method not allowed")]
    MethodNotAllowed,

    /// A dependency (the database) is down; the cause is logged.
    #[error("service unavailable: {0:#}")]
    Unavailable(anyhow::Error),

    #[error("internal error: {0:#}")]
    Internal(#[from] anyhow::Error),
}

/// Body of every error response.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    /// Stable machine-readable code: `bad_request`, `unauthenticated`, `forbidden`,
    /// `not_found`, `method_not_allowed`, `validation`, `unavailable`, `internal`, the
    /// rule of a 409 (`last_owner`, `managed_by_idp`) or the reason of a 422
    /// (`oidc_discovery_failed`, `smtp_failed`, `smtp_not_configured`).
    pub code: &'static str,
    /// `validation` only: field name → reason code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fields: Option<BTreeMap<String, String>>,
}

impl AppError {
    /// A validation error of one field.
    pub fn field(name: &str, reason: &str) -> Self {
        Self::Validation(BTreeMap::from([(name.to_string(), reason.to_string())]))
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Self::BadRequest => StatusCode::BAD_REQUEST,
            Self::Unauthenticated => StatusCode::UNAUTHORIZED,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Validation(_) | Self::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::Unavailable(_) => StatusCode::SERVICE_UNAVAILABLE,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest => "bad_request",
            Self::Unauthenticated => "unauthenticated",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::Conflict(code) | Self::Unprocessable(code) => code,
            Self::Validation(_) => "validation",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::Unavailable(_) => "unavailable",
            Self::Internal(_) => "internal",
        }
    }
}

impl From<DbErr> for AppError {
    fn from(e: DbErr) -> Self {
        Self::Internal(e.into())
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        match &self {
            Self::Internal(e) => tracing::error!(error = ?e, "internal error"),
            Self::Unavailable(e) => tracing::warn!(error = %format!("{e:#}"), "unavailable"),
            _ => {}
        }
        let (status, code) = (self.status(), self.code());
        let fields = match self {
            Self::Validation(fields) => Some(fields),
            _ => None,
        };
        (status, Json(ErrorBody { code, fields })).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::to_bytes;

    async fn body(e: AppError) -> (StatusCode, serde_json::Value) {
        let res = e.into_response();
        let status = res.status();
        let bytes = to_bytes(res.into_body(), 1024).await.expect("body");
        (status, serde_json::from_slice(&bytes).expect("json"))
    }

    #[tokio::test]
    async fn not_found_maps_to_404() {
        let (status, json) = body(AppError::NotFound).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(json, serde_json::json!({"code": "not_found"}));
    }

    #[tokio::test]
    async fn method_not_allowed_maps_to_405() {
        let (status, json) = body(AppError::MethodNotAllowed).await;
        assert_eq!(status, StatusCode::METHOD_NOT_ALLOWED);
        assert_eq!(json, serde_json::json!({"code": "method_not_allowed"}));
    }

    #[tokio::test]
    async fn internal_cause_is_not_leaked() {
        let e = AppError::from(DbErr::Custom("password=hunter2".into()));
        let (status, json) = body(e).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(json, serde_json::json!({"code": "internal"}));
    }

    #[tokio::test]
    async fn auth_errors_map_to_401_and_403() {
        let (status, json) = body(AppError::Unauthenticated).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED);
        assert_eq!(json, serde_json::json!({"code": "unauthenticated"}));
        let (status, json) = body(AppError::Forbidden).await;
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(json, serde_json::json!({"code": "forbidden"}));
    }

    #[tokio::test]
    async fn validation_lists_fields() {
        let (status, json) = body(AppError::field("slug", "too_short")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            json,
            serde_json::json!({"code": "validation", "fields": {"slug": "too_short"}})
        );
    }

    #[tokio::test]
    async fn conflict_carries_its_rule() {
        let (status, json) = body(AppError::Conflict("last_owner")).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert_eq!(json, serde_json::json!({"code": "last_owner"}));
    }

    #[tokio::test]
    async fn unprocessable_carries_its_reason() {
        let (status, json) = body(AppError::Unprocessable("oidc_discovery_failed")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(json, serde_json::json!({"code": "oidc_discovery_failed"}));
    }

    #[tokio::test]
    async fn unavailable_maps_to_503() {
        let (status, json) = body(AppError::Unavailable(anyhow::anyhow!("db down"))).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(json, serde_json::json!({"code": "unavailable"}));
    }
}
