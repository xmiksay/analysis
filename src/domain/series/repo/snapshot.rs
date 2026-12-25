//! The agent's summary of up to [`MAX_ROWS`] series in one statement: per
//! series a bounded set of primary-key probes (the last point, the one
//! before it within [`DAY_CHANGE_MAX_DAYS`]) and short range scans (52
//! weeks for min / max, 3 months of volume, the last month's gaps; a `%`
//! series also scans back over its current run of equal values). A second
//! statement probes the bases of the changes, whose windows count back from
//! each series' last point ([`bases`]).

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use super::gaps;
use crate::domain::kinds::SeriesPolarity;
use crate::domain::series::Point;
use crate::domain::series::snapshot::{DAY_CHANGE_MAX_DAYS, Facts, Horizons, MAX_ROWS};
use crate::repo_util::{Sql, subtree};

#[derive(Debug, FromQueryResult)]
struct Row {
    id: Uuid,
    slug: String,
    name: String,
    unit: String,
    last_ts: Option<DateTime<Utc>>,
    last_value: Option<f64>,
    last_open: Option<f64>,
    last_high: Option<f64>,
    last_low: Option<f64>,
    last_volume: Option<f64>,
    prev_value: Option<f64>,
    min_ts: Option<DateTime<Utc>>,
    min_value: Option<f64>,
    max_ts: Option<DateTime<Utc>>,
    max_value: Option<f64>,
    avg_volume: Option<f64>,
    gap_ts: Option<DateTime<Utc>>,
    gap_pct: Option<f64>,
    last_change: Option<DateTime<Utc>>,
    pinned: bool,
    polarity: SeriesPolarity,
    total: i64,
}

fn point(ts: Option<DateTime<Utc>>, value: Option<f64>) -> Option<Point> {
    Some(Point::new(ts?, value?))
}

impl From<Row> for Facts {
    fn from(r: Row) -> Self {
        let last = point(r.last_ts, r.last_value).map(|p| Point {
            open: r.last_open,
            high: r.last_high,
            low: r.last_low,
            close: r.last_open.map(|_| p.value),
            volume: r.last_volume,
            ..p
        });
        Facts {
            id: r.id,
            slug: r.slug,
            name: r.name,
            unit: r.unit,
            last,
            prev: r.prev_value,
            base_1m: None,
            base_1y: None,
            base_5y: None,
            min_52w: point(r.min_ts, r.min_value),
            max_52w: point(r.max_ts, r.max_value),
            avg_volume_3m: r.avg_volume,
            max_gap: r.gap_ts.map(|at| (at, r.gap_pct)),
            last_change: r.last_change,
            pinned: r.pinned,
            polarity: r.polarity,
        }
    }
}

/// The facts of the first [`MAX_ROWS`] of the space's series by slug
/// (`topic`: linked to it or a subtopic; `slugs`: only these; `pinned`: only
/// pinned ones) and how many matched in all.
pub async fn facts(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic: Option<Uuid>,
    slugs: Option<Vec<String>>,
    pinned: bool,
    h: Horizons,
) -> anyhow::Result<(Vec<Facts>, u64)> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let mut filter = String::new();
    if let Some(t) = topic {
        let t = q.bind(t);
        filter.push_str(&format!(
            " AND id IN (SELECT st.series_id FROM series_topics st \
               WHERE st.space_id = {s} AND st.topic_id IN {})",
            subtree(&s, &t)
        ));
    }
    if let Some(slugs) = slugs {
        filter.push_str(&format!(" AND slug = ANY({}::text[])", q.bind(slugs)));
    }
    if pinned {
        filter.push_str(" AND pinned");
    }
    let lim = q.bind(i64::try_from(MAX_ROWS).unwrap_or(i64::MAX));
    let (m1, w52, m3) = (q.bind(h.month), q.bind(h.weeks_52), q.bind(h.months_3));
    let of = format!("FROM series_points p WHERE p.space_id = {s} AND p.series_id = s.id");
    let month_gaps = gaps::rows_of(&s, "s.id", Some(&m1), None);
    q.push(&format!(
        "WITH s AS (SELECT id, slug, name, unit, pinned, polarity, count(*) OVER () AS total FROM series WHERE space_id = {s}{filter} \
           ORDER BY slug LIMIT {lim}) \
         SELECT s.id, s.slug, s.name, s.unit, s.pinned, s.polarity, s.total, l.ts AS last_ts, l.value AS last_value, \
           l.open AS last_open, l.high AS last_high, l.low AS last_low, \
           l.volume AS last_volume, \
           (SELECT value {of} AND p.ts < l.ts \
              AND p.ts >= l.ts - interval '{DAY_CHANGE_MAX_DAYS} days' \
              ORDER BY p.ts DESC LIMIT 1) AS prev_value, \
           mn.ts AS min_ts, mn.value AS min_value, mx.ts AS max_ts, mx.value AS max_value, \
           (SELECT sum(volume) / count(volume) {of} AND p.ts >= {m3} \
              AND p.volume IS NOT NULL) AS avg_volume, \
           g.ts AS gap_ts, g.gap_pct, \
           CASE WHEN s.unit = '%' AND l.ts IS NOT NULL THEN \
             (SELECT min(p.ts) {of} AND p.ts > coalesce(d.ts, '-infinity')) END AS last_change \
         FROM s \
         LEFT JOIN LATERAL (SELECT ts, value, open, high, low, volume {of} \
           ORDER BY p.ts DESC LIMIT 1) l ON true \
         LEFT JOIN LATERAL (SELECT ts, value {of} AND p.ts >= {w52} \
           ORDER BY p.value, p.ts LIMIT 1) mn ON true \
         LEFT JOIN LATERAL (SELECT ts, value {of} AND p.ts >= {w52} \
           ORDER BY p.value DESC, p.ts LIMIT 1) mx ON true \
         LEFT JOIN LATERAL (SELECT ts, gap_pct FROM ({month_gaps}) mg WHERE gap IS NOT NULL \
           ORDER BY abs(gap) DESC, ts LIMIT 1) g ON true \
         LEFT JOIN LATERAL (SELECT p.ts {of} AND p.value <> l.value \
           ORDER BY p.ts DESC LIMIT 1) d ON s.unit = '%' \
         ORDER BY s.slug"
    ));
    let rows = q.all::<Row>(db).await?;
    // The window counts every match before the limit.
    let total = rows
        .first()
        .map_or(0, |r| u64::try_from(r.total).unwrap_or(0));
    Ok((rows.into_iter().map(Facts::from).collect(), total))
}

