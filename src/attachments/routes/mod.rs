//! `/api/attachments…`: the JSON routes here, the upload ([`upload`]) and
//! the stored file and figures ([`file`]).

pub mod file;
pub mod upload;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};

use super::service::{self, save};
use super::window::MarkdownWindow;
use super::{
    AttachmentInput, AttachmentSummary, AttachmentView, AttachmentsQuery, FromUrlInput,
    STORAGE_NOT_CONFIGURED,
};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::domain::tags::Saved;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body, Params};
use crate::space::scope::{Editor, Viewer};

/// The attachment routes (under `/api`, behind the auth layer); the upload
/// with its own body limit.
pub fn router() -> Router<AppState> {
    Router::new()
        .route(
            "/attachments",
            get(list)
                .post(upload::upload)
                .layer(DefaultBodyLimit::max(upload::BODY_MAX)),
        )
        .route("/attachments/from-url", post(from_url))
        .route("/attachments/{id}", get(get_one).put(put).delete(delete))
        .route("/attachments/{id}/extract", post(extract_again))
        .route(
            "/attachments/{id}/file",
            get(file::get_file).delete(drop_file),
        )
        .route("/attachments/{id}/figures/{sha256}", get(file::get_figure))
}

fn created(yes: bool) -> StatusCode {
    if yes {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    }
}

#[utoipa::path(
    operation_id = "list_attachments",
    get, path = "/api/attachments", tag = "attachments", params(AttachmentsQuery),
    responses(
        (status = 200, description = "Newest first (viewer+)", body = Paged<AttachmentSummary>),
        (status = 422, description = "`validation` (`limit`, `tag` = `unknown`)", body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(f): Params<AttachmentsQuery>,
) -> Result<Json<Paged<AttachmentSummary>>, AppError> {
    Ok(Json(service::list(&state.db, scope.space_id, &f).await?))
}

#[utoipa::path(
    operation_id = "get_attachment",
    get, path = "/api/attachments/{id}", tag = "attachments",
    params(("id" = Uuid, Path), MarkdownWindow),
    responses(
        (status = 200, description = "Metadata, the extracted markdown (whole, or the window \
            `offset` / `limit` of it in characters), backlinks and linked news (viewer+)",
            body = AttachmentView),
        (status = 404, description = "No such attachment", body = ErrorBody),
        (status = 422, description = "`validation` (`limit` = `out_of_range`)", body = ErrorBody),
    )
)]
pub async fn get_one(
    State(state): State<AppState>,
    scope: Viewer,
    Path(id): Path<String>,
    Params(window): Params<MarkdownWindow>,
) -> Result<Json<AttachmentView>, AppError> {
    let id = extract::id(&id)?;
    Ok(Json(
        service::get(&state.db, scope.space_id, id, &window).await?,
    ))
}

#[utoipa::path(
    operation_id = "update_attachment",
    put, path = "/api/attachments/{id}", tag = "attachments", params(("id" = Uuid, Path)),
    request_body = AttachmentInput,
    responses(
        (status = 200, description = "The fields sent merged (omitted: kept); `warnings`: \
            dropped unknown tags, description links that do not resolve (editor+)",
            body = Saved<AttachmentView>),
        (status = 404, description = "No such attachment", body = ErrorBody),
        (status = 422, description = "`validation` (`title` = `required` / `too_long`, \
            `description` = `too_long`, `tags` = `too_many`)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
    Body(body): Body<AttachmentInput>,
) -> Result<Json<Saved<AttachmentView>>, AppError> {
    let id = extract::id(&id)?;
    Ok(Json(
        service::update(&state.db, scope.space_id, id, body).await?,
    ))
}

#[utoipa::path(
    operation_id = "remove_attachment",
    delete, path = "/api/attachments/{id}", tag = "attachments", params(("id" = Uuid, Path)),
    responses(
        (status = 204, description = "Deleted with its figures and links; news awaiting its \
            extraction become `failed` (editor+)"),
        (status = 404, description = "No such attachment", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "extract_attachment",
    post, path = "/api/attachments/{id}/extract", tag = "attachments",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "The extraction is `pending` again (the markdown stays \
            until it ends) (editor+)", body = AttachmentView),
        (status = 409, description = "`not_a_pdf`, `file_deleted`, `storage_not_configured`",
            body = ErrorBody),
    )
)]
pub async fn extract_again(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
) -> Result<Json<AttachmentView>, AppError> {
    let id = extract::id(&id)?;
    let has_storage = state.storage.is_some();
    let view = service::extract_again(&state.db, has_storage, scope.space_id, id).await?;
    Ok(Json(view))
}

#[utoipa::path(
    operation_id = "drop_attachment_file",
    delete, path = "/api/attachments/{id}/file", tag = "attachments",
    params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "Keep only the markdown: the file is dropped (`GET …/file` \
            answers 410 from now on) (editor+)", body = AttachmentView),
        (status = 409, description = "`extraction_not_ok` (only an `ok` extraction may replace \
            the file), `file_deleted`", body = ErrorBody),
    )
)]
pub async fn drop_file(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
) -> Result<Json<AttachmentView>, AppError> {
    let id = extract::id(&id)?;
    Ok(Json(
        service::drop_file(&state.db, scope.space_id, id).await?,
    ))
}

#[utoipa::path(
    operation_id = "attachment_from_url",
    post, path = "/api/attachments/from-url", tag = "attachments", request_body = FromUrlInput,
    responses(
        (status = 201, description = "Downloaded and stored (editor+)", body = Saved<AttachmentView>),
        (status = 200, description = "The space has these bytes: that attachment, unchanged \
            (its file stored again if it was dropped)", body = Saved<AttachmentView>),
        (status = 409, description = "`storage_not_configured`", body = ErrorBody),
        (status = 422, description = "`validation` (`url` = `invalid` / `too_long` / \
            `not_allowed` (the egress rule) / `too_large` (> 50 MiB), `title`, `description`, \
            `tags`); `too_many_attachments`", body = ErrorBody),
        (status = 502, description = "`download_failed`: status, timeout (60 s), connection",
            body = ErrorBody),
        (status = 503, description = "`busy`: no upload slot free within 30 s", body = ErrorBody),
    )
)]
pub async fn from_url(
    State(state): State<AppState>,
    scope: Editor,
    Body(body): Body<FromUrlInput>,
) -> Result<(StatusCode, Json<Saved<AttachmentView>>), AppError> {
    let storage = state
        .storage
        .clone()
        .ok_or(AppError::Conflict(STORAGE_NOT_CONFIGURED))?;
    let url = upload::url(&body.url)?;
    let _permit = upload::permit(&state).await?;
    let (bytes, filename) = upload::download(&state.fetcher, &url).await?;
    let creator = crate::domain::pages::service::actor(&state.db, &scope.0).await?;
    let new = save::NewFile {
        bytes,
        filename,
        source: crate::domain::kinds::AttachmentSource::Url,
        origin_url: Some(url),
        title: body.title,
        description: body.description,
        tags: body.tags.unwrap_or_default(),
        creator,
    };
    let (a, yes, warnings) = save::save(&state.db, &storage, scope.space_id, new).await?;
    let item = service::view(&state.db, a).await?;
    Ok((created(yes), Json(Saved { item, warnings })))
}
