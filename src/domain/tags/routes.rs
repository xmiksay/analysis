//! `/api/tags…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use super::{Tag, TagInput, service};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::error::{AppError, ErrorBody};
use crate::extract::Body;
use crate::space::scope::{Editor, Viewer};

#[utoipa::path(
    operation_id = "list_tags",
    get, path = "/api/tags", tag = "tags",
    responses((status = 200, description = "Every tag of the space by slug, never paginated \
        (viewer+)", body = Paged<Tag>))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
) -> Result<Json<Paged<Tag>>, AppError> {
    let items = service::list(&state.db, scope.space_id).await?;
    Ok(Json(Paged {
        total: items.len() as u64,
        items,
    }))
}

#[utoipa::path(
    operation_id = "upsert_tag",
    put, path = "/api/tags/{slug}", tag = "tags", params(("slug" = String, Path)),
    request_body = TagInput,
    responses(
        (status = 200, description = "Updated the fields sent (omitted: kept; the slug is \
            immutable) (editor+)", body = Tag),
        (status = 201, description = "Created", body = Tag),
        (status = 422, description = "`validation` (`slug` (1–40, `[a-z0-9-]`), `name` \
            (1–80), `description` = `too_long` (> 4 KiB), `color` = `invalid`); \
            `too_many_tags` (a new tag beyond 500 per space)",
            body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Body(body): Body<TagInput>,
) -> Result<(StatusCode, Json<Tag>), AppError> {
    let (t, created) = service::upsert(&state.db, scope.space_id, &slug, body).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(t.into())))
}

#[utoipa::path(
    operation_id = "remove_tag",
    delete, path = "/api/tags/{slug}", tag = "tags", params(("slug" = String, Path)),
    responses((status = 204, description = "Deleted; records keep the slug in their arrays, \
        reads no longer show it (editor+)"))
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, &slug).await?;
    Ok(StatusCode::NO_CONTENT)
}
