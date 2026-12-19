//! A series' points: the batch upsert (≤ 10 000 per write, ≤ 1 000 000 per
//! series), the period delete, the raw / bucketed read and the one-number
//! query. Writes hold the series row (`FOR NO KEY UPDATE`): the series'
//! writers take turns and its `point_count` stays exact.

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::find;
use crate::domain::series::period::Period;
use crate::domain::series::points::prepare;
use crate::domain::series::repo::points::{self as repo, Pick};
use crate::domain::series::repo::{self as series_repo, SeriesModel};
use crate::domain::series::{
    Agg, Bucket, MAX_POINTS, Point, Points, PointsDeleted, PointsInput, PointsQuery, PointsRange,
    PointsWritten, QueryFn, QueryResult, SeriesQuery, compute,
};
use crate::domain::validate;
use crate::error::AppError;

/// Points of one read: 1–10000, default 1000.
const LIMIT_DEFAULT: u64 = 1000;
const LIMIT_MAX: u64 = 10_000;

/// The series of `slug` locked for a points write (404 when none).
async fn locked(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<SeriesModel, AppError> {
    let slug = validate::path_slug(slug)?;
    series_repo::find_for_update(txn, space_id, slug)
        .await?
        .ok_or(AppError::NotFound)
}

/// Upserts the points by time; past [`MAX_POINTS`] in the series: 422
/// `too_many_points` (nothing written).
pub async fn write(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: &PointsInput,
) -> Result<PointsWritten, AppError> {
    let points = prepare(&input.points)?;
    let txn = db.begin().await?;
    let s = locked(&txn, space_id, slug).await?;
    let ts = points.iter().map(|p| p.ts).collect();
    let existing = repo::existing(&txn, space_id, s.id, ts).await?;
    let written = points.len() as u64;
    let created = written - existing.min(written);
    let new_count = i64::try_from(created).unwrap_or(i64::MAX);
    if s.point_count.saturating_add(new_count) > MAX_POINTS {
        return Err(AppError::Unprocessable("too_many_points"));
    }
    repo::upsert(&txn, space_id, s.id, &points).await?;
    let point_count = repo::add_count(&txn, s.id, new_count, Utc::now()).await?;
    txn.commit().await?;
    Ok(PointsWritten {
        written,
        created,
        point_count,
    })
}

/// Deletes the points of a period (`from` or `to` required: 422 `from` =
/// `required`).
pub async fn delete(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    range: &PointsRange,
) -> Result<PointsDeleted, AppError> {
    let period = Period::parse(range.from.as_deref(), range.to.as_deref(), Utc::now())?;
    if period.from.is_none() && period.to.is_none() {
        return Err(AppError::field("from", "required"));
    }
    let txn = db.begin().await?;
    let s = locked(&txn, space_id, slug).await?;
    let deleted = repo::delete(&txn, space_id, s.id, period).await?;
    let delta = -i64::try_from(deleted).unwrap_or(i64::MAX);
    let point_count = repo::add_count(&txn, s.id, delta, Utc::now()).await?;
    txn.commit().await?;
    Ok(PointsDeleted {
        deleted,
        point_count,
    })
}

/// The latest `limit` points (or buckets) of the period, oldest first, and
/// whether earlier ones were left out.
pub async fn latest(
    db: &impl ConnectionTrait,
    s: &SeriesModel,
    period: Period,
    bucket: Bucket,
    agg: Agg,
    limit: u64,
) -> Result<(Vec<Point>, bool), AppError> {
    let mut points = repo::latest(
        db,
        s.space_id,
        s.id,
        period,
        bucket,
        agg,
        limit.saturating_add(1),
    )
    .await?;
    let truncated = points.len() as u64 > limit;
    points.truncate(usize::try_from(limit).unwrap_or(usize::MAX));
    points.reverse();
    Ok((points, truncated))
}

/// `GET …/points`.
pub async fn read(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    q: &PointsQuery,
) -> Result<Points, AppError> {
    let limit = q.limit.unwrap_or(LIMIT_DEFAULT);
    if limit == 0 || limit > LIMIT_MAX {
        return Err(AppError::field("limit", "out_of_range"));
    }
    let period = Period::parse(q.from.as_deref(), q.to.as_deref(), Utc::now())?;
    let s = find(db, space_id, slug).await?;
    let bucket = q.bucket.unwrap_or_default();
    let agg = (bucket != Bucket::None).then(|| q.agg.unwrap_or_default());
    let (points, truncated) =
        latest(db, &s, period, bucket, agg.unwrap_or_default(), limit).await?;
    Ok(Points {
        series: s.slug,
        unit: s.unit,
        bucket,
        agg,
        from: period.from,
        to: period.to,
        points,
        truncated,
    })
}

/// The number of points of the period and its first and last time (a chart's
/// `auto` bucket).
pub async fn span(
    db: &impl ConnectionTrait,
    s: &SeriesModel,
    period: Period,
) -> Result<repo::Span, AppError> {
    Ok(repo::span(db, s.space_id, s.id, period).await?)
}

/// The series' first and last point.
pub async fn ends(
    db: &impl ConnectionTrait,
    s: &SeriesModel,
) -> Result<(Option<Point>, Option<Point>), AppError> {
    let all = Period::default();
    Ok((
        repo::one(db, s.space_id, s.id, all, Pick::First).await?,
        repo::one(db, s.space_id, s.id, all, Pick::Last).await?,
    ))
}

/// `GET …/query`: one number over the period and the points it rests on.
pub async fn query(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    q: &SeriesQuery,
) -> Result<QueryResult, AppError> {
    let period = Period::parse(q.from.as_deref(), q.to.as_deref(), Utc::now())?;
    let s = find(db, space_id, slug).await?;
    let span = repo::span(db, space_id, s.id, period).await?;
    let one = |pick| repo::one(db, space_id, s.id, period, pick);
    let (first, last) = (one(Pick::First).await?, one(Pick::Last).await?);
    let at = match q.func {
        QueryFn::Min => one(Pick::Min).await?,
        QueryFn::Max => one(Pick::Max).await?,
        _ => None,
    };
    let count = u64::try_from(span.count).unwrap_or(0);
    let mean = span.sum.filter(|_| count > 0).map(|sum| sum / count as f64);
    Ok(QueryResult {
        series: s.slug,
        unit: s.unit,
        func: q.func,
        from: period.from,
        to: period.to,
        value: compute(q.func, first, last, at, mean),
        count,
        first,
        last,
        at,
    })
}
