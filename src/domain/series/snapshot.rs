//! `GET /api/series/snapshot` and MCP `series_snapshot`: one row per series
//! for the agent (pure: the DTOs, the changes from the facts read in SQL,
//! the markdown table). A `%` series shows changes in percentage points and
//! the date its value last changed.

use std::fmt::Write as _;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::Point;
use super::period::{Edge, parse_bound};

/// Rows of one snapshot.
pub const MAX_ROWS: u64 = 200;
/// The most days the previous point may lie before the last for `change_1d`
/// (a weekend or a holiday of a daily series; a sparser series has none).
pub const DAY_CHANGE_MAX_DAYS: u32 = 5;
/// The decimals a value is shown with (ČNB FX like 22.915 stays exact).
pub const VALUE_DECIMALS: i32 = 4;

/// `GET /api/series/snapshot`.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SeriesSnapshotQuery {
    /// Only series linked to this topic or one of its subtopics (unknown → 422).
    pub topic: Option<String>,
    /// Only these series: slugs, comma-separated (≤ 200; unknown → 422).
    pub series: Option<String>,
    /// `true`: only the pinned series (with `topic` / `series`: both apply).
    pub pinned: Option<bool>,
    /// `true`: each row gets `spark`, its weekly closes of the last 52 weeks.
    pub spark: Option<bool>,
}

/// A topic a snapshot row is linked to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct SnapshotTopic {
    pub slug: String,
    pub title: String,
}

/// How a row's changes are expressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChangeUnit {
    /// Percent of the base value.
    Pct,
    /// Percentage points (a series in `%`): the difference.
    Pp,
}

/// One series summed up; values rounded to 4 decimals, changes to 2.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct SeriesSnapshotRow {
    pub series: String,
    pub name: String,
    pub unit: String,
    pub change_unit: ChangeUnit,
    /// The latest point (`null`: none).
    pub last: Option<Point>,
    /// Against the previous point when it lies at most 5 days before the
    /// last one (`null` otherwise: a sparse series).
    pub change_1d: Option<f64>,
    /// Against the last point at or before now − 1 month / 1 year / 5 years.
    pub change_1m: Option<f64>,
    pub change_1y: Option<f64>,
    pub change_5y: Option<f64>,
    /// The lowest and highest point of the last 52 weeks.
    pub min_52w: Option<Point>,
    pub max_52w: Option<Point>,
    /// `%` series: when the value last changed (the first point of the
    /// current run of equal values).
    pub last_change: Option<DateTime<Utc>>,
    /// The last point's volume ÷ the average volume of the last 3 months.
    pub volume_ratio: Option<f64>,
    /// The largest |gap| of the last month (%), and its date.
    pub max_gap_pct: Option<f64>,
    pub max_gap_at: Option<DateTime<Utc>>,
    pub pinned: bool,
    /// The linked topics, by slug.
    pub topics: Vec<SnapshotTopic>,
    /// With `spark=true`: the last close of each week (ISO, UTC) of the last
    /// 52 weeks that has points, oldest first (≤ 53).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spark: Option<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct SeriesSnapshot {
    /// The instant the periods count back from.
    pub as_of: DateTime<Utc>,
    /// By slug.
    pub rows: Vec<SeriesSnapshotRow>,
    /// The series that matched (`rows` holds the first 200 of them by slug).
    pub total: u64,
    /// More than 200 series matched.
    pub truncated: bool,
}

/// The instants a snapshot reads against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Horizons {
    pub month: DateTime<Utc>,
    pub year: DateTime<Utc>,
    pub five_years: DateTime<Utc>,
    pub weeks_52: DateTime<Utc>,
    pub months_3: DateTime<Utc>,
}

impl Horizons {
    pub fn at(now: DateTime<Utc>) -> Self {
        let back = |raw| parse_bound(raw, Edge::From, now).unwrap_or(DateTime::<Utc>::MIN_UTC);
        Self {
            month: back("-1m"),
            year: back("-1y"),
            five_years: back("-5y"),
            weeks_52: back("-52w"),
            months_3: back("-3m"),
        }
    }
}

