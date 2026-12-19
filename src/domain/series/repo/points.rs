//! Data access of `series_points`; the callers hold the series row's lock
//! for every write (`super::find_for_update`), so `point_count` stays exact.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::domain::series::period::Period;
use crate::domain::series::{Agg, Bucket, Point};
use crate::repo_util::Sql;

#[derive(Debug, FromQueryResult)]
struct Row {
    ts: DateTime<Utc>,
    value: f64,
}

impl From<Row> for Point {
    fn from(r: Row) -> Self {
        Point {
            ts: r.ts,
            value: r.value,
        }
    }
}

/// `space_id = … AND series_id = …` and the period's bounds on `ts`.
fn scoped(q: &mut Sql, space_id: Uuid, series_id: Uuid, p: Period) -> String {
    let (s, id) = (q.bind(space_id), q.bind(series_id));
    let mut w = format!("space_id = {s} AND series_id = {id}");
    if let Some(from) = p.from {
        w.push_str(&format!(" AND ts >= {}", q.bind(from)));
    }
    if let Some(to) = p.to {
        w.push_str(&format!(" AND ts <= {}", q.bind(to)));
    }
    w
}

/// How many of the times `ts` the series has already.
pub async fn existing(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    ts: Vec<DateTime<Utc>>,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("SELECT count(*) FROM series_points WHERE ");
    let w = scoped(&mut q, space_id, series_id, Period::default());
    let ts = q.bind(ts);
    q.push(&format!("{w} AND ts = ANY({ts}::timestamptz[])"));
    q.count(db).await
}

/// Inserts the points, or replaces the value of a time already stored
/// (`points` has distinct times: one statement may not touch a row twice).
pub async fn upsert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    points: &[Point],
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (s, id) = (q.bind(space_id), q.bind(series_id));
    let ts = q.bind(points.iter().map(|p| p.ts).collect::<Vec<_>>());
    let v = q.bind(points.iter().map(|p| p.value).collect::<Vec<_>>());
    q.push(&format!(
        "INSERT INTO series_points (space_id, series_id, ts, value) \
         SELECT {s}, {id}, u.ts, u.v FROM unnest({ts}::timestamptz[], {v}::float8[]) AS u(ts, v) \
         ON CONFLICT (space_id, series_id, ts) DO UPDATE SET value = EXCLUDED.value"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// Adds `delta` to the series' `point_count` (its row locked by the caller)
/// and moves `updated_at`; the new count.
pub async fn add_count(
    db: &impl ConnectionTrait,
    series_id: Uuid,
    delta: i64,
    now: DateTime<Utc>,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let (d, at, id) = (q.bind(delta), q.bind(now), q.bind(series_id));
    q.push(&format!(
        "UPDATE series SET point_count = point_count + {d}, updated_at = {at} \
         WHERE id = {id} RETURNING point_count"
    ));
    q.count(db).await
}

/// Deletes the points of the period; how many.
pub async fn delete(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    p: Period,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("DELETE FROM series_points WHERE ");
    let w = scoped(&mut q, space_id, series_id, p);
    q.push(&w);
    Ok(db.execute(q.stmt()).await?.rows_affected())
}

/// The latest `limit` points (or buckets) of the period, newest first.
pub async fn latest(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    p: Period,
    bucket: Bucket,
    agg: Agg,
    limit: u64,
) -> anyhow::Result<Vec<Point>> {
    let mut q = Sql::new("");
    let w = scoped(&mut q, space_id, series_id, p);
    let unit = match bucket {
        Bucket::None => None,
        Bucket::Day => Some("day"),
        Bucket::Week => Some("week"),
        Bucket::Month => Some("month"),
    };
    let lim = q.bind(i64::try_from(limit).unwrap_or(i64::MAX));
    match unit {
        None => q.push(&format!(
            "SELECT ts, value FROM series_points WHERE {w} ORDER BY ts DESC LIMIT {lim}"
        )),
        Some(unit) => {
            // A mean as sum / count: float8 `avg` also sums squares, which
            // overflows far below the values' limit.
            let value = match agg {
                Agg::Avg => "sum(value) / count(*)",
                Agg::Min => "min(value)",
                Agg::Max => "max(value)",
                Agg::Sum => "sum(value)",
                Agg::First => "(array_agg(value ORDER BY ts))[1]",
                Agg::Last => "(array_agg(value ORDER BY ts DESC))[1]",
            };
            q.push(&format!(
                "SELECT b AS ts, {value} AS value FROM \
                   (SELECT date_trunc('{unit}', ts, 'UTC') AS b, ts, value \
                    FROM series_points WHERE {w}) p \
                 GROUP BY b ORDER BY b DESC LIMIT {lim}"
            ))
        }
    };
    Ok(q.all::<Row>(db)
        .await?
        .into_iter()
        .map(Point::from)
        .collect())
}

/// Points in the period, their sum, and the first and last time.
#[derive(Debug, Default, FromQueryResult)]
pub struct Span {
    pub count: i64,
    pub sum: Option<f64>,
    pub first: Option<DateTime<Utc>>,
    pub last: Option<DateTime<Utc>>,
}

pub async fn span(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    p: Period,
) -> anyhow::Result<Span> {
    let mut q = Sql::new("");
    let w = scoped(&mut q, space_id, series_id, p);
    q.push(&format!(
        "SELECT count(*) AS count, sum(value) AS sum, min(ts) AS first, max(ts) AS last \
         FROM series_points WHERE {w}"
    ));
    Ok(q.all::<Span>(db).await?.pop().unwrap_or_default())
}

/// Which point of a period [`one`] reads.
#[derive(Clone, Copy, Debug)]
pub enum Pick {
    First,
    Last,
    /// The lowest value (the earliest such point).
    Min,
    /// The highest value (the earliest such point).
    Max,
}

pub async fn one(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    p: Period,
    pick: Pick,
) -> anyhow::Result<Option<Point>> {
    let mut q = Sql::new("");
    let w = scoped(&mut q, space_id, series_id, p);
    let order = match pick {
        Pick::First => "ts",
        Pick::Last => "ts DESC",
        Pick::Min => "value, ts",
        Pick::Max => "value DESC, ts",
    };
    q.push(&format!(
        "SELECT ts, value FROM series_points WHERE {w} ORDER BY {order} LIMIT 1"
    ));
    Ok(q.all::<Row>(db).await?.pop().map(Point::from))
}

#[derive(Debug, FromQueryResult)]
struct LastRow {
    series_id: Uuid,
    ts: DateTime<Utc>,
    value: f64,
}

/// The last point of each series of `ids` (series without points left out):
/// one statement, one primary-key probe per series.
pub async fn last_of(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Vec<Uuid>,
) -> anyhow::Result<HashMap<Uuid, Point>> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    let mut q = Sql::new("");
    let (s, ids) = (q.bind(space_id), q.bind(ids));
    q.push(&format!(
        "SELECT i.id AS series_id, p.ts, p.value FROM unnest({ids}::uuid[]) AS i(id) \
         CROSS JOIN LATERAL (SELECT ts, value FROM series_points \
           WHERE space_id = {s} AND series_id = i.id ORDER BY ts DESC LIMIT 1) p"
    ));
    Ok(q.all::<LastRow>(db)
        .await?
        .into_iter()
        .map(|r| {
            let p = Point {
                ts: r.ts,
                value: r.value,
            };
            (r.series_id, p)
        })
        .collect())
}