#[derive(Debug, FromQueryResult)]
struct BaseRow {
    id: Uuid,
    base_1m: Option<f64>,
    base_1y: Option<f64>,
    base_5y: Option<f64>,
}

/// Per series of `starts` the value of its last point at or before each of
/// the three window starts (a primary-key probe each; `None`: no point that old).
pub async fn bases(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    starts: Vec<(Uuid, [DateTime<Utc>; 3])>,
) -> anyhow::Result<HashMap<Uuid, [Option<f64>; 3]>> {
    if starts.is_empty() {
        return Ok(HashMap::new());
    }
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let ids: Vec<Uuid> = starts.iter().map(|(id, _)| *id).collect();
    let col = |i: usize| starts.iter().map(|(_, w)| w[i]).collect::<Vec<_>>();
    let (ids, m1, y1, y5) = (q.bind(ids), q.bind(col(0)), q.bind(col(1)), q.bind(col(2)));
    let before = |bound: &str| {
        format!(
            "(SELECT value FROM series_points p WHERE p.space_id = {s} AND p.series_id = w.id \
               AND p.ts <= w.{bound} ORDER BY p.ts DESC LIMIT 1)"
        )
    };
    q.push(&format!(
        "SELECT w.id, {} AS base_1m, {} AS base_1y, {} AS base_5y \
         FROM unnest({ids}::uuid[], {m1}::timestamptz[], {y1}::timestamptz[], {y5}::timestamptz[]) \
           AS w(id, m1, y1, y5)",
        before("m1"),
        before("y1"),
        before("y5"),
    ));
    let rows = q.all::<BaseRow>(db).await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.id, [r.base_1m, r.base_1y, r.base_5y]))
        .collect())
}

#[derive(Debug, FromQueryResult)]
struct WeekRow {
    series_id: Uuid,
    value: f64,
}

/// The last value of each ISO week (UTC) from `from` per series of `ids`,
/// oldest first: one bounded scan of the period (52 weeks of points).
pub async fn weekly_last(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Vec<Uuid>,
    from: DateTime<Utc>,
) -> anyhow::Result<HashMap<Uuid, Vec<f64>>> {
    let mut out: HashMap<Uuid, Vec<f64>> = HashMap::new();
    if ids.is_empty() {
        return Ok(out);
    }
    let mut q = Sql::new("");
    let (s, ids, from) = (q.bind(space_id), q.bind(ids), q.bind(from));
    q.push(&format!(
        "SELECT series_id, (array_agg(value ORDER BY ts DESC))[1] AS value \
         FROM series_points WHERE space_id = {s} AND series_id = ANY({ids}::uuid[]) \
           AND ts >= {from} \
         GROUP BY series_id, date_trunc('week', ts, 'UTC') \
         ORDER BY series_id, date_trunc('week', ts, 'UTC')"
    ));
    for r in q.all::<WeekRow>(db).await? {
        out.entry(r.series_id).or_default().push(r.value);
    }
    Ok(out)
}
