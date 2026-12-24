//! `GET /api/series/snapshot`: the series of a topic (incl. subtopics) or of a
//! slug list, ≤ 50 by slug, summed up for the agent.

use chrono::Utc;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::by_slugs;
use crate::domain::series::repo::snapshot as repo;
use crate::domain::series::snapshot::{Horizons, MAX_ROWS, SeriesSnapshot, SeriesSnapshotQuery};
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

pub async fn snapshot(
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
    let mut facts = repo::facts(db, space_id, topic, slugs, Horizons::at(now)).await?;
    let truncated = facts.len() as u64 > MAX_ROWS;
    facts.truncate(usize::try_from(MAX_ROWS).unwrap_or(usize::MAX));
    Ok(SeriesSnapshot {
        as_of: now,
        rows: facts.into_iter().map(|f| f.row()).collect(),
        truncated,
    })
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
        assert!(slugs(&many[..50].join(",")).is_ok());
    }
}
