//! `/api/topics…`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde::Serialize;
use utoipa::ToSchema;

use super::{Topic, TopicInput};
use crate::app::AppState;
use crate::domain::kinds::PageKind;
use crate::domain::sql::Paged;
use crate::domain::staleness;
use crate::domain::tags::{Lookup, Saved, TagRef};
use crate::entity::page;
use crate::error::{AppError, ErrorBody};
use crate::extract::Body;
use crate::space::scope::{Editor, Viewer};

#[derive(Debug, Serialize, ToSchema)]
pub struct PageSummary {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub position: i32,
    pub tags: Vec<TagRef>,
    /// When the current version was written.
    pub updated_at: DateTime<Utc>,
    pub stale: bool,
    pub newer_analyses: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReviewState {
    /// `false`: never written (then stale as soon as an active analysis exists).
    pub exists: bool,
    pub summary: Option<String>,
    /// Empty when never written.
    pub tags: Vec<TagRef>,
    pub updated_at: Option<DateTime<Utc>>,
    pub stale: bool,
    pub newer_analyses: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TopicDetail {
    pub topic: Topic,
    /// Slugs of the direct subtopics.
    pub children: Vec<String>,
    /// Overview pages by position.
    pub pages: Vec<PageSummary>,
    pub review: ReviewState,
}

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
    let all = super::all(&state.db, scope.space_id).await?;
    let tags = Lookup::all(&state.db, scope.space_id).await?;
    let items = super::views(&all, &all, &tags);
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
    let db = &state.db;
    let t = super::find(db, scope.space_id, &slug).await?;
    let all = super::all(db, scope.space_id).await?;
    let tags = Lookup::all(db, scope.space_id).await?;
    let rows = staleness::rows(db, scope.space_id, Some(t.id)).await?;
    let newer = |id: Option<uuid::Uuid>, kind: PageKind| {
        rows.iter()
            .find(|r| r.kind == kind && (kind == PageKind::Review || r.page_id == id))
            .map_or(0, |r| r.newer_analyses)
    };
    let stored = page::Entity::find()
        .filter(page::Column::SpaceId.eq(scope.space_id))
        .filter(page::Column::TopicId.eq(t.id))
        .order_by_asc(page::Column::Position)
        .order_by_asc(page::Column::Slug)
        .all(db)
        .await?;
    let mut pages = Vec::new();
    let mut review = None;
    for p in stored {
        let n = newer(Some(p.id), p.kind);
        match (p.kind, p.slug, p.title) {
            (PageKind::Page, Some(slug), Some(title)) => pages.push(PageSummary {
                slug,
                title,
                summary: p.summary,
                position: p.position,
                tags: tags.refs(&p.tags),
                updated_at: p.version_at,
                stale: staleness::is_stale(n),
                newer_analyses: n,
            }),
            _ => review = Some((p.summary, p.version_at, tags.refs(&p.tags))),
        }
    }
    let n = newer(None, PageKind::Review);
    let (summary, updated_at, review_tags) = match review {
        Some((s, at, t)) => (Some(s), Some(at), t),
        None => (None, None, Vec::new()),
    };
    let review = ReviewState {
        exists: summary.is_some(),
        summary,
        tags: review_tags,
        updated_at,
        stale: staleness::is_stale(n),
        newer_analyses: n,
    };
    let children = all
        .iter()
        .filter(|c| c.parent_id == Some(t.id))
        .map(|c| c.slug.clone())
        .collect();
    let topic = super::views(std::slice::from_ref(&t), &all, &tags)
        .pop()
        .ok_or_else(|| anyhow::anyhow!("topic view"))?;
    Ok(Json(TopicDetail {
        topic,
        children,
        pages,
        review,
    }))
}

#[utoipa::path(
    operation_id = "upsert_topic",
    put, path = "/api/topics/{slug}", tag = "topics", params(("slug" = String, Path)),
    request_body = TopicInput,
    responses(
        (status = 200, description = "Replaced; `warnings` names each dropped unknown tag \
            (editor+)", body = Saved<Topic>),
        (status = 201, description = "Created", body = Saved<Topic>),
        (status = 409, description = "`topic_cycle`: the parent is the topic or below it",
            body = ErrorBody),
        (status = 422, description = "`validation` (`slug`, `title`, `description`, `parent` = \
            `unknown` / `too_deep`, `tags` = `too_many`)", body = ErrorBody),
    )
)]
pub async fn put(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
    Body(body): Body<TopicInput>,
) -> Result<(StatusCode, Json<Saved<Topic>>), AppError> {
    let (t, created, warnings) = super::upsert(&state.db, scope.space_id, &slug, body).await?;
    let all = super::all(&state.db, scope.space_id).await?;
    let tags = Lookup::of(&state.db, scope.space_id, &t.tags).await?;
    let item = super::views(std::slice::from_ref(&t), &all, &tags)
        .pop()
        .ok_or_else(|| anyhow::anyhow!("topic view"))?;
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
        (status = 204, description = "Deleted with its links, overrides, overview pages and \
            review; never the linked news / analyses (editor+)"),
        (status = 409, description = "`topic_has_children`", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: Editor,
    Path(slug): Path<String>,
) -> Result<StatusCode, AppError> {
    super::delete(&state.db, scope.space_id, &slug).await?;
    Ok(StatusCode::NO_CONTENT)
}
