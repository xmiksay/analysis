//! Reading analyses: one with its links, and the filtered list.

use chrono::{DateTime, Utc};
use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder};
use serde::Deserialize;
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use super::{AnalysisSummary, AnalysisView, NewsRef, SourceView, TopicRelevance};
use crate::domain::kinds::{AnalysisRelevance, AnalysisStatus, Impact};
use crate::domain::relevance::Resolver;
use crate::domain::sql::{self, Page, Paged, Sql};
use crate::domain::{tags, topics};
use crate::entity::{analysis, analysis_source, analysis_topic, topic};
use crate::error::AppError;

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AnalysesQuery {
    /// Topic slug: analyses linked to it or any of its descendants.
    pub topic: Option<String>,
    /// Default `active`.
    #[param(inline)]
    pub status: Option<StatusFilter>,
    /// Tag slug (it must exist in the space).
    pub tag: Option<String>,
    /// Minimum relevance.
    pub relevance: Option<AnalysisRelevance>,
    pub impact: Option<Impact>,
    /// `updated_at` ≥ since.
    pub since: Option<DateTime<Utc>>,
    /// `updated_at` ≤ until.
    pub until: Option<DateTime<Utc>>,
    /// Full-text query (web search syntax, diacritics-insensitive).
    pub q: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

/// The `status` filter of the list: one status or `any`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum StatusFilter {
    #[default]
    Active,
    Superseded,
    Retracted,
    Any,
}

impl StatusFilter {
    /// `None` = any status.
    pub fn status(self) -> Option<AnalysisStatus> {
        match self {
            Self::Active => Some(AnalysisStatus::Active),
            Self::Superseded => Some(AnalysisStatus::Superseded),
            Self::Retracted => Some(AnalysisStatus::Retracted),
            Self::Any => None,
        }
    }
}

/// SQL rank of a relevance (`array_position` over the ordered values).
pub const RELEVANCE_RANK: &str =
    "array_position(ARRAY['low','normal','high','critical'], a.relevance)";

pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: &AnalysesQuery,
) -> Result<Paged<AnalysisSummary>, AppError> {
    let page = Page::new(f.limit, f.offset)?;
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let mut cond = format!("a.space_id = {s}");
    if let Some(st) = f.status.unwrap_or_default().status() {
        cond += &format!(" AND a.status = {}", q.bind(st));
    }
    if let Some(slug) = &f.topic {
        let t = topics::by_slugs(db, space_id, "topic", std::slice::from_ref(slug)).await?;
        let id = q.bind(t.first().map(|t| t.id));
        cond += &format!(
            " AND EXISTS (SELECT 1 FROM analysis_topics l WHERE l.space_id = {s} \
             AND l.analysis_id = a.id AND l.topic_id IN {})",
            sql::subtree(&s, &id)
        );
    }
    if let Some(tag) = &f.tag {
        let t = tags::filter(db, space_id, tag).await?;
        cond += &format!(" AND a.tags @> ARRAY[{}]::text[]", q.bind(t));
    }
    if let Some(min) = f.relevance {
        let rank = min as i32 + 1;
        cond += &format!(" AND {RELEVANCE_RANK} >= {}", q.bind(rank));
    }
    if let Some(impact) = f.impact {
        cond += &format!(" AND a.impact = {}", q.bind(impact));
    }
    if let Some(since) = f.since {
        cond += &format!(" AND a.updated_at >= {}", q.bind(since));
    }
    if let Some(until) = f.until {
        cond += &format!(" AND a.updated_at <= {}", q.bind(until));
    }
    if let Some(text) = f.q.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
        cond += &format!(
            " AND a.tsv @@ websearch_to_tsquery('simple', fts_unaccent({}))",
            q.bind(text)
        );
    }
    let mut count = q.clone();
    count.push(&format!("SELECT count(*) FROM analyses a WHERE {cond}"));
    q.push(&format!(
        "SELECT a.slug, a.title, a.summary, a.status, a.relevance, a.impact, a.confidence, \
         {} AS tags, a.keywords, a.created_at, a.updated_at, \
         ARRAY(SELECT t.slug FROM analysis_topics l JOIN topics t ON t.id = l.topic_id \
         WHERE l.space_id = {s} AND l.analysis_id = a.id ORDER BY t.slug) AS topics \
         FROM analyses a WHERE {cond} ORDER BY a.updated_at DESC, a.slug",
        tags::live_slugs("a.tags", &s)
    ));
    page.apply(&mut q);
    Ok(Paged {
        total: count.count(db).await?,
        items: q.all(db).await?,
    })
}

pub async fn view(db: &impl ConnectionTrait, a: analysis::Model) -> Result<AnalysisView, AppError> {
    let space_id = a.space_id;
    let topic_ids: Vec<Uuid> = analysis_topic::Entity::find()
        .filter(analysis_topic::Column::SpaceId.eq(space_id))
        .filter(analysis_topic::Column::AnalysisId.eq(a.id))
        .all(db)
        .await?
        .into_iter()
        .map(|l| l.topic_id)
        .collect();
    let linked = topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::Id.is_in(topic_ids))
        .order_by_asc(topic::Column::Slug)
        .all(db)
        .await?;
    let resolver = Resolver::load(db, space_id).await?;
    let sources = analysis_source::Entity::find()
        .filter(analysis_source::Column::SpaceId.eq(space_id))
        .filter(analysis_source::Column::AnalysisId.eq(a.id))
        .order_by_asc(analysis_source::Column::Position)
        .all(db)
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
    let mut nq = Sql::new("");
    let (sp, id) = (nq.bind(space_id), nq.bind(a.id));
    nq.push(&format!(
        "SELECT n.id, n.title, n.url FROM analysis_news l JOIN news n ON n.id = l.news_id \
         WHERE l.space_id = {sp} AND l.analysis_id = {id} \
         ORDER BY coalesce(n.published_at, n.created_at) DESC"
    ));
    let news: Vec<NewsRef> = nq.all(db).await?;
    let supersedes = match a.supersedes_id {
        Some(id) => analysis::Entity::find_by_id(id)
            .filter(analysis::Column::SpaceId.eq(space_id))
            .one(db)
            .await?
            .map(|x| x.slug),
        None => None,
    };
    let superseded_by = analysis::Entity::find()
        .filter(analysis::Column::SpaceId.eq(space_id))
        .filter(analysis::Column::SupersedesId.eq(a.id))
        .order_by_asc(analysis::Column::Slug)
        .all(db)
        .await?
        .into_iter()
        .map(|x| x.slug)
        .collect();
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
        tags: tags::refs(db, space_id, &a.tags).await?,
        keywords: a.keywords,
        topics: linked.into_iter().map(|t| t.slug).collect(),
        sources,
        news,
        created_at: a.created_at,
        updated_at: a.updated_at,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_filter_defaults_to_active() {
        assert_eq!(
            StatusFilter::default().status(),
            Some(AnalysisStatus::Active)
        );
        assert_eq!(StatusFilter::Any.status(), None);
        let parse = |v: &str| serde_json::from_value::<StatusFilter>(serde_json::json!(v));
        assert_eq!(parse("retracted").ok(), Some(StatusFilter::Retracted));
        assert!(parse("nope").is_err());
    }
}
