//! ```` ```chart ```` blocks: the body ([`spec`]), the series' data read for
//! it (≤ 8 series or field paths `slug.field`, ≤ 2 units — left and right
//! axis —, `auto` buckets keeping ≤ 1000 points per series, ≤ 250 candles)
//! and our own SVG chart ([`svg`]: lines, steps, bars, candles, the
//! sources' credits).

mod legend;
mod marks;
pub mod spec;
pub mod svg;
pub mod ticks;

use chrono::Utc;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use self::spec::{ChartBucket, ChartSpec, Style};
use self::svg::{Axis, Chart, Line, Mark};
use crate::connectors::Attribution;
use crate::domain::series::connector;
use crate::domain::series::period::Period;
use crate::domain::series::points::Read;
use crate::domain::series::points::{CHART_CANDLES, CHART_POINTS, auto_bucket};
use crate::domain::series::service::{self as series, points};
use crate::domain::series::{Bucket, FieldPath, Point, PointField, repo::SeriesModel};

/// Units per chart (one per axis).
const MAX_UNITS: usize = 2;
const REBASED_UNIT: &str = "%";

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

/// A series of the chart as it is drawn.
struct Wanted<'a> {
    path: &'a FieldPath,
    model: SeriesModel,
    mark: Mark,
    unit: String,
}

