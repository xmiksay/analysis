//! `/api/series…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use super::connector::{SyncInput, SyncStarted};
use super::service::{self, points};
use super::snapshot::{SeriesSnapshot, SeriesSnapshotQuery};
use super::{
    Points, PointsDeleted, PointsInput, PointsQuery, PointsRange, PointsWritten, QueryResult,
    Series, SeriesCreate, SeriesInput, SeriesListQuery, SeriesQuery, SeriesSummary,
};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::error::{AppError, ErrorBody};
use crate::extract::{Body, Params};
use crate::space::scope::{Editor, Viewer};

#[utoipa::path(
    operation_id = "list_series",
    get, path = "/api/series", tag = "series", params(SeriesListQuery),
    responses(
        (status = 200, description = "Series by slug (viewer+)", body = Paged<SeriesSummary>),
        (status = 422, description = "`validation` (`topic` = `unknown`, `limit`)", body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<SeriesListQuery>,
) -> Result<Json<Paged<SeriesSummary>>, AppError> {
    Ok(Json(service::list(&state.db, scope.space_id, &q).await?))
}

#[utoipa::path(
    operation_id = "get_series",
    get, path = "/api/series/{slug}", tag = "series", params(("slug" = String, Path)),
    responses((status = 200, description = "The series with its topics, point count and first / \
        last point (viewer+)", body = Series))
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(slug): Path<String>,
) -> Result<Json<Series>, AppError> {
    let s = service::find(&state.db, scope.space_id, &slug).await?;
    Ok(Json(service::view(&state.db, s).await?))
}

#[utoipa::path(
    operation_id = "create_series",
    post, path = "/api/series", tag = "series", request_body = SeriesCreate,
    responses(
        (status = 201, description = "Created (editor+); never changes an existing series",
            body = Series),
        (status = 409, description = "`exists`: a series of that slug exists (nothing changed)",
            body = ErrorBody),
        (status = 422, description = "As `PUT /api/series/{slug}` for a new series",
            body = ErrorBody),
    )
)]
pub async fn create(
    State(state): State<AppState>,
    scope: Editor,
    Body(body): Body<SeriesCreate>,
) -> Result<(StatusCode, Json<Series>), AppError> {
    let (slug, input) = body.split();
    let s = service::create(&state.db, scope.space_id, &slug, input).await?;
    // A chart of this slug may have drawn `unknown series`.
    state.series_changed(scope.space_id);
    Ok((StatusCode::CREATED, Json(s)))
}

#[utoipa::path(
    operation_id = "link_series_topic",
    put, path = "/api/series/{slug}/topics/{topic}", tag = "series",
    params(("slug" = String, Path), ("topic" = String, Path, description = "A topic slug")),
    responses(
        (status = 204, description = "Linked (editor+; already linked: unchanged)"),
        (status = 404, description = "No such series or topic", body = ErrorBody),
        (status = 422, description = "`validation` (`topics` = `too_many`: the series has 100)",
            body = ErrorBody),
    )
)]
pub async fn link_topic(
    State(state): State<AppState>,
    scope: Editor,
    Path((slug, topic)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    service::link(&state.db, scope.space_id, &slug, &topic, true).await?;
    state.snapshots.forget_space(scope.space_id);
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "unlink_series_topic",
    delete, path = "/api/series/{slug}/topics/{topic}", tag = "series",
    params(("slug" = String, Path), ("topic" = String, Path, description = "A topic slug")),
    responses(
        (status = 204, description = "Unlinked (editor+; not linked: unchanged)"),
        (status = 404, description = "No such series or topic", body = ErrorBody),
    )
)]
pub async fn unlink_topic(
    State(state): State<AppState>,
    scope: Editor,
    Path((slug, topic)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    service::link(&state.db, scope.space_id, &slug, &topic, false).await?;
    state.snapshots.forget_space(scope.space_id);
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "upsert_series",
    put, path = "/api/series/{slug}", tag = "series", params(("slug" = String, Path)),
    request_body = SeriesInput,
    responses(
        (status = 200, description = "Updated the fields sent (omitted: kept) (editor+)",
            body = Series),
        (status = 201, description = "Created", body = Series),
        (status = 422, description = "`validation` (`slug` (`reserved`: `snapshot` for a new \
            series), `name` = `required` / `too_long`, \
            `unit` / `description` = `too_long`, `topics` = `unknown` / `too_many`, \
            `connector.params.{name}` = `required` / `invalid` / `unknown`); \
            `too_many_series` (a new series beyond 1000 per space)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Body(body): Body<SeriesInput>,
) -> Result<(StatusCode, Json<Series>), AppError> {
    let (s, created) = service::upsert(&state.db, scope.space_id, &slug, body).await?;
    // A chart shows the series' name and unit.
    state.series_changed(scope.space_id);
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(s)))
}

#[utoipa::path(
    operation_id = "remove_series",
    delete, path = "/api/series/{slug}", tag = "series", params(("slug" = String, Path)),
    responses(
        (status = 204, description = "Deleted with its points and topic links (editor+)"),
        (status = 404, description = "No such series", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, &slug).await?;
    state.series_changed(scope.space_id);
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "get_points",
    get, path = "/api/series/{slug}/points", tag = "series",
    params(("slug" = String, Path), PointsQuery),
    responses(
        (status = 200, description = "The latest `limit` points (or buckets) of the period \
            that have the `field`, oldest first, with their OHLCV (viewer+)", body = Points),
        (status = 422, description = "`validation` (`from` / `to` = `invalid`, `to` = \
            `before_from`, `limit` = `out_of_range`)", body = ErrorBody),
    )
)]
pub async fn get_points(
    State(state): State<AppState>,
    scope: Viewer,
    Path(slug): Path<String>,
    Params(q): Params<PointsQuery>,
) -> Result<Json<Points>, AppError> {
    Ok(Json(
        points::read(&state.db, scope.space_id, &slug, &q).await?,
    ))
}

