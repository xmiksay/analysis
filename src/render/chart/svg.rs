//! The chart as SVG (pure, deterministic: coordinates with two decimals, a
//! fixed palette): one or two value axes (left: the first unit, right: the
//! second), time axis with calendar ticks, grid, the series ([`super::marks`]:
//! lines, steps, bars, candles), a legend with the units and the sources'
//! credits ([`super::legend`]), a title; "No data" when empty.

use std::fmt::Write as _;

use chrono::{DateTime, Duration, Utc};

use super::layout::{ChartLayout, Dims};
use super::legend;
use super::marks;
use super::ticks::{Scale, time_ticks};
use crate::connectors::Attribution;
use crate::domain::series::Point;
use crate::render::xml_escape as esc;

pub(super) const PALETTE: [&str; 8] = [
    "#2563eb", "#dc2626", "#16a34a", "#d97706", "#7c3aed", "#0891b2", "#db2777", "#4b5563",
];
/// Candles: rising hollow, falling filled — told apart without the color too.
pub(super) const UP: &str = "#16a34a";
pub(super) const DOWN: &str = "#dc2626";
pub(super) const TEXT: &str = "#374151";
pub(super) const GRID: &str = "#e5e7eb";
pub(super) const AXIS: &str = "#9ca3af";
/// The plot's least height (px); a taller legend makes the drawing taller.
const MIN_PLOT: f64 = 120.0;
/// The slot of a lone bar or candle.
const DAY_MS: i64 = 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Left,
    Right,
}

/// How a series is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mark {
    #[default]
    Line,
    /// Each value held until the next point.
    Step,
    /// From 0, either way.
    Bar,
    /// The points' OHLC; points without it draw nothing.
    Candle,
}

/// A drawn series.
#[derive(Clone, Debug)]
pub struct Line {
    pub name: String,
    pub unit: String,
    pub axis: Axis,
    pub mark: Mark,
    /// Oldest first.
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, Default)]
pub struct Chart {
    pub title: Option<String>,
    pub lines: Vec<Line>,
    /// Fill under each line and step.
    pub area: bool,
    /// The credits of the series' sources, distinct, in series order.
    pub attribution: Vec<Attribution>,
    pub layout: ChartLayout,
}

/// The plot rectangle.
pub(super) struct Frame {
    pub left: f64,
    pub right: f64,
    pub top: f64,
    pub bottom: f64,
}

impl Frame {
    pub fn y(&self, sc: &Scale, v: f64) -> f64 {
        self.bottom - (v - sc.min) / (sc.max - sc.min) * (self.bottom - self.top)
    }
}

/// The frame with its time axis.
pub(super) struct Plot {
    pub f: Frame,
    t0: DateTime<Utc>,
    span_ms: f64,
    /// The width of one bar / candle slot (px).
    pub slot: f64,
}

impl Plot {
    pub fn x(&self, t: DateTime<Utc>) -> f64 {
        self.f.left + (t - self.t0).num_milliseconds() as f64 / self.span_ms * self.width()
    }

    fn width(&self) -> f64 {
        self.f.right - self.f.left
    }
}

pub(super) fn n(v: f64) -> String {
    let v = (v * 100.0).round() / 100.0;
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

/// A candle's `(open, high, low, close)`.
pub(super) fn ohlc(p: &Point) -> Option<(f64, f64, f64, f64)> {
    Some((p.open?, p.high?, p.low?, p.close?))
}

/// The points a series draws: a candle's only those with OHLC.
pub(super) fn drawn(l: &Line) -> impl Iterator<Item = &Point> {
    l.points
        .iter()
        .filter(move |p| l.mark != Mark::Candle || ohlc(p).is_some())
}

fn slotted(l: &Line) -> bool {
    matches!(l.mark, Mark::Bar | Mark::Candle)
}

/// The color of each series: the palette in order; with candles (green /
/// red) the other series skip those two.
pub(super) fn colors(lines: &[Line]) -> Vec<&'static str> {
    let candles = lines.iter().any(|l| l.mark == Mark::Candle);
    let palette: Vec<&'static str> = PALETTE
        .into_iter()
        .filter(|c| !candles || (*c != UP && *c != DOWN))
        .collect();
    let mut next = 0;
    lines
        .iter()
        .map(|l| {
            if l.mark == Mark::Candle {
                return UP;
            }
            let c = palette.get(next % palette.len()).copied().unwrap_or(TEXT);
            next += 1;
            c
        })
        .collect()
}