/// The bucket of a chart's series: fixed, or for `auto` the coarsest any
/// of them needs (a candle series: within [`CHART_CANDLES`]).
async fn bucket(
    db: &impl ConnectionTrait,
    spec: &ChartSpec,
    series: &[Wanted<'_>],
    period: Period,
) -> Result<Bucket, Failed> {
    let ChartBucket::Fixed(b) = spec.bucket else {
        let mut out = Bucket::None;
        for w in series {
            let span = points::span(db, &w.model, w.path.field, period).await?;
            if let (Some(first), Some(last)) = (span.first, span.last) {
                let limit = match w.mark {
                    Mark::Candle => CHART_CANDLES,
                    _ => CHART_POINTS,
                };
                let count = u64::try_from(span.count).unwrap_or(0);
                out = out.max(auto_bucket(limit, count, first, last));
            }
        }
        return Ok(out);
    };
    Ok(b)
}

/// The series of the block in drawing order (`series`, then `bars`) with
/// their marks.
fn marks(spec: &ChartSpec) -> Vec<(&FieldPath, Mark)> {
    let line = match spec.style {
        Style::Step => Mark::Step,
        _ => Mark::Line,
    };
    let series = spec.series.iter().enumerate().map(|(i, p)| {
        let candle = i == 0 && spec.style == Style::Candle;
        (p, if candle { Mark::Candle } else { line })
    });
    series
        .chain(spec.bars.iter().map(|p| (p, Mark::Bar)))
        .collect()
}

/// `points` as % change from the first one (none: unchanged); a first value
/// of 0, or a change beyond a finite number, cannot be rebased.
fn rebase(path: &FieldPath, points: &mut [Point]) -> Result<(), Failed> {
    let Some(base) = points.first().map(|p| p.value) else {
        return Ok(());
    };
    if base == 0.0 {
        return Err(Failed::Spec(format!(
            "`{path}` starts at 0 in the period: it cannot be rebased"
        )));
    }
    for p in points.iter_mut() {
        let pct = (p.value - base) / base.abs() * 100.0;
        if !pct.is_finite() {
            return Err(Failed::Spec(format!(
                "`{path}` changes too much to be rebased"
            )));
        }
        *p = Point::new(p.ts, pct);
    }
    Ok(())
}

/// The distinct credits of the series' connectors, in series order.
fn attribution(series: &[Wanted<'_>]) -> Vec<Attribution> {
    let mut out: Vec<Attribution> = Vec::new();
    for a in series.iter().filter_map(|w| connector::of(&w.model)) {
        let a = a.attribution();
        if !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// The chart of a block's body as SVG (not sanitized yet).
pub async fn render(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    body: &str,
) -> Result<String, Failed> {
    let spec = spec::parse(body).map_err(Failed::Spec)?;
    let wanted = marks(&spec);
    let slugs: Vec<String> = wanted.iter().map(|(p, _)| p.slug.clone()).collect();
    let found = series::by_slugs(db, space_id, &slugs).await?;
    let mut ordered: Vec<Wanted> = Vec::with_capacity(wanted.len());
    for (path, mark) in wanted {
        let s = found
            .iter()
            .find(|s| s.slug == path.slug)
            .ok_or_else(|| Failed::Spec(format!("unknown series `{}`", path.slug)))?;
        let rebased = spec.rebase && mark != Mark::Bar;
        ordered.push(Wanted {
            path,
            mark,
            unit: if rebased {
                REBASED_UNIT.into()
            } else {
                path.field.unit(&s.unit)
            },
            model: s.clone(),
        });
    }
    let mut units: Vec<&str> = Vec::new();
    for w in &ordered {
        if !units.contains(&w.unit.as_str()) {
            units.push(&w.unit);
        }
    }
    if units.len() > MAX_UNITS {
        return Err(Failed::Spec(format!(
            "at most {MAX_UNITS} units per chart (found {})",
            units.join(", ")
        )));
    }
    let left = units.first().map(|u| u.to_string()).unwrap_or_default();
    let period = Period::parse(spec.from.as_deref(), spec.to.as_deref(), Utc::now())
        .map_err(|_| Failed::Spec("invalid period".into()))?;
    let bucket = bucket(db, &spec, &ordered, period).await?;
    let mut lines = Vec::with_capacity(ordered.len());
    for w in &ordered {
        let read = Read {
            field: w.path.field,
            bucket,
            agg: spec.agg,
        };
        let (mut pts, _) = points::latest(db, &w.model, period, read, CHART_POINTS).await?;
        if spec.rebase && w.mark != Mark::Bar {
            rebase(w.path, &mut pts)?;
        }
        let name = match w.path.field {
            PointField::Close => w.model.name.clone(),
            f => format!("{} {}", w.model.name, f.name()),
        };
        lines.push(Line {
            name,
            axis: if w.unit == left {
                Axis::Left
            } else {
                Axis::Right
            },
            unit: w.unit.clone(),
            mark: w.mark,
            points: pts,
        });
    }
    Ok(svg::draw(&Chart {
        title: spec.title.clone(),
        lines,
        area: spec.area,
        attribution: attribution(&ordered),
    }))
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;

    fn pts(values: &[f64]) -> Vec<Point> {
        let t0 = Utc
            .with_ymd_and_hms(2026, 1, 1, 0, 0, 0)
            .single()
            .expect("t0");
        values
            .iter()
            .enumerate()
            .map(|(i, v)| Point::new(t0 + Duration::days(i as i64), *v))
            .collect()
    }

    fn values(p: &[Point]) -> Vec<f64> {
        p.iter().map(|p| p.value).collect()
    }

    #[test]
    fn rebases_from_the_first_point() {
        let path = FieldPath::parse("a").expect("path");
        let mut p = pts(&[50.0, 75.0, 25.0]);
        rebase(&path, &mut p).expect("rebased");
        assert_eq!(values(&p), [0.0, 50.0, -50.0]);
        // A negative base: the change against its magnitude.
        let mut neg = pts(&[-4.0, -2.0, -6.0]);
        rebase(&path, &mut neg).expect("rebased");
        assert_eq!(values(&neg), [0.0, 50.0, -50.0]);
        let mut empty = Vec::new();
        assert!(rebase(&path, &mut empty).is_ok());
        let msg = |r: Result<(), Failed>| match r {
            Err(Failed::Spec(m)) => m,
            other => format!("{other:?}"),
        };
        let mut zero = pts(&[0.0, 1.0]);
        assert_eq!(
            msg(rebase(&path, &mut zero)),
            "`a` starts at 0 in the period: it cannot be rebased"
        );
        let mut huge = pts(&[1e-300, 1e300]);
        let vol = FieldPath::parse("a.volume").expect("path");
        assert_eq!(
            msg(rebase(&vol, &mut huge)),
            "`a.volume` changes too much to be rebased"
        );
    }

    #[test]
    fn marks_follow_the_style() {
        let spec = spec::parse("series: a, b\nstyle: candle\nbars: a.volume").expect("spec");
        let got: Vec<(String, Mark)> = marks(&spec)
            .into_iter()
            .map(|(p, m)| (p.to_string(), m))
            .collect();
        assert_eq!(
            got,
            [
                ("a".into(), Mark::Candle),
                ("b".into(), Mark::Line),
                ("a.volume".into(), Mark::Bar)
            ]
        );
        let step = spec::parse("series: a, b\nstyle: step").expect("spec");
        assert!(marks(&step).iter().all(|(_, m)| *m == Mark::Step));
    }
}
