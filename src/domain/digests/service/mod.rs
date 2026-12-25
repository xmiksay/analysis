//! Digest reads (the list, one digest with its links resolved now) and the
//! link lookups shared with the write ([`write`]: upsert, delete).

mod write;

pub use write::{delete, upsert};

use std::collections::HashMap;

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::repo::{self, DigestModel, PageRow, VersionRow};
use super::{
    DigestAnalysis, DigestPage, DigestSeries, DigestSummary, DigestView, DigestsQuery, StoredPage,
    parse_run, run_key,
};
use crate::domain::kinds::{LinkFrom, LinkTo};
use crate::domain::links::{self, Source, Target};
use crate::domain::paging::{Page, Paged};
use crate::error::AppError;

/// The digest of a path's run (one that cannot be a run: 404), or 404.
pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    run: &str,
) -> Result<DigestModel, AppError> {
    let run = parse_run(run).ok_or(AppError::NotFound)?;
    repo::find(db, space_id, run)
        .await?
        .ok_or(AppError::NotFound)
}

/// Newest run first, without bodies.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    q: &DigestsQuery,
) -> Result<Paged<DigestSummary>, AppError> {
    let page = Page::new(q.limit, None)?;
    let (items, total) = repo::list(db, space_id, q.from, q.to, page.limit).await?;
    Ok(Paged { items, total })
}

/// The latest `limit` digests with their bodies and markets (the feeds).
pub async fn latest(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    limit: u64,
) -> Result<Vec<DigestModel>, AppError> {
    Ok(repo::latest(db, space_id, limit).await?)
}

/// The stored page references of `d`.
pub fn stored_pages(d: &DigestModel) -> Result<Vec<StoredPage>, AppError> {
    serde_json::from_value(d.pages.clone()).map_err(|e| AppError::Internal(e.into()))
}

/// The frozen markets table of `d`, as stored: opaque JSON, never read back
/// into the live snapshot type (which may change; a digest is kept forever).
pub fn markets(d: &DigestModel) -> serde_json::Value {
    d.markets.clone()
}

/// The link target of a digest (`/digests/{run}`).
pub fn target(d: &DigestModel) -> Target {
    Target::new(LinkTo::Digest, run_key(d.run))
}

/// The targets of a digest's structured links (stored in `links` with those
/// of its texts).
pub fn link_targets(pages: &[StoredPage], analyses: &[String], series: &[String]) -> Vec<Target> {
    let pages = pages.iter().map(|p| match &p.page {
        Some(slug) => Target::new(LinkTo::OverviewPage, format!("{}/{slug}", p.topic)),
        None => Target::new(LinkTo::Review, p.topic.clone()),
    });
    let analyses = analyses
        .iter()
        .map(|s| Target::new(LinkTo::Analysis, s.clone()));
    let series = series
        .iter()
        .map(|s| Target::new(LinkTo::Series, s.clone()));
    pages.chain(analyses).chain(series).collect()
}

/// The page of `(topic, page)` among `rows`.
pub(super) fn page_row<'a>(
    rows: &'a [PageRow],
    topic: &str,
    page: Option<&str>,
) -> Option<&'a PageRow> {
    rows.iter()
        .find(|r| r.topic == topic && r.page.as_deref() == page)
}

/// The pages, analyses and series of a digest as they are now (a gone target
/// keeps its key, without a title).
pub async fn resolve(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    pages: &[StoredPage],
    analyses: &[String],
    series: &[String],
) -> Result<(Vec<DigestPage>, Vec<DigestAnalysis>, Vec<DigestSeries>), AppError> {
    let keys: Vec<(String, Option<String>)> = pages
        .iter()
        .map(|p| (p.topic.clone(), p.page.clone()))
        .collect();
    let rows = repo::pages(db, space_id, &keys).await?;
    let ids = pages.iter().map(|p| p.version_id).collect();
    let versions: HashMap<Uuid, VersionRow> = repo::versions(db, space_id, ids)
        .await?
        .into_iter()
        .map(|v| (v.id, v))
        .collect();
    let pages = pages
        .iter()
        .map(|p| {
            let row = page_row(&rows, &p.topic, p.page.as_deref());
            let version = versions
                .get(&p.version_id)
                .filter(|v| row.is_some_and(|r| r.page_id == v.page_id));
            DigestPage {
                topic: p.topic.clone(),
                kind: p.kind(),
                page: p.page.clone(),
                title: row.map(|r| r.title.clone()),
                version_id: p.version_id,
                version_at: version.map(|v| v.created_at),
                current: row.is_some_and(|r| r.version_id == p.version_id),
            }
        })
        .collect();
    let mut names: HashMap<(LinkTo, String), repo::NameRow> =
        repo::names(db, space_id, analyses, series)
            .await?
            .into_iter()
            .map(|n| ((n.kind, n.slug.clone()), n))
            .collect();
    let mut take = |kind: LinkTo, slug: &String| names.remove(&(kind, slug.clone()));
    let analyses = analyses
        .iter()
        .map(|slug| {
            let a = take(LinkTo::Analysis, slug);
            DigestAnalysis {
                slug: slug.clone(),
                title: a.as_ref().map(|a| a.name.clone()),
                status: a.and_then(|a| a.status),
            }
        })
        .collect();
    let series = series
        .iter()
        .map(|slug| DigestSeries {
            slug: slug.clone(),
            name: take(LinkTo::Series, slug).map(|s| s.name),
        })
        .collect();
    Ok((pages, analyses, series))
}

/// The digest with its links resolved now, its backlinks and frozen markets.
pub async fn view(db: &impl ConnectionTrait, d: DigestModel) -> Result<DigestView, AppError> {
    let space_id = d.space_id;
    let stored = stored_pages(&d)?;
    let (pages, analyses, series) = resolve(db, space_id, &stored, &d.analyses, &d.series).await?;
    let me = Source {
        kind: LinkFrom::Digest,
        id: d.id,
    };
    let texts = [d.summary.as_str(), &d.body];
    let links = links::service::info(db, space_id, &target(&d), me, &texts).await?;
    Ok(DigestView {
        markets: markets(&d),
        run: d.run,
        title: d.title,
        summary: d.summary,
        body: d.body,
        pages,
        analyses,
        series,
        links,
        created_at: d.created_at,
        updated_at: d.updated_at,
    })
}
