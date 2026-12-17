//! `/api/feeds…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use super::{FeedInput, FeedView, service};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::ingest::poll::{self, PollResult};
use crate::space::scope::{Editor, Viewer};

#[utoipa::path(
    operation_id = "list_feeds",
    get, path = "/api/feeds", tag = "feeds",
    responses((status = 200, description = "Every feed of the space by URL, never paginated \
        (viewer+)", body = Paged<FeedView>))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
) -> Result<Json<Paged<FeedView>>, AppError> {
    let items: Vec<FeedView> = service::list(&state.db, scope.space_id)
        .await?
        .into_iter()
        .map(Into::into)
        .collect();
    Ok(Json(Paged {
        total: items.len() as u64,
        items,
    }))
}

#[utoipa::path(
    operation_id = "upsert_feed",
    put, path = "/api/feeds", tag = "feeds", request_body = FeedInput,
    responses(
        (status = 200, description = "Updated the feed of the URL: the fields sent (editor+)",
            body = FeedView),
        (status = 201, description = "Created (due at once)", body = FeedView),
        (status = 422, description = "`validation` (`url` = `invalid` / `too_long` / \
            `not_allowed` (credentials, a private address, a port other than 80 / 443 / \
            8080 / 8443), `title` = `too_long`, \
            `poll_interval_minutes` = `out_of_range` (5–1440)); `too_many_feeds` (a new feed \
            beyond 200 per space)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Body(body): Body<FeedInput>,
) -> Result<(StatusCode, Json<FeedView>), AppError> {
    let (f, created) = service::upsert(
        &state.db,
        scope.space_id,
        body,
        state.allow_private_endpoints,
    )
    .await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(f.into())))
}

#[utoipa::path(
    operation_id = "remove_feed",
    delete, path = "/api/feeds/{id}", tag = "feeds", params(("id" = Uuid, Path)),
    responses((status = 204, description = "Deleted; its news stay, without a feed (editor+)"))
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
    operation_id = "poll_feed",
    post, path = "/api/feeds/{id}/poll", tag = "feeds", params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "Polled now (also a disabled feed), synchronously; \
            a failed fetch is `error` (also stored on the feed, with backoff) (editor+)",
            body = PollResult),
        (status = 409, description = "`poll_in_progress`: the worker or another poll-now is \
            polling it", body = ErrorBody),
    )
)]
pub async fn poll_now(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
) -> Result<Json<PollResult>, AppError> {
    let id = extract::id(&id)?;
    Ok(Json(
        poll::poll_now(&state.db, &state.fetcher, scope.space_id, id).await?,
    ))
}
