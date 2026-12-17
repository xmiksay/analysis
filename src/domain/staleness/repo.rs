//! The staleness query and the count of untriaged news.

use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, PaginatorTrait, QueryFilter,
};
use uuid::Uuid;

use crate::domain::kinds::{NewsStatus, PageKind};
use crate::entity::news;
use crate::repo_util::Sql;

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

/// Every page and review of the space (`topic: None`) or of one topic.
pub async fn rows(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic: Option<Uuid>,
) -> anyhow::Result<Vec<Row>> {
    let mut q = Sql::new(QUERY);
    q.bind(space_id);
    q.bind(topic);
    q.all(db).await
}

/// The number of `new` (untriaged) news items of the space.
pub async fn new_news(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    news::Entity::find()
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::Status.eq(NewsStatus::New))
        .count(db)
        .await
}
