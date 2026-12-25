//! `POST /api/render`: a chart or mermaid block as sanitized SVG (the SPA's
//! reader and editor preview).

use axum::extract::State;
use axum::http::{HeaderValue, header};
use axum::response::{IntoResponse, Response};

use serde::Deserialize;
use utoipa::IntoParams;

use super::{RenderInput, RenderKind};
use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::extract::{Body, Params};
use crate::sharing::read::media::chart_shared;
use crate::sharing::routes::reader::scoped;
use crate::space::scope::Viewer;

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct RenderQuery {
    /// A followed space whose shared text holds the block (its shared views):
    /// a chart reads that space's series. Not followed: 404.
    pub space: Option<String>,
}

/// `X-Render-Status`: `ok`, or `error` for an error box.
pub const STATUS_HEADER: &str = "x-render-status";

#[utoipa::path(
    operation_id = "render_block",
    post, path = "/api/render", tag = "render", request_body = RenderInput, params(RenderQuery),
    responses(
        (status = 200, description = "The block as sanitized SVG (viewer+); a block that cannot \
            be drawn (bad syntax, unknown series, over 64 KiB, a broken diagram) is an error box \
            SVG with `X-Render-Status: error` (else `ok`). Charts read the space's series and \
            are cached 60 s, diagrams a day. With `space` (a followed space) a chart reads \
            that space's series, and only a chart block one of its shared texts holds is drawn \
            (another: an error box).", body = String, content_type = "image/svg+xml"),
        (status = 400, description = "Not the expected JSON", body = ErrorBody),
        (status = 404, description = "`space` is not a followed space", body = ErrorBody),
    )
)]
pub async fn render(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<RenderQuery>,
    Body(input): Body<RenderInput>,
) -> Result<Response, AppError> {
    let space_id = match &q.space {
        None => scope.space_id,
        Some(slug) => {
            let (_, p) = scoped(&state, &scope, slug).await?;
            // A chart of the publisher's series only as its shared texts draw it.
            if input.kind == RenderKind::Chart
                && !chart_shared(&state.db, &p, &input.source).await?
            {
                let svg = super::error_box(input.kind, "not a chart of a shared text");
                return Ok(svg_response(svg, false));
            }
            p.id()
        }
    };
    let r = state
        .render
        .render(&state.db, space_id, input.kind, &input.source, input.layout)
        .await;
    Ok(svg_response(r.svg.to_string(), r.error.is_none()))
}

fn svg_response(svg: String, ok: bool) -> Response {
    let mut res = svg.into_response();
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
        HeaderValue::from_static(if ok { "ok" } else { "error" }),
    );
    res
}
