//! Series reads and writes: the list, one series, upsert by slug (merged
//! over the stored series, its topic links replaced when sent), delete; the
//! points: [`points`].
//!
//! Locks: a series write holds its row (`FOR NO KEY UPDATE`); a new series
//! is created under the space row's lock (the [`MAX_SERIES`] cap), and its
//! row looked up again under it. Then its topics `FOR KEY SHARE` (a topic
//! delete waits for the write or makes it a 422), then its link rows.

pub mod points;

use std::collections::HashMap;

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, SeriesModel};
use super::{MAX_SERIES, Series, SeriesInput, SeriesListQuery, SeriesRef, SeriesSummary};
use crate::domain::paging::{Page, Paged};
use crate::domain::{topics, validate};
use crate::error::AppError;
use crate::patch::Patch;
use crate::space;

/// The series of a path slug, or 404.
pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<SeriesModel, AppError> {
    let slug = validate::path_slug(slug)?;
    repo::find(db, space_id, slug)
        .await?
        .ok_or(AppError::NotFound)
}

/// The series of `slugs` (unordered; unknown ones left out).
pub async fn by_slugs(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slugs: &[String],
) -> Result<Vec<SeriesModel>, AppError> {
    Ok(repo::by_slugs(db, space_id, slugs).await?)
}

/// Topic slugs per series of `ids` (`None`: every series of the space).
async fn topic_slugs(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Option<Vec<Uuid>>,
) -> Result<HashMap<Uuid, Vec<String>>, AppError> {
    let mut out: HashMap<Uuid, Vec<String>> = HashMap::new();
    for l in repo::topic_links(db, space_id, ids).await? {
        out.entry(l.series_id).or_default().push(l.slug);
    }
    Ok(out)
}

/// Series slugs per topic id (the topic list).
pub async fn by_topic(
    db: &impl ConnectionTrait,
    space_id: Uuid,
) -> Result<HashMap<Uuid, Vec<String>>, AppError> {
    let mut out: HashMap<Uuid, Vec<String>> = HashMap::new();
    for l in repo::topic_links(db, space_id, None).await? {
        out.entry(l.topic_id).or_default().push(l.series_slug);
    }
    Ok(out)
}

/// The series linked to the topic `topic` (the topic detail).
pub async fn of_topic(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic: Uuid,
) -> Result<Vec<SeriesRef>, AppError> {
    Ok(repo::of_topic(db, space_id, topic)
        .await?
        .into_iter()
        .map(|s| SeriesRef {
            slug: s.slug,
            name: s.name,
            unit: s.unit,
        })
        .collect())
}

/// One page of the series by slug (`topic`: incl. its subtopics).
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    q: &SeriesListQuery,
) -> Result<Paged<SeriesSummary>, AppError> {
    let page = Page::new(q.limit, q.offset)?;
    let topic = match q.topic.as_deref() {
        Some(slug) => Some(
            topics::service::by_slugs(db, space_id, "topic", &[slug.to_string()])
                .await?
                .first()
                .map(|t| t.id)
                .ok_or_else(|| AppError::field("topic", "unknown"))?,
        ),
        None => None,
    };
    let (rows, total) = repo::page(db, space_id, topic, page.limit, page.offset).await?;
    let mut topics = topic_slugs(db, space_id, Some(rows.iter().map(|s| s.id).collect())).await?;
    let items = rows
        .into_iter()
        .map(|s| SeriesSummary {
            topics: topics.remove(&s.id).unwrap_or_default(),
            slug: s.slug,
            name: s.name,
            unit: s.unit,
            point_count: u64::try_from(s.point_count).unwrap_or(0),
            updated_at: s.updated_at,
        })
        .collect();
    Ok(Paged { items, total })
}

/// The view of `s`: its topics and its first and last point.
pub async fn view(db: &impl ConnectionTrait, s: SeriesModel) -> Result<Series, AppError> {
    let topics = topic_slugs(db, s.space_id, Some(vec![s.id]))
        .await?
        .remove(&s.id)
        .unwrap_or_default();
    let (first, last) = points::ends(db, &s).await?;
    Ok(Series {
        slug: s.slug,
        name: s.name,
        unit: s.unit,
        description: s.description,
        topics,
        point_count: u64::try_from(s.point_count).unwrap_or(0),
        first,
        last,
        created_at: s.created_at,
        updated_at: s.updated_at,
    })
}

/// Creates the series `slug` or changes the fields sent (merged over the
/// stored series; `topics` sent replaces the links); `true` when created.
/// The view is read in the write's transaction.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: SeriesInput,
) -> Result<(Series, bool), AppError> {
    let slug = validate::slug("slug", slug)?;
    if let Patch::Value(t) = &input.topics {
        validate::at_most("topics", t, validate::TOPICS_MAX)?;
    }
    let now = Utc::now();
    let txn = db.begin().await?;
    let mut existing = repo::find_for_update(&txn, space_id, &slug).await?;
    if existing.is_none() {
        space::service::lock(&txn, space_id).await?;
        existing = repo::find_for_update(&txn, space_id, &slug).await?;
    }
    let fields = input.merge(existing.as_ref())?;
    let topics = match &input.topics {
        Patch::Missing => None,
        Patch::Null => Some(Vec::new()),
        Patch::Value(slugs) => {
            Some(topics::service::for_link(&txn, space_id, "topics", slugs).await?)
        }
    };
    let (saved, created) = match existing {
        Some(s) => (repo::update(&txn, s, fields, now).await?, false),
        None => {
            if repo::count(&txn, space_id).await? >= MAX_SERIES {
                return Err(AppError::Unprocessable("too_many_series"));
            }
            (
                repo::insert(&txn, space_id, &slug, fields, now).await?,
                true,
            )
        }
    };
    if let Some(topics) = topics {
        let ids: Vec<Uuid> = topics.iter().map(|t| t.id).collect();
        repo::replace_topics(&txn, space_id, saved.id, &ids).await?;
    }
    let view = view(&txn, saved).await?;
    txn.commit().await?;
    Ok((view, created))
}

/// Deletes the series with its points and topic links (a malformed slug or
/// none: 404). Waits for a write holding the series.
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    let slug = validate::path_slug(slug)?;
    if repo::delete(db, space_id, slug).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}
