//! The line chart as SVG (pure, deterministic: coordinates with two
//! decimals, a fixed palette): one or two value axes (left: the first unit,
//! right: the second), time axis with calendar ticks, grid, lines (optionally
//! filled), a legend with the units, a title; "No data" when empty.

use std::fmt::Write as _;

use chrono::{DateTime, Duration, Utc};

use super::ticks::{Scale, time_ticks};
use crate::domain::series::Point;
use crate::render::xml_escape as esc;

const W: f64 = 800.0;
const H: f64 = 400.0;
const PALETTE: [&str; 8] = [
    "#2563eb", "#dc2626", "#16a34a", "#d97706", "#7c3aed", "#0891b2", "#db2777", "#4b5563",
];
const TEXT: &str = "#374151";
const GRID: &str = "#e5e7eb";
const AXIS: &str = "#9ca3af";
const FONT: &str = "font-family=\"sans-serif\" font-size=\"12\"";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Left,
    Right,
}

#[derive(Clone, Debug)]
pub struct Line {
    pub name: String,
    pub unit: String,
    pub axis: Axis,
    /// Oldest first.
    pub points: Vec<Point>,
}

#[derive(Clone, Debug, Default)]
pub struct Chart {
    pub title: Option<String>,
    pub lines: Vec<Line>,
    /// Fill under each line.
    pub area: bool,
}

/// The plot rectangle.
struct Frame {
    left: f64,
    right: f64,
    top: f64,
    bottom: f64,
}

fn n(v: f64) -> String {
    let v = (v * 100.0).round() / 100.0;
    let s = format!("{v:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    if s == "-0" { "0".into() } else { s.into() }
}

fn label(line: &Line) -> String {
    if line.unit.is_empty() {
        line.name.clone()
    } else {
        format!("{} ({})", line.name, line.unit)
    }
}

/// Legend entries placed in rows: `(x, row)` each, and the number of rows.
fn legend_layout(lines: &[Line]) -> (Vec<(f64, usize)>, usize) {
    let (mut x, mut row, mut out) = (16.0, 0, Vec::new());
    for l in lines {
        // A rough width of the label at 12 px (no font metrics here).
        let w = 28.0 + 7.0 * label(l).chars().count().min(60) as f64;
        if x + w > W - 16.0 && x > 16.0 {
            x = 16.0;
            row += 1;
        }
        out.push((x, row));
        x += w + 12.0;
    }
    (out, if lines.is_empty() { 0 } else { row + 1 })
}

fn domain(lines: &[Line]) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let ts = lines.iter().flat_map(|l| l.points.iter().map(|p| p.ts));
    let (lo, hi) = ts.fold(
        None,
        |acc: Option<(DateTime<Utc>, DateTime<Utc>)>, t| match acc {
            None => Some((t, t)),
            Some((a, b)) => Some((a.min(t), b.max(t))),
        },
    )?;
    Some(if lo == hi {
        (lo - Duration::hours(12), hi + Duration::hours(12))
    } else {
        (lo, hi)
    })
}

fn scale_of(lines: &[Line], axis: Axis) -> Option<Scale> {
    let mut vals = lines
        .iter()
        .filter(|l| l.axis == axis)
        .flat_map(|l| l.points.iter().map(|p| p.value));
    let first = vals.next()?;
    let (lo, hi) = vals.fold((first, first), |(a, b), v| (a.min(v), b.max(v)));
    Some(Scale::nice(lo, hi, 5))
}

