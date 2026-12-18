//! Upsert and delete of analyses, with the supersede bookkeeping, each in one
//! transaction. Row locks, in the lock order: the space row when an upsert
//! sets `supersedes` (the cycle check reads the whole graph), the linked
//! topics `FOR KEY SHARE` and the linked news (they cannot be deleted before
//! it commits), then the analysis rows it reads or changes ([`lock_rows`]),
//! so concurrent writers cannot build a supersede cycle or miss a restore.

use std::collections::HashSet;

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
use crate::domain::tags::{self, Warning};
use crate::domain::{UPSERT_ATTEMPTS, news, topics, validate};
use crate::error::AppError;
use crate::space;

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

/// Rounds of [`lock_rows`] before it gives up (`409 conflict`): each round
/// locks a row that changed under the previous one.
const LOCK_ROUNDS: usize = 8;

/// The analysis `slug` and the one of `target` (422 `supersedes unknown` when
/// missing), read after every analysis row the write depends on is locked
/// (`FOR NO KEY UPDATE`): the record, the analysis it supersedes, the target —
/// and, `deleting`, the analyses superseding the record (the delete sets their
/// `supersedes_id` to NULL). Re-read after each round until nothing new needs
/// a lock: a locked row cannot change under the write.
async fn lock_rows(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    target: Option<&str>,
    deleting: bool,
    locked: &mut HashSet<Uuid>,
) -> Result<(Option<AnalysisModel>, Option<AnalysisModel>), AppError> {
    for _ in 0..LOCK_ROUNDS {
        let existing = find(txn, space_id, slug).await?;
        let target = match target {
            None => None,
            // A malformed slug cannot exist either: unknown, like a missing one.
            Some(s) => match find(txn, space_id, s).await {
                Err(AppError::NotFound) | Ok(None) => {
                    return Err(AppError::field("supersedes", "unknown"));
                }
                other => other?,
            },
        };
        let wanted = [
            existing.as_ref().map(|a| a.id),
            existing.as_ref().and_then(|a| a.supersedes_id),
            target.as_ref().map(|t| t.id),
        ];
        let new: Vec<Uuid> = wanted
            .into_iter()
            .flatten()
            .filter(|id| !locked.contains(id))
            .collect();
        if new.is_empty() {
            return Ok((existing, target));
        }
        let holders = existing.as_ref().filter(|_| deleting).map(|a| a.id);
        repo::lock(txn, space_id, new.clone(), holders).await?;
        locked.extend(new);
    }
    Err(AppError::Conflict("conflict"))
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
    if input.supersedes.is_some() {
        space::service::lock(&txn, space_id).await?;
    }
    let linked = topics::service::for_link(&txn, space_id, "topics", &input.topics).await?;
    let (tags, warnings) = tags::service::keep(&txn, space_id, &input.tags).await?;
    let mut news_ids = input.news.clone();
    news_ids.sort_unstable();
    news_ids.dedup();
    let known = news::repo::lock_ids(&txn, space_id, news_ids.clone()).await?;
    if known.len() != news_ids.len() {
        return Err(AppError::field("news", "unknown"));
    }
    let mut locked = HashSet::new();
    let supersedes = input.supersedes.as_deref();
    let mut attempts = 0;
    let (saved, created, previous, target, status) = loop {
        let (existing, target) =
            lock_rows(&txn, space_id, &slug, supersedes, false, &mut locked).await?;
        let id = existing.as_ref().map_or_else(Uuid::new_v4, |a| a.id);
        if let Some(t) = &target {
            let edges = repo::supersede_edges(&txn, space_id).await?;
            if creates_cycle(&edges, id, t.id) {
                return Err(AppError::Conflict("supersede_cycle"));
            }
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
            slug: slug.clone(),
            title: title.clone(),
            summary: summary.clone(),
            body: body.clone(),
            status,
            supersedes_id: target.as_ref().map(|t| t.id),
            relevance: input.relevance,
            impact: input.impact,
            confidence: input.confidence,
            tags: tags.clone(),
            keywords: keywords.clone(),
            created_at: now,
            updated_at: now,
        };
        match repo::save(&txn, existing, record).await? {
            Some(saved) => break (saved, created, previous, target, status),
            // Created concurrently since `lock_rows` looked: lock it and update it.
            None if attempts + 1 < UPSERT_ATTEMPTS => attempts += 1,
            None => return Err(AppError::Conflict("conflict")),
        }
    };
    let id = saved.id;
    let now = saved.updated_at;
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
    let (a, _) = lock_rows(&txn, space_id, slug, None, true, &mut HashSet::new()).await?;
    let a = a.ok_or(AppError::NotFound)?;
    repo::delete(&txn, a.id).await?;
    if let Some(prev) = a.supersedes_id {
        restore(&txn, space_id, prev).await?;
    }
    txn.commit().await?;
    Ok(())
}
