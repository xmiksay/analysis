//! `GET /api/series/snapshot`: the series of a topic (incl. subtopics) or of a
//! slug list, ≤ 200 by slug (with the number matched), summed up; cached per process.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use chrono::Utc;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::by_slugs;
use crate::domain::series::repo::{self as series_repo, snapshot as repo};
use crate::domain::series::snapshot::{
    Horizons, MAX_ROWS, SeriesSnapshot, SeriesSnapshotQuery, SnapshotTopic, window_starts,
};
use crate::domain::series::snapshot_cache::{Key, SnapshotCache};
use crate::domain::topics;
use crate::error::AppError;

/// The slugs of a `series` filter: comma-separated, blanks ignored; over
/// [`MAX_ROWS`]: 422 `series` = `too_many`.
fn slugs(raw: &str) -> Result<Vec<String>, AppError> {
    let mut out: Vec<String> = Vec::new();
    for s in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if !out.iter().any(|o| o == s) {
            out.push(s.to_string());
        }
    }
    if out.len() as u64 > MAX_ROWS {
        return Err(AppError::field("series", "too_many"));
    }
    Ok(out)
}

/// The cache key of a query: its filters normalized (the slug list as a set).
fn cache_key(space_id: Uuid, q: &SeriesSnapshotQuery) -> Result<Key, AppError> {
    let mut series = slugs(q.series.as_deref().unwrap_or_default())?;
    series.sort();
    let key = format!(
        "{}|{}|{}|{}",
        q.topic.as_deref().unwrap_or_default(),
        series.join(","),
        q.pinned == Some(true),
        q.spark == Some(true)
    );
    Ok((space_id, key))
}

/// The snapshot of `q`, from `cache` while fresh (a failure is not kept).
pub async fn snapshot(
    db: &impl ConnectionTrait,
    cache: &SnapshotCache,
    space_id: Uuid,
    q: &SeriesSnapshotQuery,
) -> Result<Arc<SeriesSnapshot>, AppError> {
    let key = cache_key(space_id, q)?;
    if let Some(hit) = cache.get(&key, Instant::now()) {
        return Ok(hit);
    }
    let generation = cache.generation(space_id);
    let snap = Arc::new(read(db, space_id, q).await?);
    cache.put(key, snap.clone(), generation, Instant::now());
    Ok(snap)
}

async fn read(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    q: &SeriesSnapshotQuery,
) -> Result<SeriesSnapshot, AppError> {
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
    let slugs = match q.series.as_deref() {
        Some(raw) => {
            let slugs = slugs(raw)?;
            if slugs.is_empty() {
                None
            } else if by_slugs(db, space_id, &slugs).await?.len() != slugs.len() {
                return Err(AppError::field("series", "unknown"));
            } else {
                Some(slugs)
            }
        }
        None => None,
    };
    let now = Utc::now();
    let h = Horizons::at(now);
    let pinned = q.pinned == Some(true);
    let (mut facts, total) = repo::facts(db, space_id, topic, slugs, pinned, h).await?;
    // The changes count back from each series' last point, not from now.
    let starts = facts
        .iter()
        .filter_map(|f| Some((f.id, window_starts(f.last?.ts)?)))
        .collect();
    let mut bases = repo::bases(db, space_id, starts).await?;
    for f in &mut facts {
        if let Some([m, y, y5]) = bases.remove(&f.id) {
            (f.base_1m, f.base_1y, f.base_5y) = (m, y, y5);
        }
    }
    let truncated = total > facts.len() as u64;
    let ids: Vec<Uuid> = facts.iter().map(|f| f.id).collect();
    let mut sparks = match q.spark {
        Some(true) => Some(repo::weekly_last(db, space_id, ids.clone(), h.weeks_52).await?),
        _ => None,
    };
    let mut topics = row_topics(db, space_id, ids).await?;
    let rows = facts
        .into_iter()
        .map(|f| {
            let id = f.id;
            let mut row = f.row();
            row.topics = topics.remove(&id).unwrap_or_default();
            row.spark = sparks.as_mut().map(|s| s.remove(&id).unwrap_or_default());
            row
        })
        .collect();
    Ok(SeriesSnapshot {
        as_of: now,
        rows,
        total,
        truncated,
    })
}

/// The linked topics of each series of `ids`, by slug, with their titles.
async fn row_topics(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Vec<Uuid>,
) -> Result<HashMap<Uuid, Vec<SnapshotTopic>>, AppError> {
    let links = series_repo::topic_links(db, space_id, Some(ids)).await?;
    let mut out: HashMap<Uuid, Vec<SnapshotTopic>> = HashMap::new();
    for l in links {
        out.entry(l.series_id).or_default().push(SnapshotTopic {
            slug: l.slug,
            title: l.title,
        });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn series_filters_are_slug_lists() {
        assert_eq!(slugs(" a, b,,a ,").expect("ok"), ["a", "b"]);
        assert!(slugs("").expect("empty").is_empty());
        let many: Vec<String> = (0..=MAX_ROWS).map(|i| format!("s{i}")).collect();
        assert!(slugs(&many.join(",")).is_err());
        assert!(slugs(&many[..200].join(",")).is_ok());
    }
}
