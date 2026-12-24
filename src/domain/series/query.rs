//! `GET /api/series/{slug}/query`: one number over a period of one field, or
//! the gaps of a period, and the points it rests on (pure DTOs and math).

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use super::{Point, PointField};

/// `gaps`: the default threshold (|gap| in %).
pub const GAP_THRESHOLD: f64 = 2.0;
/// `gaps`: the largest threshold.
pub const GAP_THRESHOLD_MAX: f64 = 1000.0;
/// `gaps`: rows at most.
pub const GAPS_MAX: u64 = 100;

/// What a query computes over a period.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum QueryFn {
    Avg,
    Min,
    Max,
    First,
    Last,
    /// The last point's value minus the first one's.
    Change,
    /// `change` in percent of |first| (`null` when the first value is 0 or the
    /// ratio is beyond a finite number).
    ChangePct,
    /// The largest |gap| of the period (signed, %), its point in `at` and
    /// `gaps`.
    GapMax,
    /// How many gaps reach |gap| ≥ `threshold`; the latest 100 in `gaps`.
    Gaps,
}

impl QueryFn {
    pub fn is_gap(self) -> bool {
        matches!(self, Self::GapMax | Self::Gaps)
    }
}

/// `GET /api/series/{slug}/query`.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SeriesQuery {
    #[serde(rename = "fn")]
    #[param(rename = "fn")]
    pub func: QueryFn,
    /// As in `GET …/points`.
    pub from: Option<String>,
    pub to: Option<String>,
    /// The field `fn` reads (default `close`); `gap_max` / `gaps` read
    /// `gap_pct` (another field: 422).
    pub field: Option<PointField>,
    /// `gaps`: the least |gap| in % (0–1000, default 2).
    pub threshold: Option<f64>,
}

/// A gap: a point's open against the previous point's close.
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct SeriesGap {
    pub ts: DateTime<Utc>,
    /// `(open − prev.value) / |prev.value| × 100` (`null`: beyond ±1e300).
    pub gap_pct: Option<f64>,
    /// The previous point (its `value` is the close the gap starts from).
    pub prev: Point,
    /// The point that opened apart (`value` = close, with its OHLCV).
    pub point: Point,
}

/// One number over a period and the points it rests on (to cite).
#[derive(Debug, Serialize, ToSchema)]
pub struct QueryResult {
    pub series: String,
    pub unit: String,
    #[serde(rename = "fn")]
    pub func: QueryFn,
    /// The field `value`, `first`, `last` and `at` read (`gap_pct` for the
    /// gap functions).
    pub field: PointField,
    /// The period as resolved (`null`: open).
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    /// `null`: no point in the period, or no finite value (`change_pct` from 0
    /// or beyond f64). `gaps`: how many gaps reach the threshold.
    pub value: Option<f64>,
    /// Points in the period (that have the field).
    pub count: u64,
    /// The first and last point of the period.
    pub first: Option<Point>,
    pub last: Option<Point>,
    /// `min` / `max` / `gap_max`: the (earliest) point of that value.
    pub at: Option<Point>,
    /// `gaps`: the threshold applied (%).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub threshold: Option<f64>,
    /// `gap_max`: that gap (none: empty); `gaps`: the latest ≤ 100, newest first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gaps: Option<Vec<SeriesGap>>,
}

/// The `QueryResult` value of `func` (pure): from the first and last point,
/// the extreme point (`min` / `max`) or the mean; `None` when it is not a
/// finite number (`change_pct` from 0, or a ratio beyond f64 such as
/// 1e300 / 1e-300). The gap functions are read in SQL (`None` here).
pub fn compute(
    func: QueryFn,
    first: Option<Point>,
    last: Option<Point>,
    extreme: Option<Point>,
    mean: Option<f64>,
) -> Option<f64> {
    let v = match func {
        QueryFn::Avg => mean,
        QueryFn::Min | QueryFn::Max => extreme.map(|p| p.value),
        QueryFn::First => first.map(|p| p.value),
        QueryFn::Last => last.map(|p| p.value),
        QueryFn::Change => Some(last?.value - first?.value),
        QueryFn::ChangePct => {
            let (f, l) = (first?.value, last?.value);
            (f != 0.0).then(|| (l - f) / f.abs() * 100.0)
        }
        QueryFn::GapMax | QueryFn::Gaps => None,
    };
    v.filter(|v| v.is_finite())
}
