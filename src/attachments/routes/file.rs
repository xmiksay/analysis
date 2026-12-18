//! `GET /api/attachments/{id}/file` (the stored file, always a download) and
//! `GET /api/attachments/{id}/figures/{sha256}` (a figure of its markdown).
//! Both are sandboxed like the media images; their bytes never change under
//! their `ETag` (the SHA-256).

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};

use super::super::file::disposition;
use super::super::service::{self, Served};
use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::extract;
use crate::media::routes::{CSP, entity_tags, quoted};
use crate::space::scope::Viewer;

/// Stored bytes never change under their `ETag`.
const CACHE: &str = "private, max-age=604800";

fn not_modified(sha256: &str) -> Response {
    let headers = [
        (header::ETAG, quoted(sha256)),
        (header::CACHE_CONTROL, CACHE.to_string()),
    ];
    (StatusCode::NOT_MODIFIED, headers).into_response()
}

fn value(v: &str) -> Result<HeaderValue, AppError> {
    HeaderValue::from_str(v).map_err(|e| AppError::Internal(e.into()))
}

#[utoipa::path(
    operation_id = "get_attachment_file",
    get, path = "/api/attachments/{id}/file", tag = "attachments", params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "The file as a download (`Content-Disposition: attachment`, \
            the detected type, `nosniff`, a sandbox CSP, `ETag` = its SHA-256) (viewer+)",
            content_type = "application/octet-stream", body = String),
        (status = 304, description = "`If-None-Match` names its `ETag`"),
        (status = 404, description = "No such attachment", body = ErrorBody),
        (status = 409, description = "`storage_not_configured`", body = ErrorBody),
        (status = 410, description = "`file_deleted`: only the markdown was kept", body = ErrorBody),
    )
)]
pub async fn get_file(
    State(state): State<AppState>,
    scope: Viewer,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let id = extract::id(&id)?;
    let tags = entity_tags(&headers);
    let storage = state.storage.as_ref();
    let (a, body) = match service::file(&state.db, storage, scope.space_id, id, &tags).await? {
        Served::NotModified { sha256 } => return Ok(not_modified(&sha256)),
        Served::File { attachment, body } => (attachment, body),
    };
    let mut res = Body::from_stream(body).into_response();
    let h = res.headers_mut();
    h.insert(header::CONTENT_TYPE, value(&a.content_type)?);
    h.insert(header::CONTENT_LENGTH, value(&a.size.to_string())?);
    h.insert(
        header::CONTENT_DISPOSITION,
        value(&disposition(&a.filename))?,
    );
    h.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CSP),
    );
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(CACHE));
    h.insert(header::ETAG, value(&quoted(&a.sha256))?);
    Ok(res)
}

#[utoipa::path(
    operation_id = "get_attachment_figure",
    get, path = "/api/attachments/{id}/figures/{sha256}", tag = "attachments",
    params(("id" = Uuid, Path), ("sha256" = String, Path)),
    responses(
        (status = 200, description = "A figure of the extracted markdown (a raster image, typed \
            by its bytes, inline, sandboxed, `ETag` = its SHA-256) (viewer+)",
            content_type = "image/*", body = String),
        (status = 304, description = "`If-None-Match` names its `ETag`"),
        (status = 404, description = "No such figure of the attachment", body = ErrorBody),
    )
)]
pub async fn get_figure(
    State(state): State<AppState>,
    scope: Viewer,
    Path((id, sha256)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<Response, AppError> {
    let id = extract::id(&id)?;
    if crate::media::etag_matches(&entity_tags(&headers), &sha256) {
        // Only a known figure: an unknown one is still a 404 below.
        service::figure_exists(&state.db, scope.space_id, id, &sha256).await?;
        return Ok(not_modified(&sha256));
    }
    let storage = state.storage.as_ref();
    let (bytes, content_type) =
        service::figure(&state.db, storage, scope.space_id, id, &sha256).await?;
    let headers = [
        (header::CONTENT_TYPE, content_type),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::CONTENT_SECURITY_POLICY, CSP),
        (header::CACHE_CONTROL, CACHE),
        (header::CONTENT_DISPOSITION, "inline"),
    ];
    let mut res = (headers, bytes).into_response();
    res.headers_mut()
        .insert(header::ETAG, value(&quoted(&sha256))?);
    Ok(res)
}
