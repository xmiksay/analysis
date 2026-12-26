//! The shared views of a [`Publisher`]: its topic tree, a topic, an overview
//! page, the analyses that are not retracted, the digests — for a reader space
//! ([`Style::Reader`]) or the public web ([`Style::Web`]). Texts through
//! [`text::shared`]; images and charts of the publisher: [`media`].

mod digests;
pub mod media;
mod news;
pub mod text;

pub use digests::{digest, digests};
pub use news::{news, news_item};

use std::collections::HashMap;

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::SpaceRef;
use super::scope::{Publisher, ReadScope};
use super::views::{
    SharedAnalysesQuery, SharedAnalysis, SharedAnalysisItem, SharedNews, SharedPage,
    SharedPageSummary, SharedSource, SharedTopic, SharedTopicDetail, SharedTopics,
};
use crate::domain::analyses::repo::Filter;
use crate::domain::kinds::{AnalysisStatus, LinkTo, PageKind};
use crate::domain::links::{CrossLink, Target};
use crate::domain::pages::Target as PageTarget;
use crate::domain::paging::{Page, Paged};
use crate::domain::topics::repo::TopicModel;
use crate::domain::{analyses, pages, topics};
use crate::error::AppError;
use crate::sharing::repo::content;

/// Who reads: a space (links into `/@{space}/…`) or anyone on the web
/// (`/p/{space}/…`).
pub enum Style<'a> {
    Reader(&'a ReadScope),
    Web,
}

pub fn space_ref(p: &Publisher) -> SpaceRef {
    SpaceRef {
        slug: p.slug().to_string(),
        name: p.name().to_string(),
    }
}

fn tree_item(t: &TopicModel, slugs: &HashMap<Uuid, &str>) -> SharedTopic {
    SharedTopic {
        slug: t.slug.clone(),
        parent: t
            .parent_id
            .and_then(|p| slugs.get(&p).map(|s| (*s).to_string())),
        title: t.title.clone(),
        position: t.position,
    }
}

/// The publisher's whole topic tree, flat.
pub async fn topics(db: &impl ConnectionTrait, p: &Publisher) -> Result<SharedTopics, AppError> {
    let all = topics::service::all(db, p.id()).await?;
    let slugs: HashMap<Uuid, &str> = all.iter().map(|t| (t.id, t.slug.as_str())).collect();
    Ok(SharedTopics {
        space: space_ref(p),
        items: all.iter().map(|t| tree_item(t, &slugs)).collect(),
    })
}

/// A topic with its subtopics and overview page summaries.
pub async fn topic(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    slug: &str,
) -> Result<SharedTopicDetail, AppError> {
    let t = topics::service::find(db, p.id(), slug).await?;
    let all = topics::service::all(db, p.id()).await?;
    let slugs: HashMap<Uuid, &str> = all.iter().map(|t| (t.id, t.slug.as_str())).collect();
    let children = all
        .iter()
        .filter(|c| c.parent_id == Some(t.id))
        .map(|c| c.slug.clone())
        .collect();
    let rows: Vec<_> = pages::repo::of_topic(db, p.id(), t.id)
        .await?
        .into_iter()
        .filter_map(|pg| match (pg.kind, pg.slug, pg.title) {
            (PageKind::Page, Some(slug), Some(title)) => {
                Some((slug, title, pg.summary, pg.position, pg.version_at))
            }
            _ => None,
        })
        .collect();
    let mut mds: Vec<&str> = vec![&t.description];
    mds.extend(rows.iter().map(|r| r.2.as_str()));
    let mut out = text::shared_all(db, p, style, &mds).await?.into_iter();
    let (description, cross_links) = out.next().unwrap_or_default();
    let pages = rows
        .into_iter()
        .zip(out)
        .map(
            |((slug, title, _, position, updated_at), (summary, cross_links))| SharedPageSummary {
                slug,
                title,
                summary,
                position,
                updated_at,
                cross_links,
            },
        )
        .collect();
    Ok(SharedTopicDetail {
        space: space_ref(p),
        topic: tree_item(&t, &slugs),
        description,
        children,
        pages,
        cross_links,
        updated_at: t.updated_at,
    })
}

