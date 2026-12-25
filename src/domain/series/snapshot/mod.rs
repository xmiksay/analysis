//! `GET /api/series/snapshot` and MCP `series_snapshot`: one row per series
//! for the agent (pure: the DTOs, the changes from the facts read in SQL,
//! the markdown table). A `%` series shows changes in percentage points and
//! the date its value last changed.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::Point;
use super::period::{Edge, parse_bound};
use crate::domain::kinds::SeriesPolarity;

mod markdown;
pub use markdown::{format_change, markdown};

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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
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

/// One series summed up; values rounded to 4 decimals, changes to 2. Also
/// read back: digests keep their frozen markets table as this JSON forever,
/// so a field added later needs `#[serde(default)]` (or `Option`), or every
/// older digest stops reading.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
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
    /// Whether a rise is good (`up_good`), bad (`up_bad`) or neither.
    pub polarity: SeriesPolarity,
    /// The linked topics, by slug.
    pub topics: Vec<SnapshotTopic>,
    /// With `spark=true`: the last close of each week (ISO, UTC) of the last
    /// 52 weeks that has points, oldest first (≤ 53).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spark: Option<Vec<f64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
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
    pub polarity: SeriesPolarity,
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
            polarity: self.polarity,
            topics: Vec::new(),
            spark: None,
        }
    }
}

#[cfg(test)]
mod tests;
