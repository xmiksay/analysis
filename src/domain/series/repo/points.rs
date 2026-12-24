//! Data access of `series_points`; the callers hold the series row's lock
//! for every write (`super::find_for_update`), so `point_count` stays exact.
//! Reads take one field ([`source`]); the derived `gap_pct`: [`super::gaps`].

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use super::gaps;
use crate::domain::series::period::Period;
use crate::domain::series::points::Read;
use crate::domain::series::{Agg, Bucket, Point, PointField};
use crate::repo_util::Sql;

/// A point read: its time, the field's value and the stored OHLCV.
#[derive(Debug, FromQueryResult)]
struct Row {
    ts: DateTime<Utc>,
    value: f64,
    open: Option<f64>,
    high: Option<f64>,
    low: Option<f64>,
    close: Option<f64>,
    volume: Option<f64>,
}

impl From<Row> for Point {
    fn from(r: Row) -> Self {
        Point {
            ts: r.ts,
            value: r.value,
            open: r.open,
            high: r.high,
            low: r.low,
            close: r.close,
            volume: r.volume,
        }
    }
}

/// The OHLCV columns of a [`Row`] read from one row of [`source`] (`close`
/// only with an open).
const OHLCV: &str = "open, high, low, CASE WHEN open IS NOT NULL THEN value END AS close, volume";

/// The stored column of a field (`gap_pct` is derived by [`gaps::rows`]).
fn column(field: PointField) -> &'static str {
    match field {
        PointField::Close => "value",
        PointField::Open => "open",
        PointField::High => "high",
        PointField::Low => "low",
        PointField::Volume => "volume",
        PointField::GapPct => "gap_pct",
    }
}

/// The period's points that have `field`, as a derived table `src` of
/// `ts, v` (the field), `value`, `open`, `high`, `low`, `volume`.
fn source(q: &mut Sql, space_id: Uuid, series_id: Uuid, field: PointField, p: Period) -> String {
    let col = column(field);
    let rows = match field {
        PointField::GapPct => {
            let g = gaps::rows(q, space_id, series_id, p);
            format!("SELECT ts, value, open, high, low, volume, gap_pct FROM ({g}) g")
        }
        _ => {
            let w = scoped(q, space_id, series_id, p);
            format!("SELECT ts, value, open, high, low, volume FROM series_points WHERE {w}")
        }
    };
    format!(
        "(SELECT ts, {col} AS v, value, open, high, low, volume FROM ({rows}) r \
         WHERE {col} IS NOT NULL) src"
    )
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

/// Inserts the points, or replaces the whole point of a time already stored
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
    // sea-orm cannot bind a NULL inside an array: NaN stands for it (a
    // written number is never NaN) and `NULLIF` turns it back.
    let mut floats = |f: fn(&Point) -> Option<f64>| {
        q.bind(
            points
                .iter()
                .map(|p| f(p).unwrap_or(f64::NAN))
                .collect::<Vec<_>>(),
        )
    };
    let v = floats(|p| Some(p.value));
    let (o, h, l, vol) = (
        floats(|p| p.open),
        floats(|p| p.high),
        floats(|p| p.low),
        floats(|p| p.volume),
    );
    let nan = "'NaN'::float8";
    q.push(&format!(
        "INSERT INTO series_points (space_id, series_id, ts, value, open, high, low, volume) \
         SELECT {s}, {id}, u.ts, u.v, nullif(u.o, {nan}), nullif(u.h, {nan}), \
           nullif(u.l, {nan}), nullif(u.vol, {nan}) \
         FROM unnest({ts}::timestamptz[], {v}::float8[], {o}::float8[], {h}::float8[], \
           {l}::float8[], {vol}::float8[]) AS u(ts, v, o, h, l, vol) \
         ON CONFLICT (space_id, series_id, ts) DO UPDATE SET value = EXCLUDED.value, \
           open = EXCLUDED.open, high = EXCLUDED.high, low = EXCLUDED.low, \
           volume = EXCLUDED.volume"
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

/// The latest `limit` points (or buckets) of the period that have `field`,
/// newest first.
pub async fn latest(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    read: Read,
    p: Period,
    limit: u64,
) -> anyhow::Result<Vec<Point>> {
    let mut q = Sql::new("");
    let src = source(&mut q, space_id, series_id, read.field, p);
    let unit = match read.bucket {
        Bucket::None => None,
        Bucket::Day => Some("day"),
        Bucket::Week => Some("week"),
        Bucket::Month => Some("month"),
    };
    let lim = q.bind(i64::try_from(limit).unwrap_or(i64::MAX));
    match unit {
        None => q.push(&format!(
            "SELECT ts, v AS value, {OHLCV} FROM {src} ORDER BY ts DESC LIMIT {lim}"
        )),
        Some(unit) => {
            // A mean as sum / count: float8 `avg` also sums squares, which
            // overflows far below the values' limit.
            let value = match read.agg {
                Agg::Avg => "sum(v) / count(*)",
                Agg::Min => "min(v)",
                Agg::Max => "max(v)",
                Agg::Sum => "sum(v)",
                Agg::First => "(array_agg(v ORDER BY ts))[1]",
                Agg::Last => "(array_agg(v ORDER BY ts DESC))[1]",
            };
            // The candle of the points that have OHLC, whatever `fn`.
            q.push(&format!(
                "SELECT b AS ts, {value} AS value, \
                   (array_agg(open ORDER BY ts) FILTER (WHERE open IS NOT NULL))[1] AS open, \
                   max(high) AS high, min(low) AS low, \
                   (array_agg(value ORDER BY ts DESC) FILTER (WHERE open IS NOT NULL))[1] \
                     AS close, \
                   sum(volume) AS volume \
                 FROM (SELECT date_trunc('{unit}', ts, 'UTC') AS b, * FROM {src}) p \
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

/// Points in the period (that have the field), the field's sum, and the
/// first and last time.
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
    field: PointField,
    p: Period,
) -> anyhow::Result<Span> {
    let mut q = Sql::new("");
    let src = source(&mut q, space_id, series_id, field, p);
    q.push(&format!(
        "SELECT count(*) AS count, sum(v) AS sum, min(ts) AS first, max(ts) AS last FROM {src}"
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
    field: PointField,
    p: Period,
    pick: Pick,
) -> anyhow::Result<Option<Point>> {
    let mut q = Sql::new("");
    let src = source(&mut q, space_id, series_id, field, p);
    let order = match pick {
        Pick::First => "ts",
        Pick::Last => "ts DESC",
        Pick::Min => "v, ts",
        Pick::Max => "v DESC, ts",
    };
    q.push(&format!(
        "SELECT ts, v AS value, {OHLCV} FROM {src} ORDER BY {order} LIMIT 1"
    ));
    Ok(q.all::<Row>(db).await?.pop().map(Point::from))
}

#[derive(Debug, FromQueryResult)]
struct LastRow {
    series_id: Uuid,
    #[sea_orm(nested)]
    point: Row,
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
        "SELECT i.id AS series_id, p.* FROM unnest({ids}::uuid[]) AS i(id) \
         CROSS JOIN LATERAL (SELECT ts, value, {OHLCV} FROM series_points \
           WHERE space_id = {s} AND series_id = i.id ORDER BY ts DESC LIMIT 1) p"
    ));
    Ok(q.all::<LastRow>(db)
        .await?
        .into_iter()
        .map(|r| (r.series_id, Point::from(r.point)))
        .collect())
}
