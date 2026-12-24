//! Time series (phase 10): space-global series keyed by slug (name, unit,
//! description, M:N topics) and their points — `(timestamptz, f64)`, upserted
//! by time, deleted by period —, read raw or bucketed by day / week / month
//! and queried for one number (avg, min, max, first, last, change,
//! change_pct, gaps: [`query`]) with the points it rests on. Charts in
//! markdown read them (`crate::render::chart`). Phase 12: points may carry
//! OHLCV, read by field ([`field`]); [`snapshot`] sums series up for the
//! agent. Limits: [`MAX_SERIES`] per space, [`MAX_POINTS`] per series,
//! [`MAX_WRITE`] points per write.

pub mod connector;
pub mod field;
pub mod period;
pub mod points;
pub mod query;
pub mod repo;
pub mod routes;
pub mod service;
pub mod snapshot;
pub mod snapshot_cache;
pub mod sync;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::connectors::{Attribution, Connector, ConnectorInput};
use crate::domain::validate;
use crate::error::AppError;
use crate::patch::Patch;
use repo::SeriesModel;

pub use field::{FieldPath, PointField};
pub use query::{QueryFn, QueryResult, SeriesGap, SeriesQuery, compute};

/// Series per space.
pub const MAX_SERIES: u64 = 1000;
/// Points per series.
pub const MAX_POINTS: i64 = 1_000_000;
/// Points per write.
pub const MAX_WRITE: usize = 10_000;
/// Characters of a unit.
pub const UNIT_MAX: usize = 40;
/// Characters of a description.
pub const DESCRIPTION_MAX: usize = validate::SUMMARY_MAX;

/// A partial write: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesInput {
    /// ≤ 200 characters; required for a new series (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub name: Patch<String>,
    /// Free text, one line, ≤ 40 characters (`CZK`, `%`, `USD bn`; `null`: none).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub unit: Patch<String>,
    /// Markdown, ≤ 2000 characters (`null`: empty).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub description: Patch<String>,
    /// Topic slugs (≤ 100; unknown: 422; `null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub topics: Patch<Vec<String>>,
    /// The source that keeps it current, replaced whole (`null`: none; the
    /// points stay). A new or changed one syncs at once, 10 years back.
    #[serde(default)]
    #[schema(value_type = Option<ConnectorInput>)]
    pub connector: Patch<ConnectorInput>,
    /// Shown on the dashboard's markets widget (`null`: `false`, the default).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub pinned: Patch<bool>,
}

/// `POST /api/series`: a new series only (its slug taken: 409 `exists`).
#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesCreate {
    /// The new series' slug.
    pub slug: String,
    /// ≤ 200 characters (missing / `null`: 422 `required`).
    #[serde(default)]
    pub name: Option<String>,
    /// As in [`SeriesInput`].
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Topic slugs (≤ 100; unknown: 422).
    #[serde(default)]
    pub topics: Option<Vec<String>>,
    /// As in [`SeriesInput`].
    #[serde(default)]
    pub connector: Option<ConnectorInput>,
    /// As in [`SeriesInput`] (default `false`).
    #[serde(default)]
    pub pinned: Option<bool>,
}

impl SeriesCreate {
    /// The slug and the fields as a write of a new series.
    pub fn split(self) -> (String, SeriesInput) {
        let input = SeriesInput {
            name: self.name.map_or(Patch::Null, Patch::Value),
            unit: self.unit.map_or(Patch::Missing, Patch::Value),
            description: self.description.map_or(Patch::Missing, Patch::Value),
            topics: self.topics.map_or(Patch::Missing, Patch::Value),
            connector: self.connector.map_or(Patch::Missing, Patch::Value),
            pinned: self.pinned.map_or(Patch::Missing, Patch::Value),
        };
        (self.slug, input)
    }
}

/// A series' own fields after a write: the stored ones merged with the input, validated.
#[derive(Debug, PartialEq, Eq)]
pub struct SeriesFields {
    pub name: String,
    pub unit: String,
    pub description: String,
    pub pinned: bool,
}

impl SeriesInput {
    /// The input merged over `current` (`None`: a new series), validated.
    pub fn merge(&self, current: Option<&SeriesModel>) -> Result<SeriesFields, AppError> {
        let c = current;
        let name = self
            .name
            .clone()
            .required("name", c.map(|s| s.name.clone()))?;
        let unit = validate::stored_line(self.unit.clone().or_empty(c.map(|s| s.unit.clone())));
        let description = self
            .description
            .clone()
            .or_empty(c.map(|s| s.description.clone()));
        Ok(SeriesFields {
            name: crate::extract::text("name", &validate::stored_line(name), validate::TITLE_MAX)?,
            unit: validate::optional("unit", Some(&unit), UNIT_MAX)?,
            description: validate::optional("description", Some(&description), DESCRIPTION_MAX)?,
            pinned: self.pinned.or_empty(c.map(|s| s.pinned)),
        })
    }
}

/// One value of a series at one instant, with the OHLCV it has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Point {
    pub ts: DateTime<Utc>,
    /// The value of the field read (`close` unless a `field` says otherwise).
    pub value: f64,
    /// The OHLC of the point (or a bucket's: first open, highest high, lowest
    /// low, last close), only where stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub open: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub high: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub low: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub close: Option<f64>,
    /// The volume (a bucket's: the sum), only where stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f64>,
}

impl Point {
    /// A point without OHLCV.
    pub fn new(ts: DateTime<Utc>, value: f64) -> Self {
        Self {
            ts,
            value,
            ..Self::default()
        }
    }
}

