//! Gaps of `series_points`, derived, never stored: `gap(t) = (open(t) −
//! close(prev)) / |close(prev)| × 100`, `prev` the series' previous point
//! (window `lag`). Computed in `numeric`: float8 raises on overflow and
//! underflow (1e300 / 1e-300, 1e-300 / 1e300), numeric does not; the float
//! `gap_pct` is that rounded to 1e-10 and `NULL` beyond ±1e300.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::domain::series::Point;
use crate::domain::series::period::Period;
use crate::repo_util::Sql;

/// The gap of `open` from `prev` in % as `numeric` (`NULL` without an open
/// or a previous point, or from a previous close of 0).
pub fn numeric(open: &str, prev: &str) -> String {
    format!(
        "CASE WHEN {open} IS NOT NULL AND {prev} <> 0 \
           THEN ({open}::numeric - {prev}::numeric) / abs({prev}::numeric) * 100 END"
    )
}

/// A numeric gap `g` as float8 (`NULL` beyond ±1e300; `round` keeps a tiny
/// one from underflowing the cast).
pub fn float(g: &str) -> String {
    format!("CASE WHEN abs({g}) <= 1e300 THEN round({g}, 10)::float8 END")
}

/// The period's points with their gap: `ts, value, open, high, low, volume,
/// prev_ts, prev_value, gap` (numeric), `gap_pct` (float8). The window starts
/// at the last point before the period, so its first point has its `prev`.
pub fn rows(q: &mut Sql, space_id: Uuid, series_id: Uuid, p: Period) -> String {
    let (s, id) = (q.bind(space_id), q.bind(series_id));
    let from = p.from.map(|f| q.bind(f));
    let to = p.to.map(|t| q.bind(t));
    rows_of(&s, &id, from.as_deref(), to.as_deref())
}

/// [`rows`] of SQL expressions: the space and series (a placeholder or a
/// column of an outer query) and the period's bounds.
pub fn rows_of(space: &str, series: &str, from: Option<&str>, to: Option<&str>) -> String {
    let all = format!("space_id = {space} AND series_id = {series}");
    let mut start = String::new();
    let mut bounds = String::new();
    if let Some(f) = from {
        start = format!(
            " AND ts >= coalesce((SELECT max(ts) FROM series_points \
               WHERE {all} AND ts < {f}), {f})"
        );
        bounds.push_str(&format!(" AND ts >= {f}"));
    }
    if let Some(t) = to {
        bounds.push_str(&format!(" AND ts <= {t}"));
    }
    let gap = numeric("open", "prev_value");
    let gap_pct = float("gap");
    format!(
        "SELECT *, {gap_pct} AS gap_pct FROM (SELECT *, {gap} AS gap FROM \
           (SELECT ts, value, open, high, low, volume, lag(ts) OVER w AS prev_ts, \
              lag(value) OVER w AS prev_value \
            FROM series_points WHERE {all}{start} WINDOW w AS (ORDER BY ts)) l) n \
         WHERE true{bounds}"
    )
}

/// A gap read: the point that opened apart and the one before.
#[derive(Debug, FromQueryResult)]
pub struct GapRow {
    pub ts: DateTime<Utc>,
    pub value: f64,
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    pub volume: Option<f64>,
    pub prev_ts: DateTime<Utc>,
    pub prev_value: f64,
    pub gap_pct: Option<f64>,
    /// Gaps of the period reaching the threshold ([`at_least`]; else 0).
    pub total: i64,
}

impl GapRow {
    /// The point (`value` = close, with its OHLCV).
    pub fn point(&self) -> Point {
        Point {
            ts: self.ts,
            value: self.value,
            open: self.open,
            high: self.high,
            low: self.low,
            close: self.open.map(|_| self.value),
            volume: self.volume,
        }
    }
}

/// A row of [`summary`]: which part it is (`f`irst / `l`ast point with a
/// gap, a `h`it of the request), its place among the hits, the number of
/// points with a gap.
#[derive(Debug, FromQueryResult)]
struct SummaryRow {
    role: String,
    #[sea_orm(nested)]
    gap: GapRow,
    n: i64,
}

/// A gap query's answer in one statement: the period's points with a gap
/// (`gap_pct`) counted, the first and the last of them, and the hits —
/// `threshold`: every `|gap| ≥ threshold`, the latest `limit`, newest first
/// (each with the `total` of them); `None`: the largest |gap| (the earliest
/// of equal ones).
#[derive(Debug, Default)]
pub struct Summary {
    pub count: i64,
    pub first: Option<GapRow>,
    pub last: Option<GapRow>,
    pub hits: Vec<GapRow>,
}

pub async fn summary(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    p: Period,
    threshold: Option<f64>,
    limit: u64,
) -> anyhow::Result<Summary> {
    let mut q = Sql::new("");
    let g = rows(&mut q, space_id, series_id, p);
    let (filter, order, total) = match threshold {
        Some(t) => (
            format!("abs(gap) >= {}::numeric", q.bind(t)),
            "ts DESC",
            "count(*) OVER ()",
        ),
        None => ("true".to_string(), "abs(gap) DESC, ts", "0::int8"),
    };
    let lim = q.bind(i64::try_from(limit).unwrap_or(i64::MAX));
    let cols = "ts, value, open, high, low, volume, prev_ts, prev_value, gap_pct";
    q.push(&format!(
        "WITH g AS ({g}), v AS (SELECT * FROM g WHERE gap_pct IS NOT NULL), \
           n AS (SELECT count(*) AS n FROM v), \
           h AS (SELECT {cols}, gap, {total} AS total FROM g WHERE gap IS NOT NULL AND {filter} \
             ORDER BY {order} LIMIT {lim}), \
           o AS ( \
             (SELECT 'f' AS role, 0::int8 AS ord, {cols}, 0::int8 AS total FROM v \
              ORDER BY ts LIMIT 1) \
             UNION ALL (SELECT 'l', 0, {cols}, 0 FROM v ORDER BY ts DESC LIMIT 1) \
             UNION ALL SELECT 'h', row_number() OVER (ORDER BY {order}), {cols}, total FROM h) \
         SELECT o.*, n.n FROM o CROSS JOIN n ORDER BY role, ord"
    ));
    let mut out = Summary::default();
    for r in q.all::<SummaryRow>(db).await? {
        out.count = r.n;
        match r.role.as_str() {
            "f" => out.first = Some(r.gap),
            "l" => out.last = Some(r.gap),
            _ => out.hits.push(r.gap),
        }
    }
    Ok(out)
}
