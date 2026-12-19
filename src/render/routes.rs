//! `POST /api/render`: a chart or mermaid block as sanitized SVG (the SPA's
//! reader and editor preview).

use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};

use super::RenderInput;
use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::extract::Body;
use crate::space::scope::Viewer;

/// `X-Render-Status`: `ok`, or `error` for an error box.
pub const STATUS_HEADER: &str = "x-render-status";

#[utoipa::path(
    operation_id = "render_block",
    post, path = "/api/render", tag = "render", request_body = RenderInput,
    responses(
        (status = 200, description = "The block as sanitized SVG (viewer+); a block that cannot \
            be drawn (bad syntax, unknown series, over 64 KiB, a broken diagram) is an error box \
            SVG with `X-Render-Status: error` (else `ok`). Charts read the space's series and \
            are cached 60 s, diagrams a day.", body = String, content_type = "image/svg+xml"),
        (status = 400, description = "Not the expected JSON", body = ErrorBody),
    )
)]
pub async fn render(
    State(state): State<AppState>,
    scope: Viewer,
    Body(input): Body<RenderInput>,
) -> Result<Response, AppError> {
    let r = state
        .render
        .render(&state.db, scope.space_id, input.kind, &input.source)
        .await;
    let mut res = r.svg.to_string().into_response();
    let h = res.headers_mut();
    h.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("image/svg+xml"),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    // Opened as a document, it could not run anything anyway.
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(crate::media::routes::CSP),
    );
    h.insert(
        STATUS_HEADER,
        HeaderValue::from_static(if r.error.is_none() { "ok" } else { "error" }),
    );
    Ok(res)
}
