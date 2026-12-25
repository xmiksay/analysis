//! A publisher's digests as shared: texts made readable, links only to its
//! shared records (overview pages, analyses that are not retracted), the
//! frozen markets table as stored.

use sea_orm::ConnectionTrait;

use super::{Style, space_ref, text, texts};
use crate::domain::digests::{self, DigestsQuery};
use crate::domain::kinds::{AnalysisStatus, PageKind};
use crate::domain::paging::Paged;
use crate::error::AppError;
use crate::sharing::scope::Publisher;
use crate::sharing::views::{SharedDigest, SharedDigestItem};

/// The digests, newest run first.
pub async fn digests(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    q: &DigestsQuery,
) -> Result<Paged<SharedDigestItem>, AppError> {
    let page = digests::service::list(db, p.id(), q).await?;
    let summaries: Vec<&str> = page.items.iter().map(|d| d.summary.as_str()).collect();
    let shared = text::shared_all(db, p, style, &summaries).await?;
    let items = page
        .items
        .into_iter()
        .zip(shared)
        .map(|(d, (summary, cross_links))| SharedDigestItem {
            run: d.run,
            title: d.title,
            summary,
            cross_links,
            updated_at: d.updated_at,
        })
        .collect();
    Ok(Paged {
        items,
        total: page.total,
    })
}

/// The digest of `run` (a path's run).
pub async fn digest(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    run: &str,
) -> Result<SharedDigest, AppError> {
    let d = digests::service::find(db, p.id(), run).await?;
    let stored = digests::service::stored_pages(&d)?;
    let (pages, analyses, _) =
        digests::service::resolve(db, p.id(), &stored, &d.analyses, &[]).await?;
    let ([summary, body], cross_links) = texts(db, p, style, [&d.summary, &d.body]).await?;
    Ok(SharedDigest {
        space: space_ref(p),
        markets: digests::service::markets(&d)?,
        run: d.run,
        title: d.title,
        summary,
        body,
        pages: pages
            .into_iter()
            .filter(|pg| pg.kind == PageKind::Page && pg.title.is_some())
            .collect(),
        analyses: analyses
            .into_iter()
            .filter(|a| a.status.is_some_and(|s| s != AnalysisStatus::Retracted))
            .collect(),
        cross_links,
        created_at: d.created_at,
        updated_at: d.updated_at,
    })
}
