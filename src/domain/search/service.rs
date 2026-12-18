//! Full-text search: validates the query, resolves its filters and narrows
//! the kinds a query can match.

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::repo::{self, Query};
use super::{SEARCH_LIMIT_DEFAULT, SEARCH_LIMIT_MAX, SearchHit, SearchQuery, kinds, status};
use crate::domain::paging::{Page, Paged};
use crate::domain::{tags, topics};
use crate::error::AppError;

pub async fn search(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: &SearchQuery,
) -> Result<Paged<SearchHit>, AppError> {
    let page = Page::bounded(f.limit, f.offset, SEARCH_LIMIT_DEFAULT, SEARCH_LIMIT_MAX)?;
    let text =
        f.q.as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .ok_or_else(|| AppError::field("q", "required"))?;
    let st = f.status.and_then(status);
    let topic = match &f.topic {
        Some(slug) => {
            let t = topics::service::by_slugs(db, space_id, "topic", std::slice::from_ref(slug))
                .await?;
            t.first().map(|t| t.id)
        }
        None => None,
    };
    let tag = match &f.tag {
        Some(raw) => Some(tags::service::filter(db, space_id, raw).await?),
        None => None,
    };
    let query = Query {
        text,
        kinds: kinds(f.kind, st, f.relevance.is_some(), topic.is_some()),
        status: st,
        topic,
        tag,
        relevance: f.relevance,
        since: f.since,
        until: f.until,
    };
    let (items, total) = repo::search(db, space_id, query, page.limit, page.offset).await?;
    Ok(Paged { items, total })
}
