//! Data access of `analyses` and their links (`analysis_topics`,
//! `analysis_sources`, `analysis_news`).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::sea_query::{Expr, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set,
};
use uuid::Uuid;

use super::{AnalysisSummary, NewsRef};
use crate::domain::kinds::{AnalysisRelevance, AnalysisStatus, Impact};
use crate::domain::tags::repo::live_slugs;
use crate::entity::{analysis, analysis_news, analysis_source, analysis_topic};
use crate::repo_util::{Sql, subtree};

/// An `analyses` row.
pub type AnalysisModel = analysis::Model;
/// An `analysis_sources` row.
pub type SourceModel = analysis_source::Model;

/// SQL rank of a relevance (`array_position` over the ordered values) of `a`.
pub const RELEVANCE_RANK: &str =
    "array_position(ARRAY['low','normal','high','critical'], a.relevance)";

/// The SQL rank bound to a minimum relevance (as [`RELEVANCE_RANK`]).
pub fn relevance_rank(min: AnalysisRelevance) -> i32 {
    min as i32 + 1
}

pub async fn by_slug(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<AnalysisModel>, DbErr> {
    analysis::Entity::find()
        .filter(analysis::Column::SpaceId.eq(space_id))
        .filter(analysis::Column::Slug.eq(slug))
        .one(db)
        .await
}

/// Analysis `id` of the space.
pub async fn by_id(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<AnalysisModel>, DbErr> {
    analysis::Entity::find_by_id(id)
        .filter(analysis::Column::SpaceId.eq(space_id))
        .one(db)
        .await
}

/// The slug of analysis `id` of the space.
pub async fn slug_of(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<String>, DbErr> {
    Ok(analysis::Entity::find_by_id(id)
        .filter(analysis::Column::SpaceId.eq(space_id))
        .one(db)
        .await?
        .map(|a| a.slug))
}

/// Slugs of the analyses superseding `id`, alphabetical.
pub async fn superseded_by(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Vec<String>, DbErr> {
    Ok(analysis::Entity::find()
        .filter(analysis::Column::SpaceId.eq(space_id))
        .filter(analysis::Column::SupersedesId.eq(id))
        .order_by_asc(analysis::Column::Slug)
        .all(db)
        .await?
        .into_iter()
        .map(|x| x.slug)
        .collect())
}

/// Every `id → supersedes_id` edge of the space.
pub async fn supersede_edges(
    db: &impl ConnectionTrait,
    space_id: Uuid,
) -> Result<HashMap<Uuid, Uuid>, DbErr> {
    Ok(analysis::Entity::find()
        .select_only()
        .column(analysis::Column::Id)
        .column(analysis::Column::SupersedesId)
        .filter(analysis::Column::SpaceId.eq(space_id))
        .filter(analysis::Column::SupersedesId.is_not_null())
        .into_tuple::<(Uuid, Uuid)>()
        .all(db)
        .await?
        .into_iter()
        .collect())
}

/// Whether an analysis other than a retracted one supersedes `id`.
pub async fn held(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<bool, DbErr> {
    Ok(analysis::Entity::find()
        .filter(analysis::Column::SpaceId.eq(space_id))
        .filter(analysis::Column::SupersedesId.eq(id))
        .filter(analysis::Column::Status.ne(AnalysisStatus::Retracted))
        .one(db)
        .await?
        .is_some())
}

/// Sets `id` from status `from` to `to` (no change when it has another status).
pub async fn transition(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    from: AnalysisStatus,
    to: AnalysisStatus,
    now: DateTime<Utc>,
) -> Result<(), DbErr> {
    analysis::Entity::update_many()
        .col_expr(analysis::Column::Status, Expr::value(to))
        .col_expr(analysis::Column::UpdatedAt, Expr::value(now))
        .filter(analysis::Column::SpaceId.eq(space_id))
        .filter(analysis::Column::Id.eq(id))
        .filter(analysis::Column::Status.eq(from))
        .exec(db)
        .await
        .map(drop)
}

/// Inserts `a` (`existing: None`; unless its slug exists — `ON CONFLICT DO
/// NOTHING`, waiting for a concurrent insert of it to end —: `None` then) or
/// replaces every field of the stored `existing` but `created_at` with `a`'s.
pub async fn save(
    db: &impl ConnectionTrait,
    existing: Option<AnalysisModel>,
    a: AnalysisModel,
) -> Result<Option<AnalysisModel>, DbErr> {
    let created = existing.is_none();
    let mut am = match existing {
        Some(e) => e.into(),
        None => analysis::ActiveModel {
            id: Set(a.id),
            space_id: Set(a.space_id),
            slug: Set(a.slug),
            created_at: Set(a.created_at),
            ..Default::default()
        },
    };
    am.title = Set(a.title);
    am.summary = Set(a.summary);
    am.body = Set(a.body);
    am.status = Set(a.status);
    am.supersedes_id = Set(a.supersedes_id);
    am.relevance = Set(a.relevance);
    am.impact = Set(a.impact);
    am.confidence = Set(a.confidence);
    am.tags = Set(a.tags);
    am.keywords = Set(a.keywords);
    am.updated_at = Set(a.updated_at);
    if !created {
        return am.update(db).await.map(Some);
    }
    let on_slug = OnConflict::columns([analysis::Column::SpaceId, analysis::Column::Slug])
        .do_nothing()
        .to_owned();
    let mut rows = analysis::Entity::insert(am)
        .on_conflict(on_slug)
        .exec_with_returning_many(db)
        .await?;
    Ok(rows.pop())
}

/// The link sets a write replaces (`None`: kept).
pub struct Links<'a> {
    pub topic_ids: Option<&'a [Uuid]>,
    /// In order.
    pub sources: Option<Vec<SourceModel>>,
    pub news_ids: Option<&'a [Uuid]>,
}

/// Replaces the analysis' topic, source and news links that are given.
pub async fn replace_links(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    links: Links<'_>,
) -> Result<(), DbErr> {
    if let Some(topic_ids) = links.topic_ids {
        analysis_topic::Entity::delete_many()
            .filter(analysis_topic::Column::AnalysisId.eq(id))
            .exec(db)
            .await?;
        if !topic_ids.is_empty() {
            let rows = topic_ids.iter().map(|&t| analysis_topic::ActiveModel {
                space_id: Set(space_id),
                analysis_id: Set(id),
                topic_id: Set(t),
            });
            analysis_topic::Entity::insert_many(rows).exec(db).await?;
        }
    }
    if let Some(sources) = links.sources {
        analysis_source::Entity::delete_many()
            .filter(analysis_source::Column::AnalysisId.eq(id))
            .exec(db)
            .await?;
        if !sources.is_empty() {
            let rows = sources.into_iter().map(|s| analysis_source::ActiveModel {
                space_id: Set(s.space_id),
                analysis_id: Set(s.analysis_id),
                position: Set(s.position),
                url: Set(s.url),
                domain: Set(s.domain),
                title: Set(s.title),
                published_at: Set(s.published_at),
            });
            analysis_source::Entity::insert_many(rows).exec(db).await?;
        }
    }
    if let Some(news_ids) = links.news_ids {
        analysis_news::Entity::delete_many()
            .filter(analysis_news::Column::AnalysisId.eq(id))
            .exec(db)
            .await?;
        if !news_ids.is_empty() {
            let rows = news_ids.iter().map(|&n| analysis_news::ActiveModel {
                space_id: Set(space_id),
                analysis_id: Set(id),
                news_id: Set(n),
            });
            analysis_news::Entity::insert_many(rows).exec(db).await?;
        }
    }
    Ok(())
}

pub async fn delete(db: &impl ConnectionTrait, id: Uuid) -> Result<(), DbErr> {
    analysis::Entity::delete_by_id(id).exec(db).await.map(drop)
}

/// Ids of the analysis' topics.
pub async fn topic_ids(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Vec<Uuid>, DbErr> {
    Ok(analysis_topic::Entity::find()
        .filter(analysis_topic::Column::SpaceId.eq(space_id))
        .filter(analysis_topic::Column::AnalysisId.eq(id))
        .all(db)
        .await?
        .into_iter()
        .map(|l| l.topic_id)
        .collect())
}

/// The analysis' sources in order.
pub async fn sources(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Vec<SourceModel>, DbErr> {
    analysis_source::Entity::find()
        .filter(analysis_source::Column::SpaceId.eq(space_id))
        .filter(analysis_source::Column::AnalysisId.eq(id))
        .order_by_asc(analysis_source::Column::Position)
        .all(db)
        .await
}

/// The analysis' news, newest first.
pub async fn news(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> anyhow::Result<Vec<NewsRef>> {
    let mut q = Sql::new("");
    let (sp, id) = (q.bind(space_id), q.bind(id));
    q.push(&format!(
        "SELECT n.id, n.title, n.url FROM analysis_news l JOIN news n ON n.id = l.news_id \
         WHERE l.space_id = {sp} AND l.analysis_id = {id} \
         ORDER BY coalesce(n.published_at, n.created_at) DESC"
    ));
    q.all(db).await
}

/// The list filters, resolved (the topic's id, an existing tag's slug).
#[derive(Debug, Default)]
pub struct Filter<'a> {
    pub status: Option<AnalysisStatus>,
    /// Every status but `retracted` (what a space shares).
    pub shared: bool,
    pub topic: Option<Uuid>,
    pub tag: Option<String>,
    pub relevance: Option<AnalysisRelevance>,
    pub impact: Option<Impact>,
    pub since: Option<DateTime<Utc>>,
    pub until: Option<DateTime<Utc>>,
    pub text: Option<&'a str>,
}

/// One page of the matching analyses, newest update first, and their number.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: Filter<'_>,
    limit: u64,
    offset: u64,
) -> anyhow::Result<(Vec<AnalysisSummary>, u64)> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let mut cond = format!("a.space_id = {s}");
    if let Some(st) = f.status {
        cond += &format!(" AND a.status = {}", q.bind(st));
    }
    if f.shared {
        cond += " AND a.status <> 'retracted'";
    }
    if let Some(topic) = f.topic {
        let id = q.bind(topic);
        cond += &format!(
            " AND EXISTS (SELECT 1 FROM analysis_topics l WHERE l.space_id = {s} \
             AND l.analysis_id = a.id AND l.topic_id IN {})",
            subtree(&s, &id)
        );
    }
    if let Some(t) = f.tag {
        cond += &format!(" AND a.tags @> ARRAY[{}]::text[]", q.bind(t));
    }
    if let Some(min) = f.relevance {
        cond += &format!(" AND {RELEVANCE_RANK} >= {}", q.bind(relevance_rank(min)));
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
    if let Some(text) = f.text {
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
        live_slugs("a.tags", &s)
    ));
    q.paginate(limit, offset);
    let total = count.count(db).await?;
    Ok((q.all(db).await?, total))
}