/// A series as read.
#[derive(Debug, Serialize, ToSchema)]
pub struct Series {
    pub slug: String,
    pub name: String,
    /// Free text; empty: none.
    pub unit: String,
    /// Markdown.
    pub description: String,
    /// Slugs of the linked topics, alphabetical.
    pub topics: Vec<String>,
    pub point_count: u64,
    /// The earliest point.
    pub first: Option<Point>,
    /// The latest point.
    pub last: Option<Point>,
    /// Its source (`null`: points written by hand only).
    pub connector: Option<Connector>,
    /// The credit line of the connector's source.
    pub attribution: Option<Attribution>,
    /// The connector's sync (`null` without one).
    pub sync: Option<connector::SyncState>,
    /// Shown on the dashboard's markets widget.
    pub pinned: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A list item: no description, no points.
#[derive(Debug, Serialize, ToSchema)]
pub struct SeriesSummary {
    pub slug: String,
    pub name: String,
    pub unit: String,
    pub topics: Vec<String>,
    pub point_count: u64,
    /// The latest point (`null`: none yet).
    pub last: Option<Point>,
    /// As in [`Series`].
    pub connector: Option<Connector>,
    pub sync: Option<connector::SyncState>,
    pub pinned: bool,
    pub updated_at: DateTime<Utc>,
}

/// A series linked to a topic (the topic detail).
#[derive(Clone, Debug, PartialEq, Serialize, ToSchema)]
pub struct SeriesRef {
    pub slug: String,
    pub name: String,
    pub unit: String,
    /// The latest point (`null`: none yet).
    pub last: Option<Point>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SeriesListQuery {
    /// Only series linked to this topic or one of its subtopics (unknown → 422).
    pub topic: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

/// The time grouping of a points read (ordered from fine to coarse).
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Deserialize,
    Serialize,
    ToSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Bucket {
    /// Every point as stored.
    #[default]
    None,
    /// UTC days.
    Day,
    /// ISO weeks (from Monday, UTC).
    Week,
    /// Calendar months (UTC).
    Month,
}

/// How the points of a bucket become one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Agg {
    #[default]
    Avg,
    Min,
    Max,
    First,
    Last,
    Sum,
}

/// `GET /api/series/{slug}/points`.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PointsQuery {
    /// Period start (inclusive): RFC 3339, `YYYY-MM-DD`, `now` or relative
    /// (`-30d`, `-6m`, `-1y`; units h, d, w, m, y). Omitted: from the first point.
    pub from: Option<String>,
    /// Period end (inclusive; a date covers its whole day), same grammar.
    /// Omitted: up to the last point.
    pub to: Option<String>,
    /// `none` (default: every point), `day`, `week`, `month` (UTC).
    pub bucket: Option<Bucket>,
    /// A bucket's value (with `bucket`): `avg` (default), `min`, `max`, `first`, `last`, `sum`.
    #[serde(rename = "fn")]
    #[param(rename = "fn")]
    pub agg: Option<Agg>,
    /// 1–10000, default 1000: the latest points (or buckets) of the period.
    pub limit: Option<u64>,
    /// The field `value` reads (default `close`); points without it are left out.
    pub field: Option<PointField>,
}

/// The points of a period, oldest first.
#[derive(Debug, Serialize, ToSchema)]
pub struct Points {
    pub series: String,
    /// The field's unit (`volume`: none, `gap_pct`: `%`).
    pub unit: String,
    pub field: PointField,
    pub bucket: Bucket,
    /// The bucket function (`null` without buckets).
    #[serde(rename = "fn")]
    pub agg: Option<Agg>,
    /// The period as resolved (`null`: open).
    pub from: Option<DateTime<Utc>>,
    pub to: Option<DateTime<Utc>>,
    /// A bucket's `ts` is its start; its OHLCV: first open, highest high,
    /// lowest low, last close, summed volume (of the points that have them).
    pub points: Vec<Point>,
    /// More points (or buckets) lie before the first one returned (`limit`).
    pub truncated: bool,
}

/// `POST /api/series/{slug}/points`.
#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PointsInput {
    /// 1–10000 points; a time sent twice: the last one wins. Upserted by
    /// time, whole: an omitted `open` … `volume` is stored empty.
    pub points: Vec<PointInput>,
}

/// One point to write.
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PointInput {
    /// RFC 3339, or `YYYY-MM-DD` (00:00 UTC).
    pub ts: String,
    /// Finite, |value| ≤ 1e300; the close of an OHLCV point.
    pub value: f64,
    /// `open`, `high`, `low`: all three or none, finite like `value`, with
    /// `low ≤ min(open, value)` and `high ≥ max(open, value)`.
    #[serde(default)]
    pub open: Option<f64>,
    #[serde(default)]
    pub high: Option<f64>,
    #[serde(default)]
    pub low: Option<f64>,
    /// ≥ 0, ≤ 1e300; also alone.
    #[serde(default)]
    pub volume: Option<f64>,
}

/// A points write.
#[derive(Debug, Serialize, ToSchema)]
pub struct PointsWritten {
    /// Distinct times written.
    pub written: u64,
    /// Of them new (the rest replaced a value).
    pub created: u64,
    /// The series' points after the write.
    pub point_count: u64,
}

/// `DELETE /api/series/{slug}/points`: at least one bound.
#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct PointsRange {
    /// As in `GET …/points`; `from` or `to` is required.
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PointsDeleted {
    pub deleted: u64,
    pub point_count: u64,
}

#[cfg(test)]
mod tests;
