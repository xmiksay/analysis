//! `/api/news…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{NewsInput, NewsView};
use crate::app::AppState;
use crate::domain::kinds::{ArticleStatus, NewsStatus};
use crate::domain::sql::{self, Page, Paged, Sql};
use crate::domain::tags::{self, Saved};
use crate::domain::topics;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body, Params};
use crate::space::scope::{Editor, Viewer};

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct NewsQuery {
    pub status: Option<NewsStatus>,
    /// Topic slug: items linked to it or any of its descendants.
    pub topic: Option<String>,
    /// Tag slug (it must exist in the space).
    pub tag: Option<String>,
    /// `published_at` (else `created_at`) ≥ since.
    pub since: Option<DateTime<Utc>>,
    /// `published_at` (else `created_at`) ≤ until.
    pub until: Option<DateTime<Utc>>,
    /// Full-text query (web search syntax, diacritics-insensitive).
    pub q: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

/// A list item: no article text.
#[derive(Debug, Serialize, ToSchema, FromQueryResult)]
pub struct NewsSummary {
    pub id: Uuid,
    pub url: String,
    pub domain: String,
    pub title: String,
    pub summary: String,
    pub published_at: Option<DateTime<Utc>>,
    pub status: NewsStatus,
    pub article_status: ArticleStatus,
    /// Slugs of the existing tags (details: `GET /api/tags`).
    pub tags: Vec<String>,
    pub topics: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetTopics {
    /// Topic slugs; replaces the links (empty: none).
    pub topics: Vec<String>,
    /// Tag slugs, replacing the item's tags (unknown ones dropped with a
    /// warning); omitted: kept.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetStatus {
    /// `ignored`, or `new` to restore an ignored item.
    pub status: NewsStatus,
}

#[utoipa::path(
    operation_id = "upsert_news",
    put, path = "/api/news", tag = "news", request_body = NewsInput,
    responses(
        (status = 200, description = "Updated the item of the same canonical URL; `warnings` \
            names each dropped unknown tag (editor+)", body = Saved<NewsView>),
        (status = 201, description = "Created (`ignored` when the space ignores its domain)",
            body = Saved<NewsView>),
        (status = 422, description = "`validation` (`url` = `invalid` / `too_long` (> 2048 \
            bytes), `guid` = `too_long` (> 1024 bytes), `title`, `summary`, `article_markdown`, \
            `tags` = `too_many` (> 20 kept or > 100 sent))", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Body(body): Body<NewsInput>,
) -> Result<(StatusCode, Json<Saved<NewsView>>), AppError> {
    let (n, created, warnings) = super::upsert(&state.db, scope.space_id, body).await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let item = super::view(&state.db, n).await?;
    Ok((status, Json(Saved { item, warnings })))
}

#[utoipa::path(
    operation_id = "list_news",
    get, path = "/api/news", tag = "news", params(NewsQuery),
    responses(
        (status = 200, description = "Newest first (viewer+)", body = Paged<NewsSummary>),
        (status = 422, description = "`validation` (`limit`, `topic` / `tag` = `unknown`)",
            body = ErrorBody),
    )
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
    Params(f): Params<NewsQuery>,
) -> Result<Json<Paged<NewsSummary>>, AppError> {
    let page = Page::new(f.limit, f.offset)?;
    let mut q = Sql::new("");
    let s = q.bind(scope.space_id);
    let mut cond = format!("n.space_id = {s}");
    if let Some(st) = f.status {
        cond += &format!(" AND n.status = {}", q.bind(st));
    }
    if let Some(slug) = &f.topic {
        let t = topics::by_slugs(
            &state.db,
            scope.space_id,
            "topic",
            std::slice::from_ref(slug),
        )
        .await?;
        let id = q.bind(t.first().map(|t| t.id));
        cond += &format!(
            " AND EXISTS (SELECT 1 FROM news_topics l WHERE l.space_id = {s} AND l.news_id = n.id \
             AND l.topic_id IN {})",
            sql::subtree(&s, &id)
        );
    }
    if let Some(tag) = &f.tag {
        let t = tags::filter(&state.db, scope.space_id, tag).await?;
        cond += &format!(" AND n.tags @> ARRAY[{}]::text[]", q.bind(t));
    }
    if let Some(since) = f.since {
        cond += &format!(
            " AND coalesce(n.published_at, n.created_at) >= {}",
            q.bind(since)
        );
    }
    if let Some(until) = f.until {
        cond += &format!(
            " AND coalesce(n.published_at, n.created_at) <= {}",
            q.bind(until)
        );
    }
    if let Some(text) = f.q.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        cond += &format!(
            " AND n.tsv @@ websearch_to_tsquery('simple', fts_unaccent({}))",
            q.bind(text)
        );
    }
    let mut count = q.clone();
    count.push(&format!("SELECT count(*) FROM news n WHERE {cond}"));
    q.push(&format!(
        "SELECT n.id, n.url, n.domain, n.title, n.summary, n.published_at, n.status, \
         n.article_status, {} AS tags, n.created_at, n.updated_at, \
         ARRAY(SELECT t.slug FROM news_topics l JOIN topics t ON t.id = l.topic_id \
         WHERE l.space_id = {s} AND l.news_id = n.id ORDER BY t.slug) AS topics \
         FROM news n WHERE {cond} \
         ORDER BY coalesce(n.published_at, n.created_at) DESC, n.id",
        tags::live_slugs("n.tags", &s)
    ));
    page.apply(&mut q);
    Ok(Json(Paged {
        total: count.count(&state.db).await?,
        items: q.all(&state.db).await?,
    }))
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
    let n = super::find(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(Json(super::view(&state.db, n).await?))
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
    super::delete(&state.db, scope.space_id, extract::id(&id)?).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[utoipa::path(
    operation_id = "triage_news",
    put, path = "/api/news/{id}/topics", tag = "news", params(("id" = Uuid, Path)),
    request_body = SetTopics,
    responses(
        (status = 200, description = "Links (and tags, when sent) replaced; a `new` item with \
            topics becomes `triaged`; `warnings` names each dropped unknown tag (editor+)",
            body = Saved<NewsView>),
        (status = 422, description = "`validation` (`topics` = `unknown` / `too_many` (> 100), \
            `tags` = `too_many`)", body = ErrorBody),
    )
)]
pub async fn set_topics(
    State(state): State<AppState>,
    scope: Editor,
    Path(id): Path<String>,
    Body(body): Body<SetTopics>,
) -> Result<Json<Saved<NewsView>>, AppError> {
    let (n, warnings) = super::set_topics(
        &state.db,
        scope.space_id,
        extract::id(&id)?,
        &body.topics,
        body.tags.as_deref(),
    )
    .await?;
    let item = super::view(&state.db, n).await?;
    Ok(Json(Saved { item, warnings }))
}

#[utoipa::path(
    operation_id = "set_news_status",
    put, path = "/api/news/{id}/status", tag = "news", params(("id" = Uuid, Path)),
    request_body = SetStatus,
    responses(
        (status = 200, description = "`ignored`; or `new`: restored (to `triaged` when it has \
            topics) (editor+)", body = NewsView),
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
    let n = super::set_status(&state.db, scope.space_id, extract::id(&id)?, body.status).await?;
    Ok(Json(super::view(&state.db, n).await?))
}
