//! Series reads and writes: the list, one series, upsert by slug (merged
//! over the stored series, its topic links replaced when sent), delete; the
//! points: [`points`], queried: [`query`], summed up: [`snapshot`].
//!
//! Locks: a series write holds its row (`FOR NO KEY UPDATE`); a new series
//! is created under the space row's lock (the [`MAX_SERIES`] cap), and its
//! row looked up again under it. Then its topics `FOR KEY SHARE` (a topic
//! delete waits for the write or makes it a 422), then its link rows.

pub mod points;
pub mod query;
pub mod snapshot;
pub mod sync;

use std::collections::HashMap;

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::points as points_repo;
use super::repo::{self, SeriesModel};
use super::{
    MAX_SERIES, Series, SeriesInput, SeriesListQuery, SeriesRef, SeriesSummary, connector,
};
use crate::domain::kinds::LinkTo;
use crate::domain::links::{self, Target};
use crate::domain::paging::{Page, Paged};
use crate::domain::{topics, validate};
use crate::error::AppError;
use crate::patch::Patch;
use crate::space;

/// Slugs a new series cannot take: `GET /api/series/snapshot` would shadow it.
pub const RESERVED: [&str; 1] = ["snapshot"];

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
    let rows = repo::of_topic(db, space_id, topic).await?;
    let mut last = points_repo::last_of(db, space_id, rows.iter().map(|s| s.id).collect()).await?;
    Ok(rows
        .into_iter()
        .map(|s| SeriesRef {
            last: last.remove(&s.id),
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
    let ids: Vec<Uuid> = rows.iter().map(|s| s.id).collect();
    let mut topics = topic_slugs(db, space_id, Some(ids.clone())).await?;
    let mut last = points_repo::last_of(db, space_id, ids).await?;
    let now = Utc::now();
    let items = rows
        .into_iter()
        .map(|s| {
            let (connector, _, sync) = connector::view(&s, now);
            SeriesSummary {
                topics: topics.remove(&s.id).unwrap_or_default(),
                slug: s.slug,
                name: s.name,
                unit: s.unit,
                point_count: u64::try_from(s.point_count).unwrap_or(0),
                last: last.remove(&s.id),
                connector,
                sync,
                pinned: s.pinned,
                polarity: s.polarity,
                updated_at: s.updated_at,
            }
        })
        .collect();
    Ok(Paged { items, total })
}

/// The view of `s`: its topics, its first and last point and the digests
/// linking it.
pub async fn view(db: &impl ConnectionTrait, s: SeriesModel) -> Result<Series, AppError> {
    let topics = topic_slugs(db, s.space_id, Some(vec![s.id]))
        .await?
        .remove(&s.id)
        .unwrap_or_default();
    let target = Target::new(LinkTo::Series, s.slug.clone());
    let (backlinks, backlinks_total) =
        links::service::backlinks(db, s.space_id, &target, None).await?;
    let (first, last) = points::ends(db, &s).await?;
    let (connector, attribution, sync) = connector::view(&s, Utc::now());
    Ok(Series {
        slug: s.slug,
        name: s.name,
        unit: s.unit,
        description: s.description,
        topics,
        point_count: u64::try_from(s.point_count).unwrap_or(0),
        first,
        last,
        connector,
        attribution,
        sync,
        pinned: s.pinned,
        polarity: s.polarity,
        backlinks,
        backlinks_total,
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
    save(db, space_id, slug, input, false).await
}

/// Creates the series `slug`; one of that slug already: `409 exists`
/// (nothing changed).
pub async fn create(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: SeriesInput,
) -> Result<Series, AppError> {
    Ok(save(db, space_id, slug, input, true).await?.0)
}

async fn save(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: SeriesInput,
    create_only: bool,
) -> Result<(Series, bool), AppError> {
    let slug = validate::slug("slug", slug)?;
    if let Patch::Value(t) = &input.topics {
        validate::at_most("topics", t, validate::TOPICS_MAX)?;
    }
    let connector = sync::validate(&input.connector)?;
    let now = Utc::now();
    let txn = db.begin().await?;
    let mut existing = repo::find_for_update(&txn, space_id, &slug).await?;
    if existing.is_none() {
        space::service::lock(&txn, space_id).await?;
        existing = repo::find_for_update(&txn, space_id, &slug).await?;
    }
    if create_only && existing.is_some() {
        return Err(AppError::Conflict("exists"));
    }
    if existing.is_none() && RESERVED.contains(&slug.as_str()) {
        return Err(AppError::field("slug", "reserved"));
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
    let saved = match connector {
        Some(c) => sync::set(&txn, saved, c).await?,
        None => saved,
    };
    let view = view(&txn, saved).await?;
    txn.commit().await?;
    Ok((view, created))
}

/// Links the series to the topic (already linked: unchanged), under the
/// series' row lock and the topic's `FOR KEY SHARE`; 404 for either unknown.
pub async fn link(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    topic: &str,
    linked: bool,
) -> Result<(), AppError> {
    let slug = validate::path_slug(slug)?;
    let topic = validate::path_slug(topic)?.to_string();
    let txn = db.begin().await?;
    let s = repo::find_for_update(&txn, space_id, slug)
        .await?
        .ok_or(AppError::NotFound)?;
    let t = topics::service::for_link(&txn, space_id, "topic", &[topic])
        .await
        .map_err(|e| match e {
            AppError::Validation(_) => AppError::NotFound,
            e => e,
        })?;
    let Some(t) = t.first() else {
        return Err(AppError::NotFound);
    };
    if linked {
        // Its own link left out: re-linking a linked topic at the cap is a no-op, not a 422.
        let links = repo::topic_count(&txn, space_id, s.id, t.id).await?;
        if links >= validate::TOPICS_MAX as u64 {
            return Err(AppError::field("topics", "too_many"));
        }
        repo::add_topic(&txn, space_id, s.id, t.id).await?;
    } else {
        repo::remove_topic(&txn, space_id, s.id, t.id).await?;
    }
    txn.commit().await?;
    Ok(())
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
