//! The series of a chart drawn into its plot (pure): lines and steps
//! (optionally filled), bars from 0 (grouped side by side in their slot),
//! candles (rising hollow, falling filled).

use std::fmt::Write as _;

use super::svg::{AXIS, DOWN, Line, Mark, Plot, UP, n, ohlc};
use super::ticks::Scale;

/// The share of its slot a bar group or a candle takes.
const FILL: f64 = 0.7;
const MAX_WIDTH: f64 = 24.0;

/// The path of a line (`x y` joined by `L`); a step holds each value until
/// the next point (across, then up or down).
fn path(pts: &[(f64, f64)], step: bool) -> String {
    let mut out: Vec<String> = Vec::with_capacity(pts.len() * 2);
    let mut prev: Option<f64> = None;
    for (x, y) in pts {
        if let (true, Some(py)) = (step, prev) {
            out.push(format!("{} {}", n(*x), n(py)));
        }
        out.push(format!("{} {}", n(*x), n(*y)));
        prev = Some(*y);
    }
    out.join("L")
}

/// A line or step series; a lone point is a dot.
pub(super) fn line(s: &mut String, p: &Plot, l: &Line, sc: &Scale, color: &str, area: bool) {
    let pts: Vec<(f64, f64)> = l
        .points
        .iter()
        .map(|pt| (p.x(pt.ts), p.f.y(sc, pt.value)))
        .collect();
    match pts.as_slice() {
        [] => {}
        [(px, py)] => {
            let _ = write!(
                s,
                "<circle cx=\"{}\" cy=\"{}\" r=\"3\" fill=\"{color}\"/>",
                n(*px),
                n(*py)
            );
        }
        [(fx, _), .., (lx, _)] => {
            let d = path(&pts, l.mark == Mark::Step);
            if area {
                let base = n(p.f.y(sc, sc.min.max(0.0).min(sc.max)));
                let _ = write!(
                    s,
                    "<path d=\"M{} {base}L{d}L{} {base}Z\" fill=\"{color}\" fill-opacity=\"0.15\" stroke=\"none\"/>",
                    n(*fx),
                    n(*lx)
                );
            }
            let _ = write!(
                s,
                "<path d=\"M{d}\" fill=\"none\" stroke=\"{color}\" stroke-width=\"2\" \
                 stroke-linejoin=\"round\" stroke-linecap=\"round\"/>"
            );
        }
    }
}

/// Every bar series, side by side within each slot; a baseline at 0 where
/// an axis with bars goes below it.
pub(super) fn bars<'a>(
    s: &mut String,
    p: &Plot,
    lines: &[Line],
    colors: &[&str],
    scale: impl Fn(super::svg::Axis) -> &'a Scale,
) {
    let bars: Vec<(&Line, &str)> = lines
        .iter()
        .zip(colors.iter().copied())
        .filter(|(l, _)| l.mark == Mark::Bar)
        .collect();
    if bars.is_empty() {
        return;
    }
    let group = (p.slot * FILL).clamp(1.0, MAX_WIDTH * bars.len() as f64);
    let w = group / bars.len() as f64;
    let mut baselines: Vec<String> = Vec::new();
    for (k, (l, color)) in bars.iter().enumerate() {
        let sc = scale(l.axis);
        let zero = p.f.y(sc, 0.0);
        if sc.min < 0.0 && !baselines.contains(&n(zero)) {
            baselines.push(n(zero));
        }
        for pt in &l.points {
            let x = p.x(pt.ts) - group / 2.0 + w * k as f64;
            let y = p.f.y(sc, pt.value);
            let _ = write!(
                s,
                "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{color}\" fill-opacity=\"0.5\"/>",
                n(x),
                n(y.min(zero)),
                n(w),
                n((y - zero).abs())
            );
        }
    }
    for y in baselines {
        let _ = write!(
            s,
            "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\" stroke=\"{AXIS}\"/>",
            n(p.f.left),
            n(p.f.right)
        );
    }
}

/// A candle per point with OHLC: the wick from low to high, the body from
/// open to close (at least 1 px), hollow when the close is not below the open.
pub(super) fn candles(s: &mut String, p: &Plot, l: &Line, sc: &Scale) {
    let w = (p.slot * FILL).clamp(1.0, MAX_WIDTH);
    for pt in &l.points {
        let Some((open, high, low, close)) = ohlc(pt) else {
            continue;
        };
        let up = close >= open;
        let color = if up { UP } else { DOWN };
        let x = n(p.x(pt.ts));
        let top = p.f.y(sc, open.max(close));
        let bottom = top + (p.f.y(sc, open.min(close)) - top).max(1.0);
        let _ = write!(
            s,
            "<path d=\"M{x} {}L{x} {}M{x} {}L{x} {}\" stroke=\"{color}\"/>\
             <rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\" fill=\"{}\" stroke=\"{color}\"/>",
            n(p.f.y(sc, high)),
            n(top),
            n(bottom),
            n(p.f.y(sc, low)),
            n(p.x(pt.ts) - w / 2.0),
            n(top),
            n(w),
            n(bottom - top),
            if up { "none" } else { color }
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_hold_the_value() {
        let pts = [(0.0, 10.0), (5.0, 20.0), (9.0, 15.5)];
        assert_eq!(path(&pts, false), "0 10L5 20L9 15.5");
        assert_eq!(path(&pts, true), "0 10L5 10L5 20L9 20L9 15.5");
        assert_eq!(path(&pts[..1], true), "0 10");
        assert_eq!(path(&[], true), "");
    }
}
