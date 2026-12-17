//! `/api/source-relevance…` and `/api/topics/{slug}/source-relevance…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};

use super::{DomainRelevance, EffectiveRelevance, service};
use crate::app::AppState;
use crate::domain::kinds::SourceRelevance;
use crate::domain::paging::{Page, Paged};
use crate::error::{AppError, ErrorBody};
use crate::extract::{Body, Params};
use crate::space::scope::{Editor, Viewer};

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetRelevance {
    pub relevance: SourceRelevance,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EffectiveQuery {
    /// A host name (normalized like the stored domains).
    pub domain: String,
    /// Topic slug; omitted: the space default only.
    pub topic: Option<String>,
}

#[utoipa::path(
    operation_id = "list_source_relevance",
    get, path = "/api/source-relevance", tag = "source relevance", params(ListQuery),
    responses((status = 200, description = "Space defaults by domain (viewer+)",
        body = Paged<DomainRelevance>))
)]
pub async fn list_defaults(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<ListQuery>,
) -> Result<Json<Paged<DomainRelevance>>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    Ok(Json(
        service::list_defaults(&state.db, scope.space_id, page).await?,
    ))
}

#[utoipa::path(
    operation_id = "set_source_relevance",
    put, path = "/api/source-relevance/{domain}", tag = "source relevance",
    params(("domain" = String, Path)), request_body = SetRelevance,
    responses(
        (status = 200, description = "Space default set (editor+)", body = DomainRelevance),
        (status = 422, description = "`validation` (`domain`)", body = ErrorBody),
    )
)]
pub async fn set_default(
    State(state): State<AppState>,
    scope: Editor,
    Path(raw): Path<String>,
    Body(body): Body<SetRelevance>,
) -> Result<Json<DomainRelevance>, AppError> {
    let domain = super::domain(&raw)?;
    let r = service::set_default(&state.db, scope.space_id, &domain, body.relevance).await?;
    Ok(Json(DomainRelevance::from(r)))
}

#[utoipa::path(
    operation_id = "remove_source_relevance",
    delete, path = "/api/source-relevance/{domain}", tag = "source relevance",
    params(("domain" = String, Path)),
    responses((status = 204, description = "Space default removed (editor+)"))
)]
pub async fn remove_default(
    State(state): State<AppState>,
    scope: Editor,
    Path(raw): Path<String>,
) -> Result<StatusCode, AppError> {
    service::remove_default(&state.db, scope.space_id, &raw).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "list_topic_source_relevance",
    get, path = "/api/topics/{slug}/source-relevance", tag = "source relevance",
    params(("slug" = String, Path), ListQuery),
    responses((status = 200, description = "Overrides of this topic only (viewer+)",
        body = Paged<DomainRelevance>))
)]
pub async fn list_overrides(
    State(state): State<AppState>,
    scope: Viewer,
    Path(slug): Path<String>,
    Params(q): Params<ListQuery>,
) -> Result<Json<Paged<DomainRelevance>>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    Ok(Json(
        service::list_overrides(&state.db, scope.space_id, &slug, page).await?,
    ))
}

#[utoipa::path(
    operation_id = "set_topic_source_relevance",
    put, path = "/api/topics/{slug}/source-relevance/{domain}", tag = "source relevance",
    params(("slug" = String, Path), ("domain" = String, Path)), request_body = SetRelevance,
    responses(
        (status = 200, description = "Topic override set (editor+)", body = DomainRelevance),
        (status = 422, description = "`validation` (`domain`)", body = ErrorBody),
    )
)]
pub async fn set_override(
    State(state): State<AppState>,
    scope: Editor,
    Path((slug, raw)): Path<(String, String)>,
    Body(body): Body<SetRelevance>,
) -> Result<Json<DomainRelevance>, AppError> {
    let domain = super::domain(&raw)?;
    let r =
        service::set_override(&state.db, scope.space_id, &slug, &domain, body.relevance).await?;
    Ok(Json(DomainRelevance::from(r)))
}

#[utoipa::path(
    operation_id = "remove_topic_source_relevance",
    delete, path = "/api/topics/{slug}/source-relevance/{domain}", tag = "source relevance",
    params(("slug" = String, Path), ("domain" = String, Path)),
    responses((status = 204, description = "Topic override removed (editor+)"))
)]
pub async fn remove_override(
    State(state): State<AppState>,
    scope: Editor,
    Path((slug, raw)): Path<(String, String)>,
) -> Result<StatusCode, AppError> {
    service::remove_override(&state.db, scope.space_id, &slug, &raw).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "effective_source_relevance",
    get, path = "/api/source-relevance/effective", tag = "source relevance",
    params(EffectiveQuery),
    responses(
        (status = 200, description = "Effective relevance of a domain (viewer+)",
            body = EffectiveRelevance),
        (status = 422, description = "`validation` (`domain`)", body = ErrorBody),
    )
)]
pub async fn effective(
    State(state): State<AppState>,
    scope: Viewer,
    Params(q): Params<EffectiveQuery>,
) -> Result<Json<EffectiveRelevance>, AppError> {
    let e = service::effective(&state.db, scope.space_id, &q.domain, q.topic.as_deref()).await?;
    Ok(Json(e))
}
