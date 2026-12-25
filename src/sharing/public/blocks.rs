//! The drawings of a public page's chart and mermaid blocks, `…/blocks/{n}`
//! (`?layout=narrow`: a chart's phone drawing), drawn with the publisher's
//! series through the renderer's cache.

use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use super::{CACHE_PAGE, analysis_markdown, page_text};
use crate::app::AppState;
use crate::error::AppError;
use crate::extract::Params;
use crate::render::ChartLayout;
use crate::sharing::read::{self, Style, media};
use crate::sharing::scope::{self, Publisher};

/// `?layout=`: `wide` (default) or `narrow`.
#[derive(Debug, Default, Deserialize)]
pub(crate) struct BlockQuery {
    #[serde(default)]
    layout: ChartLayout,
}

fn svg(rendered: crate::render::Rendered) -> Response {
    let headers = [
        (header::CONTENT_TYPE, "image/svg+xml"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, crate::media::routes::CSP),
        (header::CACHE_CONTROL, CACHE_PAGE),
    ];
    (headers, rendered.svg.to_string()).into_response()
}

/// Block `n` (`{n}` as written) of `md`, drawn with the publisher's series.
pub(crate) async fn draw(
    state: &AppState,
    p: &Publisher,
    md: &str,
    n: &str,
    q: BlockQuery,
) -> Result<Response, AppError> {
    let n: usize = n.parse().map_err(|_| AppError::NotFound)?;
    let r = media::block(&state.db, &state.render, p, md, n, q.layout).await?;
    Ok(svg(r))
}

pub(super) async fn topic(
    State(state): State<AppState>,
    Path((space, slug, n)): Path<(String, String, String)>,
    Params(q): Params<BlockQuery>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let d = read::topic(&state.db, &p, &Style::Web, &slug).await?;
    draw(&state, &p, &d.description, &n, q).await
}

pub(super) async fn page(
    State(state): State<AppState>,
    Path((space, slug, page, n)): Path<(String, String, String, String)>,
    Params(q): Params<BlockQuery>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let pg = read::page(&state.db, &p, &Style::Web, &slug, &page).await?;
    draw(&state, &p, &page_text(&pg.summary, &pg.body), &n, q).await
}

pub(super) async fn analysis(
    State(state): State<AppState>,
    Path((space, slug, n)): Path<(String, String, String)>,
    Params(q): Params<BlockQuery>,
) -> Result<Response, AppError> {
    let p = scope::public(&state.db, &space).await?;
    let a = read::analysis(&state.db, &p, &Style::Web, &slug).await?;
    draw(&state, &p, &analysis_markdown(&a), &n, q).await
}
