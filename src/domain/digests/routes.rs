//! `/api/digests…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use super::{DigestInput, DigestSummary, DigestView, DigestsQuery, service};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::domain::tags::Saved;
use crate::error::{AppError, ErrorBody};
use crate::extract::{Body, Params};
use crate::space::scope::{Editor, Viewer};

#[utoipa::path(
    operation_id = "upsert_digest",
    put, path = "/api/digests/{run}", tag = "digests",
    params(("run" = String, Path, description = "The run's start, RFC 3339 (any offset; \
        stored in UTC, whole seconds)")),
    request_body = DigestInput,
    responses(
        (status = 200, description = "Updated the fields and link lists sent (omitted: kept, \
            `null`: cleared); the markets table frozen anew from the pinned series; \
            `created_at` kept; `warnings` names each internal link of the texts that does not \
            resolve (`link_unknown`) (editor+)", body = Saved<DigestView>),
        (status = 201, description = "Created", body = Saved<DigestView>),
        (status = 422, description = "`validation` (`run` = `invalid`; `title` / `body` = \
            `required` (a new digest, or `null`) / `too_long`; `summary` = `too_long` (> 300); \
            `pages` / `analyses` / `series` = `too_many` (> 100 / 200 / 200); `pages[i]` \
            (`invalid`: one page with two versions), `pages[i].version_id`, `analyses[i]`, `series[i]` = `unknown`)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(run): Path<String>,
    Body(body): Body<DigestInput>,
) -> Result<(StatusCode, Json<Saved<DigestView>>), AppError> {
    let (d, created, warnings) =
        service::upsert(&state.db, &state.snapshots, scope.space_id, &run, body).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let item = service::view(&state.db, d).await?;
    Ok((status, Json(Saved { item, warnings })))
}

#[utoipa::path(
    operation_id = "get_digest",
    get, path = "/api/digests/{run}", tag = "digests", params(("run" = String, Path)),
    responses(
        (status = 200, description = "With its links resolved now, the frozen markets table, \
            backlinks and linked news (viewer+)", body = DigestView),
        (status = 404, description = "No digest of that run", body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(run): Path<String>,
) -> Result<Json<DigestView>, AppError> {
    let d = service::find(&state.db, scope.space_id, &run).await?;
    Ok(Json(service::view(&state.db, d).await?))
}

#[utoipa::path(
    operation_id = "list_digests",
    get, path = "/api/digests", tag = "digests", params(DigestsQuery),
    responses(
        (status = 200, description = "Newest run first, without bodies (viewer+)",
            body = Paged<DigestSummary>),
        (status = 422, description = "`validation` (`limit`)", body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<DigestsQuery>,
) -> Result<Json<Paged<DigestSummary>>, AppError> {
    Ok(Json(service::list(&state.db, scope.space_id, &q).await?))
}

#[utoipa::path(
    operation_id = "remove_digest",
    delete, path = "/api/digests/{run}", tag = "digests", params(("run" = String, Path)),
    responses(
        (status = 204, description = "Deleted with its links (editor+)"),
        (status = 404, description = "No digest of that run", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(run): Path<String>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, &run).await?;
    Ok(StatusCode::NO_CONTENT)
}
