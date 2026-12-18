//! `/api/news…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use serde::Deserialize;
use utoipa::ToSchema;

use super::{NewsInput, NewsQuery, NewsSummary, NewsView, TriageInput, service};
use crate::app::AppState;
use crate::domain::kinds::NewsStatus;
use crate::domain::paging::Paged;
use crate::domain::tags::Saved;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body, Params};
use crate::space::scope::{Editor, Viewer};

#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SetStatus {
    /// `ignored`, or `new` to restore an ignored item.
    pub status: NewsStatus,
}

#[utoipa::path(
    operation_id = "upsert_news",
    put, path = "/api/news", tag = "news", request_body = NewsInput,
    responses(
        (status = 200, description = "Updated the item of the same canonical URL: the fields \
            sent (omitted: kept, `null`: cleared); `warnings` names each dropped unknown tag \
            and each internal link that does not resolve (`link_unknown`) (editor+)", body = Saved<NewsView>),
        (status = 201, description = "Created (`ignored` when the space ignores its domain)",
            body = Saved<NewsView>),
        (status = 422, description = "`validation` (`url` = `invalid` / `too_long` (> 2048 \
            bytes), `guid` = `too_long` (> 1024 bytes), `title` (`required` for a new item), \
            `summary`, `article_markdown`, \
            `tags` = `too_many` (> 20 kept or > 100 sent))", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Body(body): Body<NewsInput>,
) -> Result<(StatusCode, Json<Saved<NewsView>>), AppError> {
    let (n, created, warnings) = service::upsert(&state.db, scope.space_id, body).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let item = service::view(&state.db, n).await?;
    Ok((status, Json(Saved { item, warnings })))
}

#[utoipa::path(
    operation_id = "list_news",
    get, path = "/api/news", tag = "news", params(NewsQuery),
    responses(
        (status = 200, description = "Newest first (viewer+)", body = Paged<NewsSummary>),
        (status = 422, description = "`validation` (`limit`, `topic` / `tag` / `feed` = \
            `unknown`, `domain` = `invalid`)", body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(f): Params<NewsQuery>,
) -> Result<Json<Paged<NewsSummary>>, AppError> {
    Ok(Json(service::list(&state.db, scope.space_id, &f).await?))
}

#[utoipa::path(
    operation_id = "get_news",
    get, path = "/api/news/{id}", tag = "news", params(("id" = Uuid, Path)),
    responses((status = 200, description = "With the article, topics and analyses (viewer+)",
        body = NewsView))
)]
pub async fn get(
    State(state): State<AppState>,
    scope: Viewer,
    Path(id): Path<String>,
) -> Result<Json<NewsView>, AppError> {
    let n = service::find(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(Json(service::view(&state.db, n).await?))
}

#[utoipa::path(
    operation_id = "remove_news",
    delete, path = "/api/news/{id}", tag = "news", params(("id" = Uuid, Path)),
    responses((status = 204, description = "Deleted with its links (editor+)"))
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
    operation_id = "triage_news",
    put, path = "/api/news/{id}/topics", tag = "news", params(("id" = Uuid, Path)),
    request_body = TriageInput,
    responses(
        (status = 200, description = "Links, tags and status as sent (omitted: kept); without \
            `status`, a `new` item linked to topics becomes `triaged`; `warnings` names each \
            dropped unknown tag (editor+)", body = Saved<NewsView>),
        (status = 409, description = "`status`: `news_analyzed` (cannot ignore), \
            `news_not_ignored` (nothing to restore)", body = ErrorBody),
        (status = 422, description = "`validation` (`topics` = `unknown` / `too_many` (> 100), \
            `tags` = `too_many`, `status` = `invalid`)", body = ErrorBody),
    )
)]
pub async fn set_topics(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
    Body(body): Body<TriageInput>,
) -> Result<Json<Saved<NewsView>>, AppError> {
    let (n, warnings) = service::triage(&state.db, scope.space_id, extract::id(&id)?, body).await?;
    let item = service::view(&state.db, n).await?;
    Ok(Json(Saved { item, warnings }))
}

#[utoipa::path(
    operation_id = "set_news_status",
    put, path = "/api/news/{id}/status", tag = "news", params(("id" = Uuid, Path)),
    request_body = SetStatus,
    responses(
        (status = 200, description = "`ignored`; or `new`: restored (to `triaged` when it has \
            topics) (editor+). The same as the triage with only `status`", body = NewsView),
        (status = 409, description = "`news_analyzed` (cannot ignore), `news_not_ignored` \
            (nothing to restore)", body = ErrorBody),
        (status = 422, description = "`validation` (`status`: only `ignored` / `new`)",
            body = ErrorBody),
    )
)]
pub async fn set_status(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
    Body(body): Body<SetStatus>,
) -> Result<Json<NewsView>, AppError> {
    let input = TriageInput {
        status: Some(body.status),
        ..TriageInput::default()
    };
    let (n, _) = service::triage(&state.db, scope.space_id, extract::id(&id)?, input).await?;
    Ok(Json(service::view(&state.db, n).await?))
}

#[utoipa::path(
    operation_id = "refetch_article",
    post, path = "/api/news/{id}/refetch", tag = "news", params(("id" = Uuid, Path)),
    responses(
        (status = 200, description = "The article is `pending` again; the article worker \
            fetches it shortly (editor+)", body = NewsView),
        (status = 409, description = "`news_ignored` (restore the item first)", body = ErrorBody),
    )
)]
pub async fn refetch(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
) -> Result<Json<NewsView>, AppError> {
    let n = service::refetch(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(Json(service::view(&state.db, n).await?))
}
