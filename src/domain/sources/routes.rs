//! `/api/sources…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use utoipa::IntoParams;

use super::{RefetchQueued, SourceInput, SourceView, service};
use crate::app::AppState;
use crate::domain::kinds::SourceRelevance;
use crate::domain::paging::{Page, Paged};
use crate::error::{AppError, ErrorBody};
use crate::extract::{Body, Params};
use crate::space::scope::{Editor, Viewer};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Only records of this relevance.
    pub relevance: Option<SourceRelevance>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

#[utoipa::path(
    operation_id = "list_sources",
    get, path = "/api/sources", tag = "sources", params(ListQuery),
    responses((status = 200, description = "Stored records by domain (viewer+)",
        body = Paged<SourceView>))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<ListQuery>,
) -> Result<Json<Paged<SourceView>>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    Ok(Json(
        service::list(&state.db, scope.space_id, q.relevance, page).await?,
    ))
}

#[utoipa::path(
    operation_id = "get_source",
    get, path = "/api/sources/{domain}", tag = "sources",
    params(("domain" = String, Path)),
    responses(
        (status = 200, description = "The record of exactly this domain, or its defaults \
            (`configured: false`) (viewer+)", body = SourceView),
        (status = 404, description = "Not a valid domain", body = ErrorBody),
    )
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(raw): Path<String>,
) -> Result<Json<SourceView>, AppError> {
    Ok(Json(service::get(&state.db, scope.space_id, &raw).await?))
}

#[utoipa::path(
    operation_id = "put_source",
    put, path = "/api/sources/{domain}", tag = "sources",
    params(("domain" = String, Path)), request_body = SourceInput,
    responses(
        (status = 200, description = "Updated the fields sent (omitted: kept, `null`: the \
            default; editor+)", body = SourceView),
        (status = 201, description = "Created", body = SourceView),
        (status = 422, description = "`validation` (`domain` = `invalid`; `include` / \
            `exclude` = `too_many`; `include[i]` / `exclude[i]` = `too_long` / \
            `invalid_selector`; `user_agent` / `accept_language` = `too_long` / `invalid`); \
            `too_many_sources` (a new record beyond 500 per space)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(raw): Path<String>,
    Body(body): Body<SourceInput>,
) -> Result<(StatusCode, Json<SourceView>), AppError> {
    let (s, created) = service::put(&state.db, scope.space_id, &raw, body).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(s.into())))
}

#[utoipa::path(
    operation_id = "remove_source",
    delete, path = "/api/sources/{domain}", tag = "sources",
    params(("domain" = String, Path)),
    responses(
        (status = 204, description = "Removed: the domain has the defaults again (editor+)"),
        (status = 404, description = "No record", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(raw): Path<String>,
) -> Result<StatusCode, AppError> {
    service::remove(&state.db, scope.space_id, &raw).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "refetch_source_articles",
    post, path = "/api/sources/{domain}/refetch", tag = "sources",
    params(("domain" = String, Path)),
    responses(
        (status = 200, description = "The articles of every non-ignored news item of exactly \
            this domain are `pending` again (editor+)", body = RefetchQueued),
        (status = 404, description = "Not a valid domain", body = ErrorBody),
        (status = 409, description = "`fetch_disabled` (`fetch_articles = false` or \
            relevance `ignore`)", body = ErrorBody),
    )
)]
pub async fn refetch(
    State(state): State<AppState>,
    scope: Editor,
    Path(raw): Path<String>,
) -> Result<Json<RefetchQueued>, AppError> {
    let count = service::refetch(&state.db, scope.space_id, &raw).await?;
    Ok(Json(RefetchQueued { count }))
}
