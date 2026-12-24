//! ```` ```chart ```` blocks: the body ([`spec`]), the series' data read for
//! it (≤ 8 series or field paths `slug.field`, ≤ 2 units — left and right
//! axis —, `auto` buckets keeping ≤ 1000 points per series) and our own SVG
//! line chart ([`svg`]).

pub mod spec;
pub mod svg;
pub mod ticks;

use chrono::Utc;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use self::spec::{ChartBucket, ChartSpec};
use self::svg::{Axis, Chart, Line};
use crate::domain::series::period::Period;
use crate::domain::series::points::Read;
use crate::domain::series::points::{CHART_POINTS, auto_bucket};
use crate::domain::series::service::{self as series, points};
use crate::domain::series::{Bucket, PointField, repo::SeriesModel};

/// Units per chart (one per axis).
const MAX_UNITS: usize = 2;

/// Why a chart cannot be drawn: a message for its reader, or an internal
/// failure (logged, never shown).
#[derive(Debug)]
pub enum Failed {
    Spec(String),
    Internal(crate::error::AppError),
}

impl From<crate::error::AppError> for Failed {
    fn from(e: crate::error::AppError) -> Self {
        Self::Internal(e)
    }
}

/// The bucket of a chart's series: fixed, or for `auto` the coarsest any
/// of them needs.
async fn bucket(
    db: &impl ConnectionTrait,
    spec: &ChartSpec,
    series: &[(SeriesModel, PointField)],
    period: Period,
) -> Result<Bucket, Failed> {
    let ChartBucket::Fixed(b) = spec.bucket else {
        let mut out = Bucket::None;
        for (s, field) in series {
            let span = points::span(db, s, *field, period).await?;
            if let (Some(first), Some(last)) = (span.first, span.last) {
                let need = auto_bucket(u64::try_from(span.count).unwrap_or(0), first, last);
                out = out.max(need);
            }
        }
        return Ok(out);
    };
    Ok(b)
}

/// The chart of a block's body as SVG (not sanitized yet).
pub async fn render(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    body: &str,
) -> Result<String, Failed> {
    let spec = spec::parse(body).map_err(Failed::Spec)?;
    let slugs: Vec<String> = spec.series.iter().map(|p| p.slug.clone()).collect();
    let found = series::by_slugs(db, space_id, &slugs).await?;
    let mut ordered: Vec<(SeriesModel, PointField)> = Vec::new();
    for path in &spec.series {
        let s = found
            .iter()
            .find(|s| s.slug == path.slug)
            .ok_or_else(|| Failed::Spec(format!("unknown series `{}`", path.slug)))?;
        ordered.push((s.clone(), path.field));
    }
    let mut units: Vec<String> = Vec::new();
    for (s, field) in &ordered {
        let unit = field.unit(&s.unit);
        if !units.contains(&unit) {
            units.push(unit);
        }
    }
    if units.len() > MAX_UNITS {
        return Err(Failed::Spec(format!(
            "at most {MAX_UNITS} units per chart (found {})",
            units.join(", ")
        )));
    }
    let period = Period::parse(spec.from.as_deref(), spec.to.as_deref(), Utc::now())
        .map_err(|_| Failed::Spec("invalid period".into()))?;
    let bucket = bucket(db, &spec, &ordered, period).await?;
    let mut lines = Vec::with_capacity(ordered.len());
    for (s, field) in &ordered {
        let read = Read {
            field: *field,
            bucket,
            agg: spec.agg,
        };
        let (pts, _) = points::latest(db, s, period, read, CHART_POINTS).await?;
        let unit = field.unit(&s.unit);
        let name = match field {
            PointField::Close => s.name.clone(),
            f => format!("{} {}", s.name, f.name()),
        };
        lines.push(Line {
            name,
            axis: if unit == units[0] {
                Axis::Left
            } else {
                Axis::Right
            },
            unit,
            points: pts,
        });
    }
    Ok(svg::draw(&Chart {
        title: spec.title,
        lines,
        area: spec.area,
    }))
}
