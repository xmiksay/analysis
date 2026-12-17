//! Upsert and delete of analyses, with the supersede bookkeeping. Both run in
//! one transaction under the space's `analyses` lock, so concurrent writers
//! cannot build a supersede cycle or miss a restore. An upsert first takes
//! `topics` and `news` shared (see [`sql::lock`]): the topics and news it links
//! cannot be deleted before it commits.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QuerySelect, Set, TransactionTrait,
};
use uuid::Uuid;

use super::{AnalysisInput, NEWS_MAX, SOURCE_TITLE_MAX, SOURCES_MAX, SourceInput};
use crate::domain::kinds::{AnalysisStatus, NewsStatus};
use crate::domain::tags::{self, Warning};
use crate::domain::{sql, topics, validate};
use crate::entity::{analysis, analysis_news, analysis_source, analysis_topic, news};
use crate::error::AppError;

/// A validated source: `(url, domain, title, published_at)`.
type Source = (String, String, String, Option<DateTime<Utc>>);

fn sources(input: &[SourceInput]) -> Result<Vec<Source>, AppError> {
    validate::at_most("sources", input, SOURCES_MAX)?;
    input
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let (url, _, domain) = validate::url(&format!("sources[{i}].url"), &s.url)?;
            let title = validate::optional(
                &format!("sources[{i}].title"),
                s.title.as_deref(),
                SOURCE_TITLE_MAX,
            )?;
            Ok((url, domain, title, s.published_at))
        })
        .collect()
}

/// Whether an analysis other than a retracted one supersedes `id` (a retracted
/// analysis never holds its target `superseded`).
async fn held(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<bool, AppError> {
    Ok(analysis::Entity::find()
        .filter(analysis::Column::SpaceId.eq(space_id))
        .filter(analysis::Column::SupersedesId.eq(id))
        .filter(analysis::Column::Status.ne(AnalysisStatus::Retracted))
        .one(db)
        .await?
        .is_some())
}

/// Sets `id` back to `active` if it is `superseded` and nothing holds it any more.
async fn restore(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    if !held(db, space_id, id).await? {
        analysis::Entity::update_many()
            .col_expr(
                analysis::Column::Status,
                Expr::value(AnalysisStatus::Active),
            )
            .col_expr(analysis::Column::UpdatedAt, Expr::value(Utc::now()))
            .filter(analysis::Column::SpaceId.eq(space_id))
            .filter(analysis::Column::Id.eq(id))
            .filter(analysis::Column::Status.eq(AnalysisStatus::Superseded))
            .exec(db)
            .await?;
    }
    Ok(())
}

/// Creates or replaces the analysis `slug`; `true` when it was created, and
/// the warnings for the dropped tags.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: AnalysisInput,
) -> Result<(analysis::Model, bool, Vec<Warning>), AppError> {
    let slug = validate::slug("slug", slug)?;
    let title = crate::extract::text("title", &input.title, validate::TITLE_MAX)?;
    let summary = validate::optional("summary", input.summary.as_deref(), validate::SUMMARY_MAX)?;
    let body = validate::body("body", &input.body)?;
    let keywords = validate::keywords(&input.keywords)?;
    let sources = sources(&input.sources)?;
    if input.topics.is_empty() {
        return Err(AppError::field("topics", "required"));
    }
    validate::at_most("topics", &input.topics, validate::TOPICS_MAX)?;
    validate::at_most("news", &input.news, NEWS_MAX)?;
    if input.supersedes.as_deref() == Some(slug.as_str()) {
        return Err(AppError::field("supersedes", "self"));
    }

    let txn = db.begin().await?;
    sql::lock_shared(&txn, space_id, "topics").await?;
    sql::lock_shared(&txn, space_id, "news").await?;
    sql::lock(&txn, space_id, "analyses").await?;
    let existing = super::find(&txn, space_id, &slug).await?;
    let id = existing.as_ref().map_or_else(Uuid::new_v4, |a| a.id);
    let linked = topics::by_slugs(&txn, space_id, "topics", &input.topics).await?;
    let (tags, warnings) = tags::keep(&txn, space_id, &input.tags).await?;
    let target = match input.supersedes.as_deref() {
        None => None,
        Some(s) => {
            // A malformed slug cannot exist either: unknown, like a missing one.
            let found = match super::find(&txn, space_id, s).await {
                Err(AppError::NotFound) => None,
                other => other?,
            };
            let t = found.ok_or_else(|| AppError::field("supersedes", "unknown"))?;
            let edges: HashMap<Uuid, Uuid> = analysis::Entity::find()
                .select_only()
                .column(analysis::Column::Id)
                .column(analysis::Column::SupersedesId)
                .filter(analysis::Column::SpaceId.eq(space_id))
                .filter(analysis::Column::SupersedesId.is_not_null())
                .into_tuple::<(Uuid, Uuid)>()
                .all(&txn)
                .await?
                .into_iter()
                .collect();
            if super::creates_cycle(&edges, id, t.id) {
                return Err(AppError::Conflict("supersede_cycle"));
            }
            Some(t)
        }
    };
    let mut news_ids = input.news.clone();
    news_ids.sort_unstable();
    news_ids.dedup();
    let known = news::Entity::find()
        .filter(news::Column::SpaceId.eq(space_id))
        .filter(news::Column::Id.is_in(news_ids.clone()))
        .all(&txn)
        .await?;
    if known.len() != news_ids.len() {
        return Err(AppError::field("news", "unknown"));
    }
    let superseded_by_other = match &existing {
        Some(a) => held(&txn, space_id, a.id).await?,
        None => false,
    };
    let status = super::stored_status(input.status, superseded_by_other)?;

    let now = Utc::now();
    let created = existing.is_none();
    let previous = existing.as_ref().and_then(|a| a.supersedes_id);
    let mut am = match existing {
        Some(a) => a.into(),
        None => analysis::ActiveModel {
            id: Set(id),
            space_id: Set(space_id),
            slug: Set(slug),
            created_at: Set(now),
            ..Default::default()
        },
    };
    am.title = Set(title);
    am.summary = Set(summary);
    am.body = Set(body);
    am.status = Set(status);
    am.supersedes_id = Set(target.as_ref().map(|t| t.id));
    am.relevance = Set(input.relevance);
    am.impact = Set(input.impact);
    am.confidence = Set(input.confidence);
    am.tags = Set(tags);
    am.keywords = Set(keywords);
    am.updated_at = Set(now);
    let saved = if created {
        am.insert(&txn).await?
    } else {
        am.update(&txn).await?
    };
    replace_links(&txn, space_id, id, &linked, sources, &news_ids).await?;

    match &target {
        Some(t) if status != AnalysisStatus::Retracted => {
            analysis::Entity::update_many()
                .col_expr(
                    analysis::Column::Status,
                    Expr::value(AnalysisStatus::Superseded),
                )
                .col_expr(analysis::Column::UpdatedAt, Expr::value(now))
                .filter(analysis::Column::SpaceId.eq(space_id))
                .filter(analysis::Column::Id.eq(t.id))
                .filter(analysis::Column::Status.eq(AnalysisStatus::Active))
                .exec(&txn)
                .await?;
        }
        // A retracted analysis releases its target (it may have held it before).
        Some(t) => restore(&txn, space_id, t.id).await?,
        None => {}
    }
    if let Some(prev) = previous.filter(|p| Some(*p) != target.as_ref().map(|t| t.id)) {
        restore(&txn, space_id, prev).await?;
    }
    txn.commit().await?;
    Ok((saved, created, warnings))
}

