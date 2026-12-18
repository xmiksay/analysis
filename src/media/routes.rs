//! `GET /api/media/{key}`.

use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};

use super::service;
use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::space::scope::Viewer;

/// The image may still be opened as a document (a new tab): no script, no
/// subresource, no framing.
pub const CSP: &str = "sandbox; default-src 'none'; frame-ancestors 'none'";

#[utoipa::path(
    operation_id = "get_media",
    get, path = "/api/media/{key}", tag = "media", params(("key" = String, Path)),
    responses(
        (status = 200, description = "An image of the space's articles (registered when the \
            article was stored), fetched now through the egress rule: PNG, JPEG, GIF, WebP or \
            AVIF by its bytes, typed as detected; `Cache-Control: private, max-age=86400` \
            (viewer+)", content_type = "image/*", body = String),
        (status = 404, description = "No such key in the space", body = ErrorBody),
        (status = 502, description = "`media_unavailable`: no fetch slot free within 2 s, \
            the upstream failed, timed out (10 s in all), was refused by the egress rule, \
            answered more than 5 MiB or not a raster image; `Cache-Control: no-store`",
            body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(key): Path<String>,
) -> Result<Response, AppError> {
    let fetched = service::image(
        &state.db,
        &state.fetcher,
        &state.media_slots,
        scope.space_id,
        &key,
    )
    .await;
    let image = match fetched {
        Ok(image) => image,
        // A failure may be gone in a moment: never cached.
        Err(e) => return Ok(([(header::CACHE_CONTROL, "no-store")], e).into_response()),
    };
    let headers = [
        (header::CONTENT_TYPE, image.content_type),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::CACHE_CONTROL, "private, max-age=86400"),
        (header::CONTENT_DISPOSITION, "inline"),
    ];
    Ok((headers, image.bytes).into_response())
}
