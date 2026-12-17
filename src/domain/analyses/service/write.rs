//! Upsert and delete of analyses, with the supersede bookkeeping. Both run in
//! one transaction under the space's `analyses` lock, so concurrent writers
//! cannot build a supersede cycle or miss a restore. An upsert first takes
//! `topics` and `news` shared (see [`Lock`]): the topics and news it links
//! cannot be deleted before it commits.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::find;
use crate::domain::analyses::repo::{self, AnalysisModel, SourceModel};
use crate::domain::analyses::{
    AnalysisInput, NEWS_MAX, SOURCE_TITLE_MAX, SOURCES_MAX, SourceInput, creates_cycle,
    stored_status,
};
use crate::domain::kinds::AnalysisStatus;
use crate::domain::repo::{Lock, lock, lock_shared};
use crate::domain::tags::{self, Warning};
use crate::domain::{news, topics, validate};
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

/// Sets `id` back to `active` if it is `superseded` and nothing holds it any
/// more (a retracted analysis never holds its target `superseded`).
async fn restore(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    if !repo::held(db, space_id, id).await? {
        let (from, to) = (AnalysisStatus::Superseded, AnalysisStatus::Active);
        repo::transition(db, space_id, id, from, to, Utc::now()).await?;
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
) -> Result<(AnalysisModel, bool, Vec<Warning>), AppError> {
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
    lock_shared(&txn, space_id, Lock::Topics).await?;
    lock_shared(&txn, space_id, Lock::News).await?;
    lock(&txn, space_id, Lock::Analyses).await?;
    let existing = find(&txn, space_id, &slug).await?;
    let id = existing.as_ref().map_or_else(Uuid::new_v4, |a| a.id);
    let linked = topics::service::by_slugs(&txn, space_id, "topics", &input.topics).await?;
    let (tags, warnings) = tags::service::keep(&txn, space_id, &input.tags).await?;
    let target = match input.supersedes.as_deref() {
        None => None,
        Some(s) => {
            // A malformed slug cannot exist either: unknown, like a missing one.
            let found = match find(&txn, space_id, s).await {
                Err(AppError::NotFound) => None,
                other => other?,
            };
            let t = found.ok_or_else(|| AppError::field("supersedes", "unknown"))?;
            let edges = repo::supersede_edges(&txn, space_id).await?;
            if creates_cycle(&edges, id, t.id) {
                return Err(AppError::Conflict("supersede_cycle"));
            }
            Some(t)
        }
    };
    let mut news_ids = input.news.clone();
    news_ids.sort_unstable();
    news_ids.dedup();
    let known = news::repo::by_ids(&txn, space_id, news_ids.clone()).await?;
    if known.len() != news_ids.len() {
        return Err(AppError::field("news", "unknown"));
    }
    let superseded_by_other = match &existing {
        Some(a) => repo::held(&txn, space_id, a.id).await?,
        None => false,
    };
    let status = stored_status(input.status, superseded_by_other)?;

    let now = Utc::now();
    let created = existing.is_none();
    let previous = existing.as_ref().and_then(|a| a.supersedes_id);
    let record = AnalysisModel {
        id,
        space_id,
        slug,
        title,
        summary,
        body,
        status,
        supersedes_id: target.as_ref().map(|t| t.id),
        relevance: input.relevance,
        impact: input.impact,
        confidence: input.confidence,
        tags,
        keywords,
        created_at: now,
        updated_at: now,
    };
    let saved = repo::save(&txn, existing, record).await?;
    let topic_ids: Vec<Uuid> = linked.iter().map(|t| t.id).collect();
    let sources = sources
        .into_iter()
        .zip(0..)
        .map(
            |((url, domain, title, published_at), position)| SourceModel {
                space_id,
                analysis_id: id,
                position,
                url,
                domain,
                title,
                published_at,
            },
        )
        .collect();
    repo::replace_links(&txn, space_id, id, &topic_ids, sources, &news_ids).await?;
    if !news_ids.is_empty() {
        news::repo::mark_analyzed(&txn, space_id, news_ids, Utc::now()).await?;
    }

    match &target {
        Some(t) if status != AnalysisStatus::Retracted => {
            let (from, to) = (AnalysisStatus::Active, AnalysisStatus::Superseded);
            repo::transition(&txn, space_id, t.id, from, to, now).await?;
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

/// Deletes the analysis and restores the one it superseded (see [`restore`]).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    let txn = db.begin().await?;
    lock(&txn, space_id, Lock::Analyses).await?;
    let a = find(&txn, space_id, slug)
        .await?
        .ok_or(AppError::NotFound)?;
    repo::delete(&txn, a.id).await?;
    if let Some(prev) = a.supersedes_id {
        restore(&txn, space_id, prev).await?;
    }
    txn.commit().await?;
    Ok(())
}