/// The typical time between neighbouring bars or candles of a series (ms):
/// the median gap, so one close pair does not shrink them all.
pub(super) fn slot_ms(lines: &[Line]) -> Option<i64> {
    let mut gaps: Vec<i64> = lines
        .iter()
        .filter(|l| slotted(l))
        .flat_map(|l| {
            let ts: Vec<DateTime<Utc>> = drawn(l).map(|p| p.ts).collect();
            ts.windows(2)
                .filter_map(|w| match w {
                    [a, b] => Some((*b - *a).num_milliseconds()),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
        .filter(|d| *d > 0)
        .collect();
    gaps.sort_unstable();
    gaps.get(gaps.len() / 2).copied()
}

/// The time axis: the drawn points, with half a slot of room around bars
/// and candles (they are centered on their time).
fn domain(lines: &[Line], slot: Option<i64>) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let ts = lines.iter().flat_map(|l| drawn(l).map(|p| p.ts));
    let (lo, hi) = ts.fold(
        None,
        |acc: Option<(DateTime<Utc>, DateTime<Utc>)>, t| match acc {
            None => Some((t, t)),
            Some((a, b)) => Some((a.min(t), b.max(t))),
        },
    )?;
    Some(if lines.iter().any(slotted) {
        let half = Duration::milliseconds(slot.unwrap_or(DAY_MS) / 2);
        (lo - half, hi + half)
    } else if lo == hi {
        (lo - Duration::hours(12), hi + Duration::hours(12))
    } else {
        (lo, hi)
    })
}

/// The scale of an axis over what it draws: candles' highs and lows, bars
/// from 0.
fn scale_of(lines: &[Line], axis: Axis, steps: u32) -> Option<Scale> {
    let mut vals = Vec::new();
    for l in lines.iter().filter(|l| l.axis == axis) {
        for p in drawn(l) {
            match ohlc(p).filter(|_| l.mark == Mark::Candle) {
                Some((_, high, low, _)) => vals.extend([low, high]),
                None => vals.push(p.value),
            }
        }
        if l.mark == Mark::Bar && !l.points.is_empty() {
            vals.push(0.0);
        }
    }
    let (&first, rest) = vals.split_first()?;
    let (lo, hi) = rest
        .iter()
        .fold((first, first), |(a, b), v| (a.min(*v), b.max(*v)));
    Some(Scale::nice(lo, hi, steps))
}

/// The chart's SVG document.
pub fn draw(c: &Chart) -> String {
    let d = c.layout.dims();
    let colors = colors(&c.lines);
    let (legend, rows) = legend::layout(&c.lines, d);
    let (credits, credit_rows) = legend::credit_layout(&c.attribution, d);
    let title_h = if c.title.is_some() { d.title_h } else { 0.0 };
    let has_right = c.lines.iter().any(|l| l.axis == Axis::Right);
    let top = 20.0 + title_h;
    let under = d.time_band + d.legend_row * rows as f64 + d.credit_row * credit_rows as f64;
    // Many legend / credit rows (8 long names, the narrow layout) would leave no plot: the drawing grows instead.
    let bottom = (d.h - under).max(top + MIN_PLOT);
    let h = bottom + under;
    let f = Frame {
        left: d.axis_margin,
        right: d.w
            - if has_right {
                d.axis_margin
            } else {
                d.edge_margin
            },
        top,
        bottom,
    };
    let mut s = String::new();
    let aria = c.title.as_deref().unwrap_or("Chart");
    let _ = write!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {} {}\" width=\"100%\" \
         role=\"img\" aria-label=\"{}\" font-family=\"sans-serif\" font-size=\"{}\">",
        n(d.w),
        n(h),
        esc(aria),
        n(d.font)
    );
    if let Some(t) = &c.title {
        let _ = write!(
            s,
            "<title>{0}</title><text x=\"{1}\" y=\"22\" text-anchor=\"middle\" fill=\"{TEXT}\" \
             font-size=\"{2}\" font-weight=\"bold\">{0}</text>",
            esc(t),
            n(d.w / 2.0),
            n(d.title_font)
        );
    }
    let slot = slot_ms(&c.lines);
    let ly = scale_of(&c.lines, Axis::Left, d.value_ticks);
    let (Some((t0, t1)), Some(ly)) = (domain(&c.lines, slot), ly) else {
        let _ = write!(
            s,
            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"none\" stroke=\"{GRID}\"/>\
             <text x=\"{}\" y=\"{}\" text-anchor=\"middle\" fill=\"{AXIS}\">No data</text>",
            n(f.left),
            n(f.top),
            n(f.right - f.left),
            n(f.bottom - f.top),
            n((f.left + f.right) / 2.0),
            n((f.top + f.bottom) / 2.0)
        );
        legend::items(&mut s, &c.lines, &colors, &legend, f.bottom, d);
        legend::credits(&mut s, &c.attribution, &credits, f.bottom, rows, d);
        s.push_str("</svg>");
        return s;
    };
    let ry = scale_of(&c.lines, Axis::Right, d.value_ticks);
    let span_ms = (t1 - t0).num_milliseconds().max(1) as f64;
    let slot_px = slot.unwrap_or(DAY_MS) as f64 / span_ms * (f.right - f.left);
    let p = Plot {
        f,
        t0,
        span_ms,
        slot: slot_px,
    };
    axes(&mut s, c, d, &p, (&ly, ry.as_ref()), t1);
    let scale = |axis| match axis {
        Axis::Left => &ly,
        Axis::Right => ry.as_ref().unwrap_or(&ly),
    };
    // Bars under everything else.
    marks::bars(&mut s, &p, &c.lines, &colors, scale);
    for (l, color) in c.lines.iter().zip(&colors) {
        match l.mark {
            Mark::Line | Mark::Step => marks::line(&mut s, &p, l, scale(l.axis), color, c.area),
            Mark::Candle => marks::candles(&mut s, &p, l, scale(l.axis)),
            Mark::Bar => {}
        }
    }
    legend::items(&mut s, &c.lines, &colors, &legend, p.f.bottom, d);
    legend::credits(&mut s, &c.attribution, &credits, p.f.bottom, rows, d);
    s.push_str("</svg>");
    s
}

/// The grid, both value axes with their units and the time axis.
fn axes(
    s: &mut String,
    c: &Chart,
    d: &Dims,
    p: &Plot,
    (ly, ry): (&Scale, Option<&Scale>),
    t1: DateTime<Utc>,
) {
    let f = &p.f;
    for v in ly.ticks() {
        let yy = n(f.y(ly, v));
        let _ = write!(
            s,
            "<line x1=\"{}\" y1=\"{yy}\" x2=\"{}\" y2=\"{yy}\" stroke=\"{GRID}\"/>\
             <text x=\"{}\" y=\"{yy}\" dy=\"4\" text-anchor=\"end\" fill=\"{TEXT}\">{}</text>",
            n(f.left),
            n(f.right),
            n(f.left - 6.0),
            esc(&ly.label(v))
        );
    }
    if let Some(ry) = ry {
        for v in ry.ticks() {
            let _ = write!(
                s,
                "<text x=\"{}\" y=\"{}\" dy=\"4\" fill=\"{TEXT}\">{}</text>",
                n(f.right + 6.0),
                n(f.y(ry, v)),
                esc(&ry.label(v))
            );
        }
    }
    let units = |axis| {
        c.lines
            .iter()
            .find(|l| l.axis == axis)
            .map(|l| l.unit.clone())
            .unwrap_or_default()
    };
    let (lu, ru) = (units(Axis::Left), units(Axis::Right));
    if !lu.is_empty() {
        let _ = write!(
            s,
            "<text x=\"{}\" y=\"{}\" fill=\"{AXIS}\">{}</text>",
            n(8.0),
            n(f.top - 8.0),
            esc(&lu)
        );
    }
    if c.lines.iter().any(|l| l.axis == Axis::Right) && !ru.is_empty() {
        let _ = write!(
            s,
            "<text x=\"{}\" y=\"{}\" text-anchor=\"end\" fill=\"{AXIS}\">{}</text>",
            n(d.w - 8.0),
            n(f.top - 8.0),
            esc(&ru)
        );
    }
    let _ = write!(
        s,
        "<line x1=\"{0}\" y1=\"{1}\" x2=\"{2}\" y2=\"{1}\" stroke=\"{AXIS}\"/>",
        n(f.left),
        n(f.bottom),
        n(f.right)
    );
    for (t, l) in time_ticks(p.t0, t1, d.time_ticks, d.short_dates) {
        let xx = n(p.x(t));
        let _ = write!(
            s,
            "<line x1=\"{xx}\" y1=\"{0}\" x2=\"{xx}\" y2=\"{1}\" stroke=\"{AXIS}\"/>\
             <text x=\"{xx}\" y=\"{2}\" text-anchor=\"middle\" fill=\"{TEXT}\">{3}</text>",
            n(f.bottom),
            n(f.bottom + 4.0),
            n(f.bottom + d.time_band - 14.0),
            esc(&l)
        );
    }
}

#[cfg(test)]
#[path = "svg_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "svg_style_tests.rs"]
mod style_tests;