/// What SQL read of one series.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub id: uuid::Uuid,
    pub slug: String,
    pub name: String,
    pub unit: String,
    pub last: Option<Point>,
    /// The values the changes start from (`prev`: only a recent one).
    pub prev: Option<f64>,
    pub base_1m: Option<f64>,
    pub base_1y: Option<f64>,
    pub base_5y: Option<f64>,
    pub min_52w: Option<Point>,
    pub max_52w: Option<Point>,
    pub avg_volume_3m: Option<f64>,
    pub max_gap: Option<(DateTime<Utc>, Option<f64>)>,
    pub last_change: Option<DateTime<Utc>>,
    pub pinned: bool,
}

/// `v` rounded to `decimals` (−0 as 0); `None` when that is no finite number.
fn round(v: f64, decimals: i32) -> Option<f64> {
    let scale = 10f64.powi(decimals);
    let r = (v * scale).round() / scale;
    r.is_finite().then_some(if r == 0.0 { 0.0 } else { r })
}

fn round2(v: f64) -> Option<f64> {
    round(v, 2)
}

/// A value as read: at most [`VALUE_DECIMALS`] decimals (one too large to
/// scale stays as it is).
pub fn round_value(v: f64) -> f64 {
    round(v, VALUE_DECIMALS).unwrap_or(v)
}

/// A point's value and OHLC as read (the volume as stored).
fn round_point(p: Point) -> Point {
    Point {
        value: round_value(p.value),
        open: p.open.map(round_value),
        high: p.high.map(round_value),
        low: p.low.map(round_value),
        close: p.close.map(round_value),
        ..p
    }
}

/// `last` against `base` (both unrounded): in % of |base| (none from 0), or in percentage
/// points; `None` when either is missing or it is no finite number.
pub fn change(last: Option<f64>, base: Option<f64>, unit: ChangeUnit) -> Option<f64> {
    let (l, b) = (last?, base?);
    match unit {
        ChangeUnit::Pp => round2(l - b),
        ChangeUnit::Pct if b == 0.0 => None,
        ChangeUnit::Pct => round2((l - b) / b.abs() * 100.0),
    }
}

impl Facts {
    pub fn row(self) -> SeriesSnapshotRow {
        let pp = self.unit == "%";
        let unit = if pp { ChangeUnit::Pp } else { ChangeUnit::Pct };
        let last = self.last.map(|p| p.value);
        let ratio = match (self.last.and_then(|p| p.volume), self.avg_volume_3m) {
            (Some(v), Some(avg)) if avg > 0.0 => round2(v / avg),
            _ => None,
        };
        SeriesSnapshotRow {
            change_unit: unit,
            change_1d: change(last, self.prev, unit),
            change_1m: change(last, self.base_1m, unit),
            change_1y: change(last, self.base_1y, unit),
            change_5y: change(last, self.base_5y, unit),
            last_change: self.last_change.filter(|_| pp),
            volume_ratio: ratio,
            max_gap_pct: self.max_gap.and_then(|(_, g)| g).and_then(round2),
            max_gap_at: self.max_gap.map(|(at, _)| at),
            series: self.slug,
            name: self.name,
            unit: self.unit,
            last: self.last.map(round_point),
            min_52w: self.min_52w.map(round_point),
            max_52w: self.max_52w.map(round_point),
            pinned: self.pinned,
            topics: Vec::new(),
            spark: None,
        }
    }
}

fn date(t: DateTime<Utc>) -> String {
    t.format("%Y-%m-%d").to_string()
}

/// A change as read: `+1.25 %`, `-0.25 pb`, `—` for none.
pub fn format_change(v: Option<f64>, unit: ChangeUnit) -> String {
    let Some(v) = v else { return "—".into() };
    let suffix = match unit {
        ChangeUnit::Pct => "%",
        ChangeUnit::Pp => "pb",
    };
    format!("{v:+.2} {suffix}")
}

