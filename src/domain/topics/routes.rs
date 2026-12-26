//! `/api/topics…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use super::{Topic, TopicDetail, TopicInput, service};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::domain::tags::Saved;
use crate::error::{AppError, ErrorBody};
use crate::extract::Body;
use crate::space::scope::{Editor, Viewer};

#[utoipa::path(
    operation_id = "list_topics",
    get, path = "/api/topics", tag = "topics",
    responses((status = 200, description = "The whole tree as a flat list (by position, then \
        title; `parent_id` links it), never paginated (viewer+)", body = Paged<Topic>))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
) -> Result<Json<Paged<Topic>>, AppError> {
    let items = service::list(&state.db, scope.space_id).await?;
    Ok(Json(Paged {
        total: items.len() as u64,
        items,
    }))
}

#[utoipa::path(
    operation_id = "get_topic",
    get, path = "/api/topics/{slug}", tag = "topics", params(("slug" = String, Path)),
    responses((status = 200, description = "Topic, overview page summaries and review, with \
        staleness (viewer+)", body = TopicDetail))
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(slug): Path<String>,
) -> Result<Json<TopicDetail>, AppError> {
    Ok(Json(
        service::detail(&state.db, scope.space_id, &slug).await?,
    ))
}

#[utoipa::path(
    operation_id = "upsert_topic",
    put, path = "/api/topics/{slug}", tag = "topics", params(("slug" = String, Path)),
    request_body = TopicInput,
    responses(
        (status = 200, description = "Updated the fields sent (omitted: kept, `null`: \
            cleared); `warnings` names each dropped unknown tag \
            (editor+)", body = Saved<Topic>),
        (status = 201, description = "Created", body = Saved<Topic>),
        (status = 409, description = "`topic_cycle`: the parent is the topic or below it",
            body = ErrorBody),
        (status = 422, description = "`validation` (`slug`, `title`, `description`, `parent` = \
            `unknown` / `too_deep`, `tags` = `too_many`); `too_many_topics` (a new topic beyond \
            1000 per space)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Body(body): Body<TopicInput>,
) -> Result<(StatusCode, Json<Saved<Topic>>), AppError> {
    let (t, created, warnings) = service::upsert(&state.db, scope.space_id, &slug, body).await?;
    // A series snapshot shows topic titles and filters by the tree.
    state.snapshots.forget_space(scope.space_id);
    let item = service::view(&state.db, &t).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(Saved { item, warnings })))
}

#[utoipa::path(
    operation_id = "remove_topic",
    delete, path = "/api/topics/{slug}", tag = "topics", params(("slug" = String, Path)),
    responses(
        (status = 204, description = "Deleted with its links, overview pages and \
            review; never the linked news / analyses (editor+)"),
        (status = 409, description = "`topic_has_children`", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, &slug).await?;
    state.snapshots.forget_space(scope.space_id);
    Ok(StatusCode::NO_CONTENT)
}
