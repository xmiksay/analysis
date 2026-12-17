//! Shared state and the top-level router.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use sea_orm::DatabaseConnection;
use tower_http::trace::TraceLayer;

use crate::error::AppError;
use crate::{health, openapi, spa};

#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
}

/// `/api/*` is JSON only (unknown paths → `{"code":"not_found"}`); every
/// other path is the embedded SPA.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/health", get(health::health))
        .route("/openapi.json", get(openapi::openapi_json));

    Router::new()
        .nest("/api", api)
        .fallback(fallback)
        // Path only: query strings may carry tokens (invitations, OIDC callbacks).
        .layer(
            TraceLayer::new_for_http().make_span_with(|req: &Request<Body>| {
                tracing::debug_span!("request", method = %req.method(), path = %req.uri().path())
            }),
        )
        .with_state(state)
}

/// One fallback for both: a nested router's own fallback misses `/api/`.
async fn fallback(uri: Uri) -> Response {
    if is_api(uri.path()) {
        AppError::NotFound.into_response()
    } else {
        spa::serve(uri).await
    }
}

fn is_api(path: &str) -> bool {
    path.strip_prefix("/api")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

#[cfg(test)]
mod tests {
    use super::is_api;

    #[test]
    fn classifies_api_paths() {
        for p in ["/api", "/api/", "/api/nope", "/api/x.js"] {
            assert!(is_api(p), "{p}");
        }
        for p in ["/", "/apis", "/api-docs", "/topics/api"] {
            assert!(!is_api(p), "{p}");
        }
    }
}