/// A value in the table: rounded, without trailing zeros (`4`, `22.915`).
fn value(v: f64) -> String {
    round_value(v).to_string()
}

fn cell(s: &str) -> String {
    s.replace('|', "\\|")
}

/// The snapshot as a markdown table (one row per series).
pub fn markdown(s: &SeriesSnapshot) -> String {
    let mut out = format!(
        "Series snapshot as of {} (UTC)\n\n\
         | Series | Unit | Last | Date | 1d | 1m | 1y | 5y | 52w min–max | Changed | Vol ×3m | Max gap 1m |\n\
         |---|---|---|---|---|---|---|---|---|---|---|---|\n",
        s.as_of.format("%Y-%m-%d %H:%M")
    );
    let dash = || "—".to_string();
    for r in &s.rows {
        let range = match (r.min_52w, r.max_52w) {
            (Some(lo), Some(hi)) => format!("{}–{}", value(lo.value), value(hi.value)),
            _ => dash(),
        };
        let gap = match (r.max_gap_pct, r.max_gap_at) {
            (Some(g), Some(at)) => format!("{g:+.2} % ({})", date(at)),
            _ => dash(),
        };
        let _ = writeln!(
            out,
            "| {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} | {} |",
            cell(&r.series),
            cell(&r.unit),
            r.last.map_or_else(dash, |p| value(p.value)),
            r.last.map_or_else(dash, |p| date(p.ts)),
            format_change(r.change_1d, r.change_unit),
            format_change(r.change_1m, r.change_unit),
            format_change(r.change_1y, r.change_unit),
            format_change(r.change_5y, r.change_unit),
            range,
            r.last_change.map_or_else(dash, date),
            r.volume_ratio.map_or_else(dash, |v| format!("{v:.2}×")),
            gap,
        );
    }
    if s.truncated {
        let _ = writeln!(
            out,
            "\n{} series matched: the first {} by slug are shown.",
            s.total,
            s.rows.len()
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(s: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(s)
            .expect(s)
            .with_timezone(&Utc)
    }

    #[test]
    fn changes_are_pct_or_pp() {
        let pct = ChangeUnit::Pct;
        assert_eq!(change(Some(110.0), Some(100.0), pct), Some(10.0));
        assert_eq!(change(Some(90.0), Some(-100.0), pct), Some(190.0));
        assert_eq!(change(Some(1.0), Some(3.0), pct), Some(-66.67));
        assert_eq!(change(Some(1.0), Some(0.0), pct), None);
        assert_eq!(change(None, Some(1.0), pct), None);
        assert_eq!(change(Some(1e300), Some(1e-300), pct), None);
        assert_eq!(change(Some(4.25), Some(3.5), ChangeUnit::Pp), Some(0.75));
        assert_eq!(change(Some(3.5), Some(3.5), ChangeUnit::Pp), Some(0.0));
        assert_eq!(change(Some(3.5), Some(0.0), ChangeUnit::Pp), Some(3.5));
        assert_eq!(format_change(Some(1.5), pct), "+1.50 %");
        assert_eq!(format_change(Some(-0.25), ChangeUnit::Pp), "-0.25 pb");
        assert_eq!(format_change(Some(0.0), ChangeUnit::Pp), "+0.00 pb");
        assert_eq!(format_change(None, pct), "—");
    }

    #[test]
    fn rows_follow_the_unit() {
        let last = Point {
            volume: Some(300.0),
            ..Point::new(at("2026-12-20T00:00:00Z"), 4.0)
        };
        let facts = Facts {
            slug: "repo".into(),
            name: "Repo".into(),
            unit: "%".into(),
            last: Some(last),
            prev: Some(4.25),
            base_1y: Some(5.0),
            avg_volume_3m: Some(200.0),
            max_gap: Some((at("2026-12-10T00:00:00Z"), Some(-2.345))),
            last_change: Some(at("2026-11-05T00:00:00Z")),
            ..Facts::default()
        };
        let r = facts.clone().row();
        assert_eq!(r.change_unit, ChangeUnit::Pp);
        assert_eq!(
            (r.change_1d, r.change_1m, r.change_1y),
            (Some(-0.25), None, Some(-1.0))
        );
        assert_eq!(r.last_change, Some(at("2026-11-05T00:00:00Z")));
        assert_eq!((r.volume_ratio, r.max_gap_pct), (Some(1.5), Some(-2.35)));
        let stock = Facts {
            unit: "USD".into(),
            ..facts
        }
        .row();
        assert_eq!(stock.change_unit, ChangeUnit::Pct);
        assert_eq!(stock.change_1d, Some(-5.88));
        // Only a `%` series shows when it last changed.
        assert_eq!(stock.last_change, None);
        let table = markdown(&SeriesSnapshot {
            as_of: at("2026-12-24T10:00:00Z"),
            rows: vec![r, stock],
            total: 2,
            truncated: false,
        });
        let lines: Vec<&str> = table.lines().collect();
        assert_eq!(lines[0], "Series snapshot as of 2026-12-24 10:00 (UTC)");
        assert_eq!(
            lines[4],
            "| repo | % | 4 | 2026-12-20 | -0.25 pb | — | -1.00 pb | — | — | 2026-11-05 | 1.50× | -2.35 % (2026-12-10) |"
        );
        assert!(
            lines[5].starts_with("| repo | USD | 4 | 2026-12-20 | -5.88 % |"),
            "{table}"
        );
    }

    #[test]
    fn values_are_rounded_for_reading() {
        assert_eq!(round_value(2.3928215353938187), 2.3928);
        assert_eq!(round_value(1.4084507042253502), 1.4085);
        assert_eq!(round_value(22.915), 22.915);
        assert_eq!(round_value(-0.00001), 0.0);
        assert_eq!(round_value(1e305), 1e305);
        assert_eq!(value(22.915), "22.915");
        assert_eq!(value(4.0), "4");
        assert_eq!(value(2.69192422), "2.6919");
        let p = |v| Point::new(at("2026-11-01T00:00:00Z"), v);
        let r = Facts {
            slug: "cz-cpi-yoy".into(),
            unit: "%".into(),
            last: Some(Point {
                open: Some(2.123456),
                close: Some(2.3928215353938187),
                volume: Some(1.23456789),
                ..p(2.3928215353938187)
            }),
            // Changes count from the unrounded values.
            base_1y: Some(2.38781),
            min_52w: Some(p(1.4084507042253502)),
            max_52w: Some(p(2.6919242273180544)),
            ..Facts::default()
        }
        .row();
        let last = r.last.expect("last");
        assert_eq!(
            (last.value, last.open, last.close),
            (2.3928, Some(2.1235), Some(2.3928))
        );
        assert_eq!(last.volume, Some(1.23456789));
        assert_eq!(r.change_1y, Some(0.01));
        let table = markdown(&SeriesSnapshot {
            as_of: at("2026-12-24T10:00:00Z"),
            rows: vec![r],
            total: 1,
            truncated: false,
        });
        assert!(
            table.contains(
                "| cz-cpi-yoy | % | 2.3928 | 2026-11-01 | — | — | +0.01 pb | — | 1.4085–2.6919 |"
            ),
            "{table}"
        );
    }

    #[test]
    fn horizons_count_back_from_now() {
        let h = Horizons::at(at("2026-03-31T12:00:00Z"));
        assert_eq!(h.month, at("2026-02-28T12:00:00Z"));
        assert_eq!(h.year, at("2025-03-31T12:00:00Z"));
        assert_eq!(h.five_years, at("2021-03-31T12:00:00Z"));
        assert_eq!(h.weeks_52, at("2025-04-01T12:00:00Z"));
        assert_eq!(h.months_3, at("2025-12-31T12:00:00Z"));
    }
}
