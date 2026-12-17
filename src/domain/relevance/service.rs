//! Source relevance reads and writes: the space defaults, the topic overrides
//! and the effective value of a domain.

use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, DefaultModel, OverrideModel};
use super::{DomainRelevance, EffectiveRelevance, Origin, OriginKind, Resolver, domain};
use crate::domain::kinds::SourceRelevance;
use crate::domain::paging::{Page, Paged};
use crate::domain::repo::{Lock, lock_shared};
use crate::domain::topics::{self, service as topics_service};
use crate::domain::urls;
use crate::error::AppError;

/// Loads the space's topic tree, overrides and defaults.
pub async fn resolver(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Resolver, AppError> {
    let edges = topics::repo::edges(db, space_id).await?;
    let overrides = repo::overrides(db, space_id)
        .await?
        .into_iter()
        .map(|o| (o.topic_id, o.domain, o.relevance));
    let defaults = repo::defaults(db, space_id)
        .await?
        .into_iter()
        .map(|d| (d.domain, d.relevance))
        .collect();
    Ok(Resolver::new(edges, overrides, defaults))
}

/// The space default of `domain` (longest suffix), without topics: the ignore
/// rule at insert.
pub async fn space_default(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
) -> Result<SourceRelevance, AppError> {
    let found = repo::defaults_among(db, space_id, urls::suffixes(domain))
        .await?
        .into_iter()
        .max_by_key(|d| d.domain.len());
    Ok(found.map_or(SourceRelevance::Normal, |d| d.relevance))
}

/// Sets the space default of a normalized `domain`.
pub async fn set_default(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
    relevance: SourceRelevance,
) -> Result<DefaultModel, AppError> {
    let row = DefaultModel {
        space_id,
        domain: domain.to_string(),
        relevance,
        updated_at: chrono::Utc::now(),
    };
    repo::upsert_default(db, row.clone()).await?;
    Ok(row)
}

/// Sets the override of a normalized `domain` in the topic `topic_slug`,
/// holding `topics` shared so the topic cannot be deleted in between.
pub async fn set_override(
    db: &DatabaseConnection,
    space_id: Uuid,
    topic_slug: &str,
    domain: &str,
    relevance: SourceRelevance,
) -> Result<OverrideModel, AppError> {
    let txn = db.begin().await?;
    lock_shared(&txn, space_id, Lock::Topics).await?;
    let topic_id = topics_service::find(&txn, space_id, topic_slug).await?.id;
    let row = OverrideModel {
        space_id,
        topic_id,
        domain: domain.to_string(),
        relevance,
        updated_at: chrono::Utc::now(),
    };
    repo::upsert_override(&txn, row.clone()).await?;
    txn.commit().await?;
    Ok(row)
}

/// One page of the space defaults.
pub async fn list_defaults(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    page: Page,
) -> Result<Paged<DomainRelevance>, AppError> {
    let (rows, total) = repo::page_defaults(db, space_id, page.limit, page.offset).await?;
    let items = rows.into_iter().map(DomainRelevance::from).collect();
    Ok(Paged { items, total })
}

/// One page of the overrides of the topic `slug` (its own only).
pub async fn list_overrides(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    page: Page,
) -> Result<Paged<DomainRelevance>, AppError> {
    let t = topics_service::find(db, space_id, slug).await?;
    let (rows, total) = repo::page_overrides(db, space_id, t.id, page.limit, page.offset).await?;
    let items = rows.into_iter().map(DomainRelevance::from).collect();
    Ok(Paged { items, total })
}

/// Removes the space default of `raw` (an invalid domain: 404).
pub async fn remove_default(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: &str,
) -> Result<(), AppError> {
    let domain = domain(raw).map_err(|_| AppError::NotFound)?;
    if repo::delete_default(db, space_id, domain).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// Removes the override of `raw` in the topic `slug` (an invalid domain: 404).
pub async fn remove_override(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    raw: &str,
) -> Result<(), AppError> {
    let t = topics_service::find(db, space_id, slug).await?;
    let domain = domain(raw).map_err(|_| AppError::NotFound)?;
    if repo::delete_override(db, space_id, t.id, domain).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// The effective relevance of `raw` in the topic `topic` (`None`: space-wide).
pub async fn effective(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: &str,
    topic: Option<&str>,
) -> Result<EffectiveRelevance, AppError> {
    let domain = domain(raw)?;
    let topic = match topic {
        Some(slug) => Some(topics_service::find(db, space_id, slug).await?),
        None => None,
    };
    let resolver = resolver(db, space_id).await?;
    let e = resolver.resolve(&domain, topic.as_ref().map(|t| t.id));
    let (origin, topic) = match e.origin {
        Origin::Topic(id) => {
            let all = topics_service::all(db, space_id).await?;
            let slug = all.into_iter().find(|t| t.id == id).map(|t| t.slug);
            (OriginKind::Topic, slug)
        }
        Origin::Space => (OriginKind::Space, None),
        Origin::Default => (OriginKind::Default, None),
    };
    Ok(EffectiveRelevance {
        domain,
        relevance: e.relevance,
        origin,
        topic,
        matched: e.matched,
    })
}
