//! Shared state and the top-level router.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderValue, Method, Request, Uri, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use sea_orm::DatabaseConnection;
use tower_http::LatencyUnit;
use tower_http::trace::{DefaultOnResponse, TraceLayer};
use tracing::Level;

use crate::error::AppError;
use crate::{health, openapi, spa};

/// Log filter when `RUST_LOG` is unset: one INFO line per request
/// (`tower_http`), migrations and the app's own events.
pub const DEFAULT_LOG: &str = "analysis=info,tower_http=info,sea_orm_migration=info";

#[derive(Clone)]
pub struct AppState {
    pub db: DatabaseConnection,
}

/// `/api/*` is JSON only (unknown paths → `{"code":"not_found"}`, wrong
/// method → `{"code":"method_not_allowed"}`); every other path is the
/// embedded SPA, for `GET` / `HEAD` only.
pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/live", get(health::live))
        .route("/health", get(health::health))
        .route("/openapi.json", get(openapi::openapi_json))
        // Applies to the routes above only: keep it after the last `.route`.
        .method_not_allowed_fallback(method_not_allowed);

    Router::new()
        .nest("/api", api)
        .fallback(fallback)
        .layer(
            TraceLayer::new_for_http()
                // Path only: query strings may carry tokens (invitations, OIDC callbacks).
                .make_span_with(|req: &Request<Body>| {
                    tracing::info_span!("request", method = %req.method(), path = %req.uri().path())
                })
                .on_response(
                    DefaultOnResponse::new()
                        .level(Level::INFO)
                        .latency_unit(LatencyUnit::Millis),
                )
                // AppError already logs a 5xx's cause and the response line carries
                // its status: the default ERROR line would log it twice.
                .on_failure(()),
        )
        .with_state(state)
}

/// One fallback for both: a nested router's own fallback misses `/api/`.
async fn fallback(method: Method, uri: Uri) -> Response {
    if is_api(uri.path()) {
        AppError::NotFound.into_response()
    } else if method == Method::GET || method == Method::HEAD {
        spa::serve(uri).await
    } else {
        let mut res = method_not_allowed().await;
        res.headers_mut()
            .insert(header::ALLOW, HeaderValue::from_static("GET,HEAD"));
        res
    }
}

async fn method_not_allowed() -> Response {
    AppError::MethodNotAllowed.into_response()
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