/// Texts made readable together: their cross links listed once.
pub(super) async fn texts<const N: usize>(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    parts: [&str; N],
) -> Result<([String; N], Vec<CrossLink>), AppError> {
    let mut out: [String; N] = std::array::from_fn(|_| String::new());
    let mut cross: Vec<CrossLink> = Vec::new();
    let done = text::shared_all(db, p, style, &parts).await?;
    for (slot, (t, c)) in out.iter_mut().zip(done) {
        *slot = t;
        for link in c {
            if !cross.iter().any(|x| x.path == link.path) {
                cross.push(link);
            }
        }
    }
    Ok((out, cross))
}

/// An overview page's current version.
pub async fn page(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    topic: &str,
    slug: &str,
) -> Result<SharedPage, AppError> {
    let (t, pg) = pages::service::get(db, p.id(), topic, &PageTarget::Page(slug.into())).await?;
    let ([summary, body], cross_links) = texts(db, p, style, [&pg.summary, &pg.body]).await?;
    let slug = pg.slug.unwrap_or_else(|| slug.to_string());
    Ok(SharedPage {
        space: space_ref(p),
        topic: t.slug,
        topic_title: t.title,
        title: pg.title.unwrap_or_else(|| slug.clone()),
        slug,
        position: pg.position,
        summary,
        body,
        updated_at: pg.version_at,
        cross_links,
    })
}

/// An analysis that is not retracted (a retracted one: 404).
pub async fn analysis(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    slug: &str,
) -> Result<SharedAnalysis, AppError> {
    let a = analyses::service::find(db, p.id(), slug)
        .await?
        .filter(|a| a.status != AnalysisStatus::Retracted)
        .ok_or(AppError::NotFound)?;
    let v = analyses::service::view(db, a).await?;
    let ([summary, body], cross_links) = texts(db, p, style, [&v.summary, &v.body]).await?;
    // Only the shared analyses of its supersede links.
    let linked: Vec<Target> = v
        .supersedes
        .iter()
        .chain(&v.superseded_by)
        .map(|s| Target::new(LinkTo::Analysis, s.clone()))
        .collect();
    let shown = content::visible(db, p.id(), &linked).await?;
    let shared = |s: &String| shown.contains(&Target::new(LinkTo::Analysis, s.clone()));
    Ok(SharedAnalysis {
        space: space_ref(p),
        slug: v.slug,
        title: v.title,
        summary,
        body,
        status: v.status,
        supersedes: v.supersedes.filter(shared),
        superseded_by: v.superseded_by.into_iter().filter(shared).collect(),
        relevance: v.relevance,
        impact: v.impact,
        confidence: v.confidence,
        keywords: v.keywords,
        topics: v.topics,
        sources: v
            .sources
            .into_iter()
            .map(|s| SharedSource {
                url: s.url,
                domain: s.domain,
                title: s.title,
                published_at: s.published_at,
            })
            .collect(),
        news: v
            .news
            .into_iter()
            .map(|n| SharedNews {
                title: n.title,
                url: n.url,
            })
            .collect(),
        cross_links,
        created_at: v.created_at,
        updated_at: v.updated_at,
    })
}

/// The analyses that are not retracted, newest update first.
pub async fn analyses(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    f: &SharedAnalysesQuery,
) -> Result<Paged<SharedAnalysisItem>, AppError> {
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
        shared: true,
        topic,
        text: f.q.as_deref().map(str::trim).filter(|t| !t.is_empty()),
        ..Filter::default()
    };
    let (rows, total) = analyses::repo::list(db, p.id(), filter, page.limit, page.offset).await?;
    let summaries: Vec<&str> = rows.iter().map(|a| a.summary.as_str()).collect();
    let texts = text::shared_all(db, p, style, &summaries).await?;
    let items = rows
        .into_iter()
        .zip(texts)
        .map(|(a, (summary, cross_links))| SharedAnalysisItem {
            slug: a.slug,
            title: a.title,
            summary,
            status: a.status,
            relevance: a.relevance,
            impact: a.impact,
            confidence: a.confidence,
            keywords: a.keywords,
            topics: a.topics,
            cross_links,
            updated_at: a.updated_at,
        })
        .collect();
    Ok(Paged { items, total })
}

/// Records of a sitemap at most.
const SITEMAP_MAX: u64 = 50_000;

/// Every shared record of the publisher (`(path below /p/{space}, lastmod)`),
/// newest first.
pub async fn sitemap(
    db: &impl ConnectionTrait,
    p: &Publisher,
) -> Result<Vec<(String, chrono::DateTime<chrono::Utc>)>, AppError> {
    Ok(content::sitemap(db, p.id(), SITEMAP_MAX)
        .await?
        .into_iter()
        .map(|e| (e.path, e.updated_at))
        .collect())
}
