//! `/api/analyses…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;

use super::{AnalysesQuery, AnalysisInput, AnalysisSummary, AnalysisView, service};
use crate::app::AppState;
use crate::domain::paging::Paged;
use crate::domain::tags::Saved;
use crate::error::{AppError, ErrorBody};
use crate::extract::{Body, Params};
use crate::space::scope::{Editor, Viewer};

#[utoipa::path(
    operation_id = "upsert_analysis",
    put, path = "/api/analyses/{slug}", tag = "analyses", params(("slug" = String, Path)),
    request_body = AnalysisInput,
    responses(
        (status = 200, description = "Updated the fields and link sets sent (omitted: kept, \
            `null`: cleared); `created_at` kept; `warnings` \
            names each dropped unknown tag and each internal link that does not resolve \
            (`link_unknown`) (editor+)", body = Saved<AnalysisView>),
        (status = 201, description = "Created", body = Saved<AnalysisView>),
        (status = 409, description = "`supersede_cycle`", body = ErrorBody),
        (status = 422, description = "`validation` (`slug`; `title` / `body` / `relevance` / \
            `impact` / `confidence` = `required` (a new analysis, or `null`); `summary`, `body`, \
            `status`, `supersedes` = `self` / `unknown`, `tags` (`too_many`: > 20 kept or > 100 \
            sent), `keywords` (`invalid` (blank), `too_long` (> 60), `too_many`: > 30 distinct \
            or > 100 sent), `topics` = `required` / `unknown` / `too_many` (> 100), `sources` = \
            `too_many` (> 200), `sources[i].url` = `invalid` / `too_long` (> 2048 bytes), \
            `news` = `unknown` / `too_many` (> 200))", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Body(body): Body<AnalysisInput>,
) -> Result<(StatusCode, Json<Saved<AnalysisView>>), AppError> {
    let (a, created, warnings) = service::upsert(&state.db, scope.space_id, &slug, body).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let item = service::view(&state.db, a).await?;
    Ok((status, Json(Saved { item, warnings })))
}

#[utoipa::path(
    operation_id = "get_analysis",
    get, path = "/api/analyses/{slug}", tag = "analyses", params(("slug" = String, Path)),
    responses((status = 200, description = "With topics, sources (+ the relevance of their \
        domain), news, supersede links, backlinks and linked news (viewer+)", body = AnalysisView))
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(slug): Path<String>,
) -> Result<Json<AnalysisView>, AppError> {
    let a = service::find(&state.db, scope.space_id, &slug)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(Json(service::view(&state.db, a).await?))
}

#[utoipa::path(
    operation_id = "list_analyses",
    get, path = "/api/analyses", tag = "analyses", params(AnalysesQuery),
    responses(
        (status = 200, description = "Newest update first (viewer+)",
            body = Paged<AnalysisSummary>),
        (status = 422, description = "`validation` (`limit`, `topic` / `tag` = `unknown`)",
            body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<AnalysesQuery>,
) -> Result<Json<Paged<AnalysisSummary>>, AppError> {
    Ok(Json(service::list(&state.db, scope.space_id, &q).await?))
}

#[utoipa::path(
    operation_id = "remove_analysis",
    delete, path = "/api/analyses/{slug}", tag = "analyses", params(("slug" = String, Path)),
    responses((status = 204, description = "Deleted; the analysis it superseded becomes active \
        again unless another non-retracted analysis supersedes it (editor+)"))
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
) -> Result<StatusCode, AppError> {
    service::delete(&state.db, scope.space_id, &slug).await?;
    Ok(StatusCode::NO_CONTENT)
}