#[utoipa::path(
    operation_id = "write_points",
    post, path = "/api/series/{slug}/points", tag = "series", params(("slug" = String, Path)),
    request_body = PointsInput,
    responses(
        (status = 200, description = "Upserted by time (editor+)", body = PointsWritten),
        (status = 422, description = "`validation` (`points` = `required` / `too_many`, \
            `points[i].ts` = `invalid`, `points[i].{value,open,high,low,volume}` = \
            `out_of_range`, `points[i].{open,high,low}` = `required` (one of the three sent), \
            `points[i].low` / `.high` = `invalid` (not below / above open and value)); \
            `too_many_points` (the series would hold over 1 000 000)", body = ErrorBody),
    )
)]
pub async fn write_points(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Body(body): Body<PointsInput>,
) -> Result<Json<PointsWritten>, AppError> {
    let r = points::write(&state.db, scope.space_id, &slug, &body).await?;
    // Their charts redraw at once, not after the cache's minute.
    state.series_changed(scope.space_id);
    Ok(Json(r))
}

#[utoipa::path(
    operation_id = "delete_points",
    delete, path = "/api/series/{slug}/points", tag = "series",
    params(("slug" = String, Path), PointsRange),
    responses(
        (status = 200, description = "The points of the period deleted (editor+)",
            body = PointsDeleted),
        (status = 422, description = "`validation` (`from` = `required` (neither bound) / \
            `invalid`, `to` = `invalid` / `before_from`)", body = ErrorBody),
    )
)]
pub async fn delete_points(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Params(q): Params<PointsRange>,
) -> Result<Json<PointsDeleted>, AppError> {
    let r = points::delete(&state.db, scope.space_id, &slug, &q).await?;
    // Their charts redraw at once, not after the cache's minute.
    state.series_changed(scope.space_id);
    Ok(Json(r))
}

#[utoipa::path(
    operation_id = "query_series",
    get, path = "/api/series/{slug}/query", tag = "series",
    params(("slug" = String, Path), SeriesQuery),
    responses(
        (status = 200, description = "One number over the period of a field with the first / \
            last (and for min / max / gap_max the extreme) point it rests on; the gaps of \
            `gap_max` / `gaps` (viewer+)", body = QueryResult),
        (status = 422, description = "`validation` (`from` / `to`, `field` = `invalid` (not \
            `gap_pct` with a gap function), `threshold` = `out_of_range`)", body = ErrorBody),
    )
)]
pub async fn query(
    State(state): State<AppState>,
    scope: Viewer,
    Path(slug): Path<String>,
    Params(q): Params<SeriesQuery>,
) -> Result<Json<QueryResult>, AppError> {
    Ok(Json(
        service::query::query(&state.db, scope.space_id, &slug, &q).await?,
    ))
}

#[utoipa::path(
    operation_id = "series_snapshot",
    get, path = "/api/series/snapshot", tag = "series", params(SeriesSnapshotQuery),
    responses(
        (status = 200, description = "≤ 200 series by slug summed up (`total`: all that matched): last value, changes \
            1d / 1m / 1y / 5y (`%` series: percentage points and the date of the last \
            change), 52-week range, volume against its 3-month average, the last month's \
            largest gap, `polarity` (whether a rise is good); `pinned=true`: only pinned series; `spark=true`: weekly closes \
            of 52 weeks per row; served from a per-process cache for up to 10 minutes, \
            dropped by any series or topic write of the space (viewer+)", body = SeriesSnapshot),
        (status = 422, description = "`validation` (`topic` = `unknown`, `series` = `unknown` \
            / `too_many`)", body = ErrorBody),
    )
)]
pub async fn snapshot(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<SeriesSnapshotQuery>,
) -> Result<Json<std::sync::Arc<SeriesSnapshot>>, AppError> {
    // A cached snapshot is shared, never copied (serde's `rc`).
    Ok(Json(
        service::snapshot::snapshot(&state.db, &state.snapshots, scope.space_id, &q).await?,
    ))
}

#[utoipa::path(
    operation_id = "sync_series",
    post, path = "/api/series/{slug}/sync", tag = "series", params(("slug" = String, Path)),
    request_body = SyncInput,
    responses(
        (status = 202, description = "Started in the background (editor+): the last 10 days, \
            or 10 years with `backfill`; `GET /api/series/{slug}` shows the outcome (`sync`)",
            body = SyncStarted),
        (status = 404, description = "No such series", body = ErrorBody),
        (status = 409, description = "`sync_in_progress`: a run holds the series",
            body = ErrorBody),
        (status = 422, description = "`connector_required`: the series has no connector",
            body = ErrorBody),
    )
)]
pub async fn sync(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Body(body): Body<SyncInput>,
) -> Result<(StatusCode, Json<SyncStarted>), AppError> {
    let backfill = body.backfill.unwrap_or(false);
    let started = super::sync::start(&state, scope.space_id, &slug, backfill).await?;
    Ok((StatusCode::ACCEPTED, Json(started)))
}
