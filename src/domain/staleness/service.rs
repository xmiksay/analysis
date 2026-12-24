//! Staleness of pages and reviews, and the work queue.

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::repo::{self, Row};
use super::{StaleItem, WorkQueue, is_stale};
use crate::domain::kinds::PageKind;
use crate::error::AppError;

/// Every page and review of the space (`topic: None`) or of one topic.
pub async fn rows(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic: Option<Uuid>,
) -> Result<Vec<Row>, AppError> {
    Ok(repo::rows(db, space_id, topic).await?)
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

pub async fn work_queue(db: &impl ConnectionTrait, space_id: Uuid) -> Result<WorkQueue, AppError> {
    let stale = rows(db, space_id, None)
        .await?
        .into_iter()
        .filter(|r| is_stale(r.newer_analyses))
        .map(|r| StaleItem {
            topic: r.topic_slug,
            kind: r.kind,
            page: r.page_slug,
            exists: r.page_id.is_some(),
            newer_analyses: r.newer_analyses,
        })
        .collect();
    let new_news = repo::new_news(db, space_id).await?;
    let failed_series = crate::domain::series::service::sync::failed(db, space_id).await?;
    Ok(WorkQueue {
        stale,
        new_news,
        failed_series,
    })
}
