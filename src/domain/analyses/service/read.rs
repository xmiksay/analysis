//! Reading analyses: one with its links, and the filtered list.

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::domain::analyses::repo::{self, AnalysisModel, Filter};
use crate::domain::analyses::{
    AnalysesQuery, AnalysisSummary, AnalysisView, SourceView, TopicRelevance,
};
use crate::domain::paging::{Page, Paged};
use crate::domain::{relevance, tags, topics};
use crate::error::AppError;

pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: &AnalysesQuery,
) -> Result<Paged<AnalysisSummary>, AppError> {
    let page = Page::new(f.limit, f.offset)?;
    let topic = match &f.topic {
        Some(slug) => {
            let t = topics::service::by_slugs(db, space_id, "topic", std::slice::from_ref(slug))
                .await?;
            t.first().map(|t| t.id)
        }
        None => None,
    };
    let tag = match &f.tag {
        Some(tag) => Some(tags::service::filter(db, space_id, tag).await?),
        None => None,
    };
    let filter = Filter {
        status: f.status.unwrap_or_default().status(),
        topic,
        tag,
        relevance: f.relevance,
        impact: f.impact,
        since: f.since,
        until: f.until,
        text: f.q.as_deref().map(str::trim).filter(|t| !t.is_empty()),
    };
    let (items, total) = repo::list(db, space_id, filter, page.limit, page.offset).await?;
    Ok(Paged { items, total })
}

pub async fn view(db: &impl ConnectionTrait, a: AnalysisModel) -> Result<AnalysisView, AppError> {
    let space_id = a.space_id;
    let topic_ids = repo::topic_ids(db, space_id, a.id).await?;
    let linked = topics::repo::by_ids(db, space_id, topic_ids).await?;
    let resolver = relevance::service::resolver(db, space_id).await?;
    let sources = repo::sources(db, space_id, a.id)
        .await?
        .into_iter()
        .map(|s| SourceView {
            relevance: linked
                .iter()
                .map(|t| TopicRelevance {
                    topic: t.slug.clone(),
                    relevance: resolver.resolve(&s.domain, Some(t.id)).relevance,
                })
                .collect(),
            url: s.url,
            domain: s.domain,
            title: s.title,
            published_at: s.published_at,
        })
        .collect();
    let news = repo::news(db, space_id, a.id).await?;
    let supersedes = match a.supersedes_id {
        Some(id) => repo::slug_of(db, space_id, id).await?,
        None => None,
    };
    let superseded_by = repo::superseded_by(db, space_id, a.id).await?;
    Ok(AnalysisView {
        slug: a.slug,
        title: a.title,
        summary: a.summary,
        body: a.body,
        status: a.status,
        supersedes,
        superseded_by,
        relevance: a.relevance,
        impact: a.impact,
        confidence: a.confidence,
        tags: tags::service::refs(db, space_id, &a.tags).await?,
        keywords: a.keywords,
        topics: linked.into_iter().map(|t| t.slug).collect(),
        sources,
        news,
        created_at: a.created_at,
        updated_at: a.updated_at,
    })
}
