//! A publisher's news as shared (phase 15): only while it shares them (else
//! 404 like an unknown item), only `triaged` / `analyzed` items, as metadata
//! and the original link; the feed's summary made readable like any shared
//! text.

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::{Style, space_ref, text};
use crate::domain::links::CrossLink;
use crate::domain::paging::{Page, Paged};
use crate::domain::topics;
use crate::error::AppError;
use crate::sharing::repo::news::{self, Filter, SharedNewsRow};
use crate::sharing::scope::Publisher;
use crate::sharing::views::{SharedNewsDetail, SharedNewsItem, SharedNewsLink, SharedNewsQuery};

fn shares(p: &Publisher) -> Result<(), AppError> {
    if p.shares_news() {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

/// Parallel slug / title arrays as links.
fn links(slugs: Vec<String>, titles: Vec<String>) -> Vec<SharedNewsLink> {
    slugs
        .into_iter()
        .zip(titles)
        .map(|(slug, title)| SharedNewsLink { slug, title })
        .collect()
}

fn item(n: SharedNewsRow, (summary, cross_links): (String, Vec<CrossLink>)) -> SharedNewsItem {
    SharedNewsItem {
        id: n.id,
        title: n.title,
        url: n.url,
        domain: n.domain,
        published_at: n.published_at,
        created_at: n.created_at,
        summary,
        status: n.status,
        topics: links(n.topic_slugs, n.topic_titles),
        analyses: links(n.analysis_slugs, n.analysis_titles),
        cross_links,
    }
}

/// The shared items, newest published first (`topic` with its descendants;
/// an unknown one: 422).
pub async fn news(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    f: &SharedNewsQuery,
) -> Result<Paged<SharedNewsItem>, AppError> {
    shares(p)?;
    let page = Page::new(f.limit, f.offset)?;
    let topic = match &f.topic {
        Some(slug) => {
            let t =
                topics::service::by_slugs(db, p.id(), "topic", std::slice::from_ref(slug)).await?;
            t.first().map(|t| t.id)
        }
        None => None,
    };
    let filter = Filter {
        topic,
        text: f.q.as_deref().map(str::trim).filter(|t| !t.is_empty()),
        since: f.since,
        until: f.until,
    };
    let (rows, total) = news::list(db, p.id(), filter, page.limit, page.offset).await?;
    let summaries: Vec<&str> = rows.iter().map(|n| n.summary.as_str()).collect();
    let texts = text::shared_all(db, p, style, &summaries).await?;
    let items = rows
        .into_iter()
        .zip(texts)
        .map(|(n, t)| item(n, t))
        .collect();
    Ok(Paged { items, total })
}

/// The shared item `id`.
pub async fn news_item(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    id: Uuid,
) -> Result<SharedNewsDetail, AppError> {
    shares(p)?;
    let n = news::find(db, p.id(), id)
        .await?
        .ok_or(AppError::NotFound)?;
    let shared = text::shared(db, p, style, &n.summary).await?;
    Ok(SharedNewsDetail {
        space: space_ref(p),
        item: item(n, shared),
    })
}
