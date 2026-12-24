//! The agent's summary of up to [`MAX_ROWS`] series in one statement: per
//! series a bounded set of primary-key probes (the last point, the one
//! before it, the last at or before each horizon) and short range scans (52
//! weeks for min / max, 3 months of volume, the last month's gaps; a `%`
//! series also scans back over its current run of equal values).

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use super::gaps;
use crate::domain::series::Point;
use crate::domain::series::snapshot::{Facts, Horizons, MAX_ROWS};
use crate::repo_util::{Sql, subtree};

#[derive(Debug, FromQueryResult)]
struct Row {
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
    base_1m: Option<f64>,
    base_1y: Option<f64>,
    base_5y: Option<f64>,
    min_ts: Option<DateTime<Utc>>,
    min_value: Option<f64>,
    max_ts: Option<DateTime<Utc>>,
    max_value: Option<f64>,
    avg_volume: Option<f64>,
    gap_ts: Option<DateTime<Utc>>,
    gap_pct: Option<f64>,
    last_change: Option<DateTime<Utc>>,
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
            slug: r.slug,
            name: r.name,
            unit: r.unit,
            last,
            prev: r.prev_value,
            base_1m: r.base_1m,
            base_1y: r.base_1y,
            base_5y: r.base_5y,
            min_52w: point(r.min_ts, r.min_value),
            max_52w: point(r.max_ts, r.max_value),
            avg_volume_3m: r.avg_volume,
            max_gap: r.gap_ts.map(|at| (at, r.gap_pct)),
            last_change: r.last_change,
        }
    }
}

/// The facts of the space's series by slug (`topic`: linked to it or a
/// subtopic; `slugs`: only these), at most [`MAX_ROWS`] + 1 (the caller
/// tells a truncation).
pub async fn facts(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic: Option<Uuid>,
    slugs: Option<Vec<String>>,
    h: Horizons,
) -> anyhow::Result<Vec<Facts>> {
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
    let lim = q.bind(i64::try_from(MAX_ROWS + 1).unwrap_or(i64::MAX));
    let (m1, y1, y5, w52, m3) = (
        q.bind(h.month),
        q.bind(h.year),
        q.bind(h.five_years),
        q.bind(h.weeks_52),
        q.bind(h.months_3),
    );
    let of = format!("FROM series_points p WHERE p.space_id = {s} AND p.series_id = s.id");
    let before =
        |bound: &str| format!("(SELECT value {of} AND p.ts <= {bound} ORDER BY p.ts DESC LIMIT 1)");
    let (base_1m, base_1y, base_5y) = (before(&m1), before(&y1), before(&y5));
    let month_gaps = gaps::rows_of(&s, "s.id", Some(&m1), None);
    q.push(&format!(
        "WITH s AS (SELECT id, slug, name, unit FROM series WHERE space_id = {s}{filter} \
           ORDER BY slug LIMIT {lim}) \
         SELECT s.slug, s.name, s.unit, l.ts AS last_ts, l.value AS last_value, \
           l.open AS last_open, l.high AS last_high, l.low AS last_low, \
           l.volume AS last_volume, \
           (SELECT value {of} AND p.ts < l.ts ORDER BY p.ts DESC LIMIT 1) AS prev_value, \
           {base_1m} AS base_1m, {base_1y} AS base_1y, {base_5y} AS base_5y, \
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
    Ok(q.all::<Row>(db)
        .await?
        .into_iter()
        .map(Facts::from)
        .collect())
}
