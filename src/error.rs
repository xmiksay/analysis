//! Application error → client JSON `{"code": "..."}`.
//!
//! Internal causes (database, I/O, bugs) are logged server-side and reach the
//! client only as the generic `internal` code — never the underlying message.

use std::collections::BTreeMap;

use axum::Json;
use axum::http::{HeaderValue, StatusCode, header};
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

    /// The resource existed and was removed for good (`file_deleted`).
    #[error("gone: {0}")]
    Gone(&'static str),

    /// The request is well-formed but cannot be carried out; the code says why
    /// (`oidc_discovery_failed`, `smtp_failed`, `smtp_not_configured`).
    #[error("unprocessable: {0}")]
    Unprocessable(&'static str),

    /// Invalid input: field name → reason code.
    #[error("validation failed")]
    Validation(BTreeMap<String, String>),

    #[error("method not allowed")]
    MethodNotAllowed,

    /// The client did not send its body in time (an upload).
    #[error("request timeout")]
    RequestTimeout,

    /// An upstream server (the image proxy's) failed or answered something
    /// refused; the code is stable, the cause is never sent.
    #[error("bad gateway: {0}")]
    BadGateway(&'static str),

    /// A dependency (the database) is down; the cause is logged.
    #[error("service unavailable: {0:#}")]
    Unavailable(anyhow::Error),

    /// An optional service (the PDF renderer) is not configured, busy or
    /// failing; the code names it (`pdf_unavailable`), the cause is logged.
    #[error("service unavailable: {0}: {1:#}")]
    ServiceDown(&'static str, anyhow::Error),

    /// A transient database conflict (deadlock, serialization failure): retry.
    #[error("busy: {0:#}")]
    Busy(anyhow::Error),

    #[error("internal error: {0:#}")]
    Internal(anyhow::Error),
}

/// Body of every error response.
#[derive(Debug, Serialize, ToSchema)]
pub struct ErrorBody {
    /// Stable machine-readable code: `bad_request` (400), `unauthenticated` (401),
    /// `forbidden` (403), `not_found` (404), `method_not_allowed` (405), `request_timeout`
    /// (408: an upload's body not received in 5 minutes, or paused 30 s), `validation`
    /// (422), `unavailable` / `busy` (503: the database is down / a transient conflict
    /// such as a deadlock, retry), `pdf_unavailable` (503: the PDF service is not configured,
    /// busy or failing), `render_busy` (503: a share / export block failed for a moment, retry),
    /// `internal` (500); the rule of a 409 (`last_owner`,
    /// `managed_by_idp`, `topic_cycle`, `topic_has_children`, `supersede_cycle`,
    /// `news_analyzed`, `news_not_ignored`, `news_ignored`, `poll_in_progress`,
    /// `sync_in_progress`, `exists`,
    /// `storage_not_configured`, `not_a_pdf`, `file_deleted`, `extraction_not_ok`, or
    /// `conflict`: a concurrent change won), of a 410 (`file_deleted`), the reason of a 422
    /// (`oidc_discovery_failed`, `smtp_failed`, `smtp_not_configured`, `too_many_feeds`,
    /// `too_many_attachments`, `connector_required`), or of a 502 (`media_unavailable`: the image proxy's upstream
    /// failed; `download_failed`: an attachment's URL).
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
            Self::Gone(_) => StatusCode::GONE,
            Self::Validation(_) | Self::Unprocessable(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::MethodNotAllowed => StatusCode::METHOD_NOT_ALLOWED,
            Self::RequestTimeout => StatusCode::REQUEST_TIMEOUT,
            Self::BadGateway(_) => StatusCode::BAD_GATEWAY,
            Self::Unavailable(_) | Self::ServiceDown(..) | Self::Busy(_) => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::BadRequest => "bad_request",
            Self::Unauthenticated => "unauthenticated",
            Self::Forbidden => "forbidden",
            Self::NotFound => "not_found",
            Self::Conflict(code)
            | Self::Gone(code)
            | Self::Unprocessable(code)
            | Self::BadGateway(code)
            | Self::ServiceDown(code, _) => code,
            Self::Validation(_) => "validation",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::RequestTimeout => "request_timeout",
            Self::Unavailable(_) => "unavailable",
            Self::Busy(_) => "busy",
            Self::Internal(_) => "internal",
        }
    }
}

/// The SQLSTATE of a database error, if the server sent one.
fn sqlstate(e: &DbErr) -> Option<String> {
    use sea_orm::RuntimeErr::SqlxError;
    use sea_orm::sqlx::Error::Database;
    match e {
        DbErr::Exec(SqlxError(Database(d))) | DbErr::Query(SqlxError(Database(d))) => {
            d.code().map(|c| c.into_owned())
        }
        _ => None,
    }
}

/// Safety net for races the locks do not rule out: a constraint a concurrent
/// write broke or a row a concurrent delete removed before its update is a
/// 409, a deadlock / serialization failure a retryable 503, never a 500; a
/// statement cancelled by its timeout is a 503 too.
fn classify(e: anyhow::Error, state: Option<String>) -> AppError {
    let row_gone = matches!(e.downcast_ref::<DbErr>(), Some(DbErr::RecordNotUpdated));
    let constraint = matches!(state.as_deref(), Some("23503" | "23505"));
    match state.as_deref() {
        _ if constraint || row_gone => {
            tracing::info!(error = %format!("{e:#}"), "concurrent change conflict");
            AppError::Conflict("conflict")
        }
        Some("40P01" | "40001") => AppError::Busy(e),
        // `statement_timeout` (`db::STATEMENT_TIMEOUT`) or a cancel.
        Some("57014") => AppError::Unavailable(e),
        _ => AppError::Internal(e),
    }
}

impl From<DbErr> for AppError {
    fn from(e: DbErr) -> Self {
        let state = sqlstate(&e);
        classify(e.into(), state)
    }
}

impl From<anyhow::Error> for AppError {
    fn from(e: anyhow::Error) -> Self {
        let state = e.downcast_ref::<DbErr>().and_then(sqlstate);
        classify(e, state)
    }
}

impl AppError {
    /// The client's view of the error (REST body, MCP tool error); a 5xx's
    /// cause is logged here and never leaves the server.
    pub fn into_body(self) -> ErrorBody {
        match &self {
            Self::Internal(e) => tracing::error!(error = ?e, "internal error"),
            Self::Unavailable(e) => tracing::warn!(error = %format!("{e:#}"), "unavailable"),
            Self::ServiceDown(code, e) => {
                tracing::warn!(error = %format!("{e:#}"), code, "unavailable")
            }
            Self::Busy(e) => tracing::warn!(error = %format!("{e:#}"), "busy"),
            _ => {}
        }
        let code = self.code();
        let fields = match self {
            Self::Validation(fields) => Some(fields),
            _ => None,
        };
        ErrorBody { code, fields }
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status();
        let mut res = (status, Json(self.into_body())).into_response();
        // RFC 9110: a 401 names the scheme (MCP clients read it to ask for a token).
        if status == StatusCode::UNAUTHORIZED {
            res.headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        res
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

    #[test]
    fn a_cancelled_statement_is_unavailable() {
        let e = classify(anyhow::anyhow!("statement timeout"), Some("57014".into()));
        assert_eq!(e.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(e.code(), "unavailable");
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
        let res = AppError::Unauthenticated.into_response();
        assert_eq!(res.headers()[header::WWW_AUTHENTICATE], "Bearer");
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
    async fn bad_gateway_carries_its_code() {
        let (status, json) = body(AppError::BadGateway("media_unavailable")).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(json, serde_json::json!({"code": "media_unavailable"}));
    }

    #[tokio::test]
    async fn busy_maps_to_503() {
        let (status, json) = body(AppError::Busy(anyhow::anyhow!("deadlock"))).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(json, serde_json::json!({"code": "busy"}));
    }

    #[test]
    fn errors_without_a_sqlstate_stay_internal() {
        let e = anyhow::Error::from(DbErr::Custom("x".into())).context("query");
        assert!(matches!(AppError::from(e), AppError::Internal(_)));
        assert!(matches!(
            classify(anyhow::anyhow!("fk"), Some("23503".into())),
            AppError::Conflict("conflict")
        ));
        assert!(matches!(
            classify(anyhow::anyhow!("dup"), Some("23505".into())),
            AppError::Conflict("conflict")
        ));
        assert!(matches!(
            classify(anyhow::anyhow!("deadlock"), Some("40P01".into())),
            AppError::Busy(_)
        ));
        assert!(matches!(
            classify(anyhow::anyhow!("other"), Some("22001".into())),
            AppError::Internal(_)
        ));
    }

    #[test]
    fn an_update_of_a_vanished_row_is_a_conflict() {
        assert!(matches!(
            AppError::from(DbErr::RecordNotUpdated),
            AppError::Conflict("conflict")
        ));
        let e = anyhow::Error::from(DbErr::RecordNotUpdated).context("update tag");
        assert!(matches!(AppError::from(e), AppError::Conflict("conflict")));
    }

    #[tokio::test]
    async fn unavailable_maps_to_503() {
        let (status, json) = body(AppError::Unavailable(anyhow::anyhow!("db down"))).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(json, serde_json::json!({"code": "unavailable"}));
    }
}
