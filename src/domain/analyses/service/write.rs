//! Upsert and delete of analyses, with the supersede bookkeeping, each in one
//! transaction. Locks, in the lock order: the space row (every analysis write:
//! see [`lock_space`]), the linked topics `FOR KEY SHARE` and the linked news
//! (they cannot be deleted before it commits); the analysis rows then need
//! no lock of their own.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::find;
use crate::domain::analyses::repo::{self, AnalysisModel, Links, SourceModel};
use crate::domain::analyses::{
    AnalysisInput, CitedSourceInput, NEWS_MAX, SOURCE_TITLE_MAX, SOURCES_MAX, creates_cycle,
    stored_status,
};
use crate::domain::kinds::{AnalysisStatus, LinkFrom};
use crate::domain::links::{self, Source as LinkSource};
use crate::domain::tags::{self, Warning};
use crate::domain::{news, topics, validate};
use crate::error::AppError;
use crate::patch::Patch;
use crate::space;

/// A validated source: `(url, domain, title, published_at)`.
type Source = (String, String, String, Option<DateTime<Utc>>);

fn sources(input: &[CitedSourceInput]) -> Result<Vec<Source>, AppError> {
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

/// Takes the space row (`FOR NO KEY UPDATE`): analysis writes of a space run
/// one at a time. Which analysis rows a write reads or changes (the one it
/// supersedes, its target, the ones superseding it) depends on the supersede
/// edges, which other writers change: locking them row by row would take
/// rows found later after rows already held, out of any global order, and
/// two such writers could deadlock. Under this lock the edges, the statuses
/// and the slugs cannot change before commit.
async fn lock_space(txn: &impl ConnectionTrait, space_id: Uuid) -> Result<(), AppError> {
    space::service::lock(txn, space_id).await.map(drop)
}

/// The analysis of `target` (422 `supersedes unknown` when missing).
async fn find_target(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    target: &str,
) -> Result<AnalysisModel, AppError> {
    // A malformed slug cannot exist either: unknown, like a missing one.
    match find(txn, space_id, target).await {
        Ok(Some(a)) => Ok(a),
        Ok(None) | Err(AppError::NotFound) => Err(AppError::field("supersedes", "unknown")),
        Err(e) => Err(e),
    }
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

/// The analysis the write supersedes: the one named (422 `supersedes
/// unknown` / `self`), none for `null`, the stored target when omitted.
async fn supersedes(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    patch: &Patch<String>,
    current: Option<&AnalysisModel>,
) -> Result<Option<AnalysisModel>, AppError> {
    match patch {
        Patch::Value(t) if t == slug => Err(AppError::field("supersedes", "self")),
        Patch::Value(t) => Ok(Some(find_target(txn, space_id, t).await?)),
        Patch::Null => Ok(None),
        Patch::Missing => match current.and_then(|a| a.supersedes_id) {
            Some(id) => Ok(repo::by_id(txn, space_id, id).await?),
            None => Ok(None),
        },
    }
}

/// The link sets of a write: `None` keeps the stored ones; the merged tags and
/// the tags dropped from them.
struct Resolved {
    topic_ids: Option<Vec<Uuid>>,
    news_ids: Option<Vec<Uuid>>,
    tags: Vec<String>,
    warnings: Vec<Warning>,
}

/// Resolves the topics (locked `FOR KEY SHARE`), the tags and the news (locked)
/// sent, in the lock order; 422 when the analysis would be left without a
/// topic or a news item is unknown.
async fn resolve_links(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    input: &AnalysisInput,
    cur: Option<&AnalysisModel>,
) -> Result<Resolved, AppError> {
    // The links sent replace the stored ones (`None`: kept).
    let topic_ids = match &input.topics {
        Patch::Value(t) if !t.is_empty() => {
            let linked = topics::service::for_link(txn, space_id, "topics", t).await?;
            Some(linked.iter().map(|t| t.id).collect::<Vec<_>>())
        }
        Patch::Missing if cur.is_some() => None,
        _ => return Err(AppError::field("topics", "required")),
    };
    if let (None, Some(a)) = (&topic_ids, cur)
        && repo::topic_ids(txn, space_id, a.id).await?.is_empty()
    {
        return Err(AppError::field("topics", "required"));
    }
    let current_tags = cur.map(|a| a.tags.as_slice());
    let (tags, warnings) = tags::service::merge(txn, space_id, &input.tags, current_tags).await?;
    let news_ids = match &input.news {
        Patch::Value(n) => {
            let mut ids = n.clone();
            ids.sort_unstable();
            ids.dedup();
            let known = news::repo::lock_ids(txn, space_id, ids.clone()).await?;
            if known.len() != ids.len() {
                return Err(AppError::field("news", "unknown"));
            }
            Some(ids)
        }
        Patch::Null => Some(Vec::new()),
        Patch::Missing => None,
    };
    Ok(Resolved {
        topic_ids,
        news_ids,
        tags,
        warnings,
    })
}

/// The supersede bookkeeping of a saved write with `status`: its `target`
/// becomes `superseded` (a retracted write releases it instead), and the
/// `previous` target, when it changed, is restored (see [`restore`]).
async fn apply_supersede(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    target: Option<&AnalysisModel>,
    previous: Option<Uuid>,
    status: AnalysisStatus,
    now: DateTime<Utc>,
) -> Result<(), AppError> {
    match target {
        Some(t) if status != AnalysisStatus::Retracted => {
            let (from, to) = (AnalysisStatus::Active, AnalysisStatus::Superseded);
            repo::transition(txn, space_id, t.id, from, to, now).await?;
        }
        // A retracted analysis releases its target (it may have held it before).
        Some(t) => restore(txn, space_id, t.id).await?,
        None => {}
    }
    if let Some(prev) = previous.filter(|p| Some(*p) != target.map(|t| t.id)) {
        restore(txn, space_id, prev).await?;
    }
    Ok(())
}

/// Creates the analysis `slug` or changes the fields and link sets sent
/// (merged over the stored record, omitted ones kept); `true` when it was
/// created, and the warnings (dropped tags, links that do not resolve).
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: AnalysisInput,
) -> Result<(AnalysisModel, bool, Vec<Warning>), AppError> {
    let slug = validate::slug("slug", slug)?;
    let sources = match &input.sources {
        Patch::Value(s) => Some(sources(s)?),
        Patch::Null => Some(Vec::new()),
        Patch::Missing => None,
    };
    if let Patch::Value(t) = &input.topics {
        validate::at_most("topics", t, validate::TOPICS_MAX)?;
    }
    if let Patch::Value(n) = &input.news {
        validate::at_most("news", n, NEWS_MAX)?;
    }

    let txn = db.begin().await?;
    lock_space(&txn, space_id).await?;
    let existing = find(&txn, space_id, &slug).await?;
    let cur = existing.as_ref();
    let fields = input.merge(cur)?;
    let Resolved {
        topic_ids,
        news_ids,
        tags,
        warnings,
    } = resolve_links(&txn, space_id, &input, cur).await?;
    let target = supersedes(&txn, space_id, &slug, &input.supersedes, cur).await?;
    let id = cur.map_or_else(Uuid::new_v4, |a| a.id);
    if let Some(t) = &target {
        let edges = repo::supersede_edges(&txn, space_id).await?;
        if creates_cycle(&edges, id, t.id) {
            return Err(AppError::Conflict("supersede_cycle"));
        }
    }
    let superseded_by_other = match cur {
        Some(a) => repo::held(&txn, space_id, a.id).await?,
        None => false,
    };
    let status = stored_status(fields.requested, superseded_by_other)?;
    let now = Utc::now();
    let created = existing.is_none();
    let previous = cur.and_then(|a| a.supersedes_id);
    let texts_changed = cur.is_none_or(|a| a.summary != fields.summary || a.body != fields.body);
    let record = AnalysisModel {
        id,
        space_id,
        slug,
        title: fields.title,
        summary: fields.summary,
        body: fields.body,
        status,
        supersedes_id: target.as_ref().map(|t| t.id),
        relevance: fields.relevance,
        impact: fields.impact,
        confidence: fields.confidence,
        tags,
        keywords: fields.keywords,
        created_at: now,
        updated_at: now,
    };
    // `None` (the slug taken meanwhile) cannot happen under the space row's lock.
    let saved = repo::save(&txn, existing, record)
        .await?
        .ok_or(AppError::Conflict("conflict"))?;
    let id = saved.id;
    let now = saved.updated_at;
    let sources = sources.map(|s| {
        s.into_iter()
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
            .collect()
    });
    let links = Links {
        topic_ids: topic_ids.as_deref(),
        sources,
        news_ids: news_ids.as_deref(),
    };
    repo::replace_links(&txn, space_id, id, links).await?;
    if let Some(ids) = news_ids.filter(|n| !n.is_empty()) {
        news::repo::mark_analyzed(&txn, space_id, ids, Utc::now()).await?;
    }

    apply_supersede(&txn, space_id, target.as_ref(), previous, status, now).await?;
    // Last in the lock order: the record's link rows.
    let from = LinkSource {
        kind: LinkFrom::Analysis,
        id,
    };
    let texts = [("summary", saved.summary.as_str()), ("body", &saved.body)];
    let mut warnings = warnings;
    let found = links::service::replace(&txn, space_id, from, &texts, texts_changed).await?;
    warnings.extend(found);
    txn.commit().await?;
    Ok((saved, created, warnings))
}

/// Deletes the analysis and restores the one it superseded (see [`restore`]).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    let txn = db.begin().await?;
    lock_space(&txn, space_id).await?;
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
