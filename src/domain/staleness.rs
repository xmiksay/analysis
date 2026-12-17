//! Staleness of overview pages and reviews, and the agent's work queue.
//!
//! A page / review is stale when an `active` analysis linked to its topic or
//! any descendant was updated after the current version was written; a topic
//! without a review is stale as soon as such an analysis exists. One SQL query
//! counts those analyses (`newer_analyses`) for every page and review of a
//! space, or of one topic: a join + `GROUP BY` (hash join on the topic), not a
//! count per page, so the work queue stays linear in pages + analyses.

use axum::Json;
use axum::extract::State;
use sea_orm::{
    ColumnTrait, ConnectionTrait, EntityTrait, FromQueryResult, PaginatorTrait, QueryFilter,
};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::domain::kinds::{NewsStatus, PageKind};
use crate::domain::sql::Sql;
use crate::entity::news;
use crate::error::AppError;
use crate::space::scope::Viewer;

const QUERY: &str = "
WITH RECURSIVE roots AS (
    SELECT id FROM topics WHERE space_id = $1 AND ($2::uuid IS NULL OR id = $2)
), sub(root, id) AS (
    SELECT id, id FROM roots
    UNION ALL
    SELECT sub.root, t.id FROM topics t JOIN sub ON t.parent_id = sub.id WHERE t.space_id = $1
), active AS (
    SELECT DISTINCT sub.root, a.id, a.updated_at
    FROM sub
    JOIN analysis_topics l ON l.space_id = $1 AND l.topic_id = sub.id
    JOIN analyses a ON a.space_id = $1 AND a.id = l.analysis_id AND a.status = 'active'
), targets AS (
    SELECT p.topic_id, p.id AS page_id, p.kind, p.slug AS page_slug, p.version_at
    FROM pages p WHERE p.space_id = $1 AND p.topic_id IN (SELECT id FROM roots)
    UNION ALL
    SELECT r.id, NULL, 'review', NULL, NULL FROM roots r
    WHERE NOT EXISTS (SELECT 1 FROM pages p WHERE p.space_id = $1 AND p.topic_id = r.id
        AND p.kind = 'review')
)
SELECT tg.topic_id, t.slug AS topic_slug, tg.page_id, tg.kind, tg.page_slug,
    count(x.id) AS newer_analyses
FROM targets tg
JOIN topics t ON t.id = tg.topic_id
LEFT JOIN active x ON x.root = tg.topic_id
    AND (tg.version_at IS NULL OR x.updated_at > tg.version_at)
GROUP BY tg.topic_id, t.slug, tg.page_id, tg.kind, tg.page_slug
ORDER BY t.slug, tg.kind, tg.page_slug";

/// One page or review (`page_id: None`: a review not written yet).
#[derive(Debug, FromQueryResult)]
pub struct Row {
    pub topic_id: Uuid,
    pub topic_slug: String,
    pub page_id: Option<Uuid>,
    pub kind: PageKind,
    pub page_slug: Option<String>,
    pub newer_analyses: i64,
}

impl Row {
    pub fn stale(&self) -> bool {
        is_stale(self.newer_analyses)
    }
}

pub fn is_stale(newer_analyses: i64) -> bool {
    newer_analyses > 0
}

/// Every page and review of the space (`topic: None`) or of one topic.
pub async fn rows(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic: Option<Uuid>,
) -> Result<Vec<Row>, AppError> {
    let mut q = Sql::new(QUERY);
    q.bind(space_id);
    q.bind(topic);
    Ok(q.all(db).await?)
}

/// `(stale, newer_analyses)` of one page (`None`: the topic's review).
pub async fn of(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    page_id: Option<Uuid>,
) -> Result<(bool, i64), AppError> {
    let rows = rows(db, space_id, Some(topic_id)).await?;
    let n = rows
        .iter()
        .find(|r| match page_id {
            Some(id) => r.page_id == Some(id),
            None => r.kind == PageKind::Review,
        })
        .map_or(0, |r| r.newer_analyses);
    Ok((is_stale(n), n))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct StaleItem {
    pub topic: String,
    pub kind: PageKind,
    /// The overview page's slug (`null` for the review).
    pub page: Option<String>,
    /// `false` for a review that was never written.
    pub exists: bool,
    pub newer_analyses: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct WorkQueue {
    /// Stale overview pages and reviews, by topic slug.
    pub stale: Vec<StaleItem>,
    /// News waiting for triage (status `new`).
    pub new_news: u64,
}

pub async fn work_queue(db: &impl ConnectionTrait, space_id: Uuid) -> Result<WorkQueue, AppError> {
    let stale = rows(db, space_id, None)
        .await?
        .into_iter()
        .filter(Row::stale)
        .map(|r| StaleItem {
            topic: r.topic_slug,
            kind: r.kind,
            page: r.page_slug,
            exists: r.page_id.is_some(),
            newer_analyses: r.newer_analyses,
        })
        .collect();
    let new_news = news::Entity::find()
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::Status.eq(NewsStatus::New))
        .count(db)
        .await?;
    Ok(WorkQueue { stale, new_news })
}

#[utoipa::path(
    operation_id = "work_queue",
    get, path = "/api/work-queue", tag = "work queue",
    responses((status = 200, description = "Stale pages / reviews and untriaged news (viewer+)",
        body = WorkQueue))
)]
pub async fn get_work_queue(
    State(state): State<AppState>,
    scope: Viewer,
) -> Result<Json<WorkQueue>, AppError> {
    Ok(Json(work_queue(&state.db, scope.space_id).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stale_when_a_newer_active_analysis_exists() {
        assert!(!is_stale(0));
        assert!(is_stale(1));
    }
}
