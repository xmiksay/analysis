//! Full-text search: validates the query, resolves its filters and spaces and
//! narrows the kinds a query can match.

use std::collections::HashMap;

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::repo::{self, Query, Spaces};
use super::{SEARCH_LIMIT_DEFAULT, SEARCH_LIMIT_MAX, SearchHit, SearchQuery, kinds, status};
use crate::domain::paging::{Page, Paged};
use crate::domain::{tags, topics};
use crate::error::AppError;
use crate::sharing::scope::ReadScope;

/// The spaces of `raw` (`spaces=`): the own one and followed ones, each named
/// by slug, or `*`; a slug that is neither → 422 `spaces` `unknown`.
fn spaces(scope: &ReadScope, raw: Option<&str>) -> Result<Spaces, AppError> {
    let Some(raw) = raw.map(str::trim) else {
        return Ok(Spaces {
            own: Some(scope.own()),
            shared: Vec::new(),
        });
    };
    if raw == "*" {
        return Ok(Spaces {
            own: Some(scope.own()),
            shared: scope.followed().iter().map(|p| p.id()).collect(),
        });
    }
    let mut out = Spaces {
        own: None,
        shared: Vec::new(),
    };
    for slug in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if slug == scope.own_slug() {
            out.own = Some(scope.own());
        } else {
            let p = scope
                .find(slug)
                .ok_or_else(|| AppError::field("spaces", "unknown"))?;
            if !out.shared.contains(&p.id()) {
                out.shared.push(p.id());
            }
        }
    }
    if out.own.is_none() && out.shared.is_empty() {
        return Err(AppError::field("spaces", "required"));
    }
    Ok(out)
}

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
    let scope = ReadScope::load(db, space_id).await?;
    let mut searched = spaces(&scope, f.spaces.as_deref())?;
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
    // The own space's topic and tags mean nothing in another space.
    if topic.is_some() || tag.is_some() {
        searched.shared.clear();
    }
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
    let (rows, total) = repo::search(db, &searched, query, page.limit, page.offset).await?;
    let slugs: HashMap<Uuid, &str> = std::iter::once((scope.own(), scope.own_slug()))
        .chain(scope.followed().iter().map(|p| (p.id(), p.slug())))
        .collect();
    let items = rows
        .into_iter()
        .map(|(id, mut hit)| {
            hit.space = slugs.get(&id).copied().unwrap_or_default().to_string();
            hit
        })
        .collect();
    Ok(Paged { items, total })
}