async fn replace_links(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    linked: &[crate::entity::topic::Model],
    sources: Vec<Source>,
    news_ids: &[Uuid],
) -> Result<(), AppError> {
    analysis_topic::Entity::delete_many()
        .filter(analysis_topic::Column::AnalysisId.eq(id))
        .exec(txn)
        .await?;
    analysis_source::Entity::delete_many()
        .filter(analysis_source::Column::AnalysisId.eq(id))
        .exec(txn)
        .await?;
    analysis_news::Entity::delete_many()
        .filter(analysis_news::Column::AnalysisId.eq(id))
        .exec(txn)
        .await?;
    analysis_topic::Entity::insert_many(linked.iter().map(|t| analysis_topic::ActiveModel {
        space_id: Set(space_id),
        analysis_id: Set(id),
        topic_id: Set(t.id),
    }))
    .exec(txn)
    .await?;
    if !sources.is_empty() {
        let rows =
            sources
                .into_iter()
                .zip(0..)
                .map(|((url, domain, title, published_at), position)| {
                    analysis_source::ActiveModel {
                        space_id: Set(space_id),
                        analysis_id: Set(id),
                        position: Set(position),
                        url: Set(url),
                        domain: Set(domain),
                        title: Set(title),
                        published_at: Set(published_at),
                    }
                });
        analysis_source::Entity::insert_many(rows).exec(txn).await?;
    }
    if !news_ids.is_empty() {
        analysis_news::Entity::insert_many(news_ids.iter().map(|&n| analysis_news::ActiveModel {
            space_id: Set(space_id),
            analysis_id: Set(id),
            news_id: Set(n),
        }))
        .exec(txn)
        .await?;
        news::Entity::update_many()
            .col_expr(news::Column::Status, Expr::value(NewsStatus::Analyzed))
            .col_expr(news::Column::UpdatedAt, Expr::value(Utc::now()))
            .filter(news::Column::SpaceId.eq(space_id))
            .filter(news::Column::Id.is_in(news_ids.to_vec()))
            .filter(news::Column::Status.ne(NewsStatus::Analyzed))
            .exec(txn)
            .await?;
    }
    Ok(())
}

/// Deletes the analysis and restores the one it superseded (see [`restore`]).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    let txn = db.begin().await?;
    sql::lock(&txn, space_id, "analyses").await?;
    let a = super::find(&txn, space_id, slug)
        .await?
        .ok_or(AppError::NotFound)?;
    analysis::Entity::delete_by_id(a.id).exec(&txn).await?;
    if let Some(prev) = a.supersedes_id {
        restore(&txn, space_id, prev).await?;
    }
    txn.commit().await?;
    Ok(())
}
