//! Source reads and writes, the domain-wide refetch and the lookups of the
//! news writes and the ingest (exact domain; no record → the defaults).

use std::collections::HashMap;

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, SourceModel};
use super::{
    MAX_SOURCES, SiteRules, Sites, SourceInput, SourceSettings, SourceView, domain, validate,
};
use crate::domain::kinds::SourceRelevance;
use crate::domain::paging::{Page, Paged};
use crate::error::AppError;
use crate::space;

/// One page of the stored records by domain (of one `relevance`, when given).
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    relevance: Option<SourceRelevance>,
    page: Page,
) -> Result<Paged<SourceView>, AppError> {
    let (rows, total) = repo::page(db, space_id, relevance, page.limit, page.offset).await?;
    let items = rows.into_iter().map(SourceView::from).collect();
    Ok(Paged { items, total })
}

/// The record of exactly `raw` (normalized), or its defaults (`configured:
/// false`); an invalid domain: 404.
pub async fn get(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: &str,
) -> Result<SourceView, AppError> {
    let domain = domain(raw).map_err(|_| AppError::NotFound)?;
    Ok(match repo::find(db, space_id, &domain).await? {
        Some(m) => m.into(),
        None => SourceView::unconfigured(domain),
    })
}

/// Creates the record of the domain `raw` (normalized; else 422 `domain
/// invalid`) or changes the fields sent
/// (merged over the stored record, then validated); `true` when created. An
/// existing record is changed under its row lock; a new one is created under
/// the space row's lock, which makes the count of [`MAX_SOURCES`] per space
/// (`422 too_many_sources`) exact.
pub async fn put(
    db: &DatabaseConnection,
    space_id: Uuid,
    raw: &str,
    input: SourceInput,
) -> Result<(SourceModel, bool), AppError> {
    let domain = &domain(raw)?;
    let now = Utc::now();
    let txn = db.begin().await?;
    let mut existing = repo::find_for_update(&txn, space_id, domain).await?;
    if existing.is_none() {
        space::service::lock(&txn, space_id).await?;
        existing = repo::find_for_update(&txn, space_id, domain).await?;
    }
    let merged = input.merge(existing.clone().map(SourceSettings::from));
    let v = validate(&merged)?;
    if existing.is_none() && repo::count(&txn, space_id).await? >= MAX_SOURCES {
        return Err(AppError::Unprocessable("too_many_sources"));
    }
    let row = SourceModel {
        space_id,
        domain: domain.to_string(),
        relevance: merged.relevance,
        include: v.include,
        exclude: v.exclude,
        try_md_variant: merged.try_md_variant,
        user_agent: v.user_agent,
        accept_language: v.accept_language,
        fetch_articles: merged.fetch_articles,
        images: merged.images,
        created_at: existing.as_ref().map_or(now, |e| e.created_at),
        updated_at: now,
    };
    repo::upsert(&txn, row.clone()).await?;
    txn.commit().await?;
    Ok((row, existing.is_none()))
}

/// Removes the record of exactly `raw` (the domain is back to the defaults;
/// an invalid domain or no record: 404).
pub async fn remove(db: &impl ConnectionTrait, space_id: Uuid, raw: &str) -> Result<(), AppError> {
    let domain = domain(raw).map_err(|_| AppError::NotFound)?;
    if repo::delete(db, space_id, &domain).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

/// Queues the articles of the domain's news again (see
/// [`repo::queue_refetch`]; a domain without a record too); the number
/// queued. Fetching disabled (`fetch_articles = false` or `ignore`) → `409
/// fetch_disabled`; an invalid domain: 404. A record changed meanwhile is
/// harmless: the worker applies the rules of fetch time.
pub async fn refetch(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: &str,
) -> Result<u64, AppError> {
    let domain = domain(raw).map_err(|_| AppError::NotFound)?;
    if !rules(db, space_id, &domain).await?.fetches() {
        return Err(AppError::Conflict("fetch_disabled"));
    }
    Ok(repo::queue_refetch(db, space_id, &domain).await?)
}

/// The fetcher's rules for exactly the normalized `domain` (the defaults
/// without a record).
pub async fn rules(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
) -> Result<SiteRules, AppError> {
    let found = repo::find(db, space_id, domain).await?;
    Ok(found.map(SiteRules::from).unwrap_or_default())
}

/// Every setting of exactly the normalized `domain` (the defaults without a
/// record).
pub async fn settings(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
) -> Result<SourceSettings, AppError> {
    let found = repo::find(db, space_id, domain).await?;
    Ok(found.map(SourceSettings::from).unwrap_or_default())
}

/// The relevance of exactly the normalized `domain` (`normal` without a record).
pub async fn relevance(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
) -> Result<SourceRelevance, AppError> {
    let found = repo::find(db, space_id, domain).await?;
    Ok(found.map_or(SourceRelevance::Normal, |s| s.relevance))
}

/// The relevance of each of `domains` (`normal` without a record).
pub async fn relevance_of(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domains: Vec<String>,
) -> Result<HashMap<String, SourceRelevance>, AppError> {
    let stored = repo::among(db, space_id, domains.clone()).await?;
    let mut out: HashMap<_, _> = domains
        .into_iter()
        .map(|d| (d, SourceRelevance::Normal))
        .collect();
    out.extend(stored.into_iter().map(|s| (s.domain, s.relevance)));
    Ok(out)
}

/// Every record of the space, for a feed poll.
pub async fn sites(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Sites, AppError> {
    let all = repo::all(db, space_id).await?;
    Ok(Sites::new(
        all.into_iter()
            .map(|m| (m.domain.clone(), SiteRules::from(m))),
    ))
}