/// The chart's SVG document.
pub fn draw(c: &Chart) -> String {
    let (legend, rows) = legend_layout(&c.lines);
    let title_h = if c.title.is_some() { 28.0 } else { 0.0 };
    let has_right = c.lines.iter().any(|l| l.axis == Axis::Right);
    let f = Frame {
        left: 64.0,
        right: W - if has_right { 64.0 } else { 20.0 },
        top: 20.0 + title_h,
        bottom: H - 32.0 - 20.0 * rows as f64,
    };
    let mut s = String::new();
    let aria = c.title.as_deref().unwrap_or("Chart");
    let _ = write!(
        s,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {W} {H}\" width=\"100%\" \
         role=\"img\" aria-label=\"{}\" {FONT}>",
        esc(aria)
    );
    if let Some(t) = &c.title {
        let _ = write!(
            s,
            "<title>{0}</title><text x=\"{1}\" y=\"22\" text-anchor=\"middle\" fill=\"{TEXT}\" \
             font-size=\"15\" font-weight=\"bold\">{0}</text>",
            esc(t),
            n(W / 2.0)
        );
    }
    let (Some((t0, t1)), Some(ly)) = (domain(&c.lines), scale_of(&c.lines, Axis::Left)) else {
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
        legend_items(&mut s, c, &legend, f.bottom);
        s.push_str("</svg>");
        return s;
    };
    let ry = scale_of(&c.lines, Axis::Right);
    let span = (t1 - t0).num_milliseconds().max(1) as f64;
    let x =
        |t: DateTime<Utc>| f.left + (t - t0).num_milliseconds() as f64 / span * (f.right - f.left);
    let y = |sc: &Scale, v: f64| f.bottom - (v - sc.min) / (sc.max - sc.min) * (f.bottom - f.top);
    // Grid and the left axis.
    for v in ly.ticks() {
        let yy = n(y(&ly, v));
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
    if let Some(ry) = &ry {
        for v in ry.ticks() {
            let _ = write!(
                s,
                "<text x=\"{}\" y=\"{}\" dy=\"4\" fill=\"{TEXT}\">{}</text>",
                n(f.right + 6.0),
                n(y(ry, v)),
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
    if has_right && !ru.is_empty() {
        let _ = write!(
            s,
            "<text x=\"{}\" y=\"{}\" text-anchor=\"end\" fill=\"{AXIS}\">{}</text>",
            n(W - 8.0),
            n(f.top - 8.0),
            esc(&ru)
        );
    }
    // The time axis.
    let _ = write!(
        s,
        "<line x1=\"{0}\" y1=\"{1}\" x2=\"{2}\" y2=\"{1}\" stroke=\"{AXIS}\"/>",
        n(f.left),
        n(f.bottom),
        n(f.right)
    );
    for (t, l) in time_ticks(t0, t1, 7) {
        let xx = n(x(t));
        let _ = write!(
            s,
            "<line x1=\"{xx}\" y1=\"{0}\" x2=\"{xx}\" y2=\"{1}\" stroke=\"{AXIS}\"/>\
             <text x=\"{xx}\" y=\"{2}\" text-anchor=\"middle\" fill=\"{TEXT}\">{3}</text>",
            n(f.bottom),
            n(f.bottom + 4.0),
            n(f.bottom + 18.0),
            esc(&l)
        );
    }
    // The lines.
    for (i, l) in c.lines.iter().enumerate() {
        let sc = match l.axis {
            Axis::Left => &ly,
            Axis::Right => ry.as_ref().unwrap_or(&ly),
        };
        let color = PALETTE[i % PALETTE.len()];
        let pts: Vec<(String, String)> = l
            .points
            .iter()
            .map(|p| (n(x(p.ts)), n(y(sc, p.value))))
            .collect();
        let d: Vec<String> = pts.iter().map(|(a, b)| format!("{a} {b}")).collect();
        match pts.as_slice() {
            [] => {}
            [(px, py)] => {
                let _ = write!(
                    s,
                    "<circle cx=\"{px}\" cy=\"{py}\" r=\"3\" fill=\"{color}\"/>"
                );
            }
            [(fx, _), .., (lx, _)] => {
                if c.area {
                    let base = n(y(sc, sc.min.max(0.0).min(sc.max)));
                    let _ = write!(
                        s,
                        "<path d=\"M{fx} {base}L{}L{lx} {base}Z\" fill=\"{color}\" fill-opacity=\"0.15\" stroke=\"none\"/>",
                        d.join("L")
                    );
                }
                let _ = write!(
                    s,
                    "<path d=\"M{}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" \
                     stroke-linejoin=\"round\" stroke-linecap=\"round\"/>",
                    d.join("L")
                );
            }
        }
    }
    legend_items(&mut s, c, &legend, f.bottom);
    s.push_str("</svg>");
    s
}

fn legend_items(s: &mut String, c: &Chart, at: &[(f64, usize)], bottom: f64) {
    for (i, (l, (lx, row))) in c.lines.iter().zip(at).enumerate() {
        let color = PALETTE[i % PALETTE.len()];
        let (x0, x1, tx) = (n(*lx), n(lx + 20.0), n(lx + 26.0));
        let ly = n(bottom + 40.0 + 20.0 * *row as f64);
        let text = esc(&label(l));
        let _ = write!(
            s,
            "<line x1=\"{x0}\" y1=\"{ly}\" x2=\"{x1}\" y2=\"{ly}\" stroke=\"{color}\" stroke-width=\"3\"/>\
             <text x=\"{tx}\" y=\"{ly}\" dy=\"4\" fill=\"{TEXT}\">{text}</text>"
        );
    }
}

#[cfg(test)]
#[path = "svg_tests.rs"]
mod tests;
