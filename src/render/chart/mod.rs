//! ```` ```chart ```` blocks: the body ([`spec`]), the series' data read for
//! it (≤ 8 series or field paths `slug.field`, ≤ 2 axes — left and right —,
//! `auto` buckets keeping ≤ 1000 points per series, ≤ 250 candles) and our
//! own SVG chart ([`svg`]: lines, steps, bars, candles, the sources'
//! credits) in a wide or a narrow [`layout`].

pub mod layout;
mod legend;
mod marks;
mod rebase;
pub mod spec;
pub mod svg;
pub mod ticks;

use chrono::Utc;
use futures_util::{StreamExt as _, TryStreamExt as _, stream};
use sea_orm::ConnectionTrait;
use uuid::Uuid;

pub use self::layout::ChartLayout;
use self::spec::{ChartBucket, ChartSpec, Style};
use self::svg::{Axis, Chart, Line, Mark};
use crate::connectors::Attribution;
use crate::domain::series::connector;
use crate::domain::series::period::Period;
use crate::domain::series::points::Read;
use crate::domain::series::points::{CHART_CANDLES, CHART_POINTS, auto_bucket};
use crate::domain::series::service::{self as series, points};
use crate::domain::series::{Agg, Bucket, FieldPath, Point, PointField, repo::SeriesModel};

/// Axes per chart.
const MAX_UNITS: usize = 2;
/// Reads of one chart at once.
const PARALLEL: usize = 4;

/// What a value axis measures: a unit, volumes (never on a price axis, even
/// of a unit-less series) or rebased lines (never with a level in `%`).
#[derive(Clone, Debug, PartialEq, Eq)]
enum Measure {
    Level(String),
    Volume,
    Rebased,
}

impl Measure {
    /// The unit shown on its axis and in the legend.
    fn unit(&self) -> &str {
        match self {
            Self::Level(u) => u,
            Self::Volume => "",
            Self::Rebased => "% change",
        }
    }

    /// Its name in the error of too many axes.
    fn name(&self) -> &str {
        match self {
            Self::Level(u) if u.is_empty() => "none",
            Self::Volume => "volume",
            other => other.unit(),
        }
    }
}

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
    rebased: bool,
    measure: Measure,
}

impl Wanted<'_> {
    /// Points drawn at most: legible candles, else [`CHART_POINTS`].
    fn limit(&self) -> u64 {
        match self.mark {
            Mark::Candle => CHART_CANDLES,
            _ => CHART_POINTS,
        }
    }

    /// How a bucket is read: a volume bar sums its bucket, whatever `fn`.
    fn read(&self, bucket: Bucket, agg: Agg) -> Read {
        let volume_bar = self.mark == Mark::Bar && self.path.field == PointField::Volume;
        Read {
            field: self.path.field,
            bucket,
            agg: if volume_bar { Agg::Sum } else { agg },
        }
    }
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
        let spans = series.iter().map(|w| async move {
            let span = points::span(db, &w.model, w.path.field, period).await?;
            let count = u64::try_from(span.count).unwrap_or(0);
            Ok::<_, Failed>(match (span.first, span.last) {
                (Some(first), Some(last)) => auto_bucket(w.limit(), count, first, last),
                _ => Bucket::None,
            })
        });
        // Futures built up front (lazy): a closure over `&Wanted` would not be `Send`.
        let needs: Vec<Bucket> = stream::iter(spans.collect::<Vec<_>>())
            .buffered(PARALLEL)
            .try_collect()
            .await?;
        return Ok(needs.into_iter().max().unwrap_or(Bucket::None));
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

/// The chart of a block's body as SVG in `layout` (not sanitized yet).
pub async fn render(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    body: &str,
    layout: ChartLayout,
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
        let measure = match path.field {
            _ if rebased => Measure::Rebased,
            PointField::Volume => Measure::Volume,
            f => Measure::Level(f.unit(&s.unit)),
        };
        ordered.push(Wanted {
            path,
            mark,
            rebased,
            measure,
            model: s.clone(),
        });
    }
    let mut axes: Vec<&Measure> = Vec::new();
    for w in &ordered {
        if !axes.contains(&&w.measure) {
            axes.push(&w.measure);
        }
    }
    if axes.len() > MAX_UNITS {
        let names: Vec<&str> = axes.iter().map(|m| m.name()).collect();
        return Err(Failed::Spec(format!(
            "at most {MAX_UNITS} units per chart (found {})",
            names.join(", ")
        )));
    }
    let left = axes.first().map(|m| (*m).clone());
    let period = Period::parse(spec.from.as_deref(), spec.to.as_deref(), Utc::now())
        .map_err(|_| Failed::Spec("invalid period".into()))?;
    let bucket = bucket(db, &spec, &ordered, period).await?;
    let reads: Vec<_> = ordered
        .iter()
        .map(|w| async move {
            let read = w.read(bucket, spec.agg);
            Ok::<_, Failed>(
                points::latest(db, &w.model, period, read, w.limit())
                    .await?
                    .0,
            )
        })
        .collect();
    let mut read: Vec<Vec<Point>> = stream::iter(reads).buffered(PARALLEL).try_collect().await?;
    for (w, pts) in ordered.iter().zip(&read) {
        let no_ohlc = !pts.iter().any(|p| svg::ohlc(p).is_some());
        if w.mark == Mark::Candle && !pts.is_empty() && no_ohlc {
            return Err(Failed::Spec(format!(
                "`{}` has no OHLC data in the period",
                w.path
            )));
        }
    }
    if spec.rebase {
        let mut lines: Vec<(&FieldPath, Vec<Point>)> = ordered
            .iter()
            .zip(read.iter_mut())
            .filter(|(w, _)| w.rebased)
            .map(|(w, pts)| (w.path, std::mem::take(pts)))
            .collect();
        rebase::rebase(&mut lines).map_err(Failed::Spec)?;
        let mut rebased = lines.into_iter();
        for (w, pts) in ordered.iter().zip(read.iter_mut()) {
            if !w.rebased {
                continue;
            }
            if let Some((_, r)) = rebased.next() {
                *pts = r;
            }
        }
    }
    let mut lines = Vec::with_capacity(ordered.len());
    for (w, pts) in ordered.iter().zip(read) {
        let name = match w.path.field {
            PointField::Close => w.model.name.clone(),
            f => format!("{} {}", w.model.name, f.name()),
        };
        lines.push(Line {
            name,
            axis: if Some(&w.measure) == left.as_ref() {
                Axis::Left
            } else {
                Axis::Right
            },
            unit: w.measure.unit().to_string(),
            mark: w.mark,
            points: pts,
        });
    }
    Ok(svg::draw(&Chart {
        title: spec.title.clone(),
        lines,
        area: spec.area,
        attribution: attribution(&ordered),
        layout,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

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
