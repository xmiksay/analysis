//! The legend under a chart (a swatch of each series' mark with its name
//! and unit) and below it the credits of the series' sources, a link where
//! the source gives one (pure).

use std::fmt::Write as _;

use super::layout::{Dims, clip};
use super::svg::{AXIS, DOWN, Line, Mark, PALETTE, TEXT, UP, n};
use crate::connectors::Attribution;
use crate::render::sanitize::absolute_http;
use crate::render::xml_escape as esc;

fn label(line: &Line, d: &Dims) -> String {
    let full = if line.unit.is_empty() {
        line.name.clone()
    } else {
        format!("{} ({})", line.name, line.unit)
    };
    clip(&full, d.max_label)
}

/// Items of rough widths placed in rows `width` wide: `(x, row)` each, and
/// the number of rows.
fn rows(widths: impl Iterator<Item = f64>, width: f64) -> (Vec<(f64, usize)>, usize) {
    let (mut x, mut row, mut out) = (16.0, 0, Vec::new());
    for w in widths {
        if x + w > width - 16.0 && x > 16.0 {
            x = 16.0;
            row += 1;
        }
        out.push((x, row));
        x += w + 12.0;
    }
    let n = if out.is_empty() { 0 } else { row + 1 };
    (out, n)
}

/// Legend entries placed in rows (a rough width of the label: no font
/// metrics here).
pub(super) fn layout(lines: &[Line], d: &Dims) -> (Vec<(f64, usize)>, usize) {
    let width = |l| 28.0 + d.legend_char * label(l, d).chars().count().min(60) as f64;
    rows(lines.iter().map(width), d.w)
}

/// Credits placed in rows, as the legend.
pub(super) fn credit_layout(credits: &[Attribution], d: &Dims) -> (Vec<(f64, usize)>, usize) {
    let width = |a: &Attribution| d.credit_char * credit(a, d).chars().count().min(110) as f64;
    rows(credits.iter().map(width), d.w)
}

fn credit(a: &Attribution, d: &Dims) -> String {
    clip(&a.text, d.max_credit)
}

pub(super) fn items(
    s: &mut String,
    lines: &[Line],
    colors: &[&str],
    at: &[(f64, usize)],
    bottom: f64,
    d: &Dims,
) {
    for ((l, color), (lx, row)) in lines.iter().zip(colors).zip(at) {
        let ly = bottom + d.time_band + 8.0 + d.legend_row * *row as f64;
        let (x0, x1, tx, yy) = (n(*lx), n(lx + 20.0), n(lx + 26.0), n(ly));
        match l.mark {
            Mark::Line | Mark::Step => {
                let _ = write!(
                    s,
                    "<line x1=\"{x0}\" y1=\"{yy}\" x2=\"{x1}\" y2=\"{yy}\" stroke=\"{color}\" stroke-width=\"3\"/>"
                );
            }
            Mark::Bar => {
                let _ = write!(
                    s,
                    "<rect x=\"{x0}\" y=\"{}\" width=\"20\" height=\"10\" fill=\"{color}\" fill-opacity=\"0.5\"/>",
                    n(ly - 5.0)
                );
            }
            Mark::Candle => {
                let _ = write!(
                    s,
                    "<rect x=\"{x0}\" y=\"{0}\" width=\"7\" height=\"10\" fill=\"none\" stroke=\"{UP}\"/>\
                     <rect x=\"{1}\" y=\"{0}\" width=\"7\" height=\"10\" fill=\"{DOWN}\" stroke=\"{DOWN}\"/>",
                    n(ly - 5.0),
                    n(lx + 12.0)
                );
            }
        }
        let _ = write!(
            s,
            "<text x=\"{tx}\" y=\"{yy}\" dy=\"4\" fill=\"{TEXT}\">{}</text>",
            esc(&label(l, d))
        );
    }
}

/// The credits under the legend's `legend_rows`.
pub(super) fn credits(
    s: &mut String,
    credits: &[Attribution],
    at: &[(f64, usize)],
    bottom: f64,
    legend_rows: usize,
    d: &Dims,
) {
    let size = n(d.credit_font);
    for (a, (x, row)) in credits.iter().zip(at) {
        let y = bottom + d.time_band + 4.0;
        let y = n(y + d.legend_row * legend_rows as f64 + d.credit_row * *row as f64);
        let text = esc(&credit(a, d));
        let x = n(*x);
        match a.url.as_deref().and_then(absolute_http) {
            Some(href) => {
                let _ = write!(
                    s,
                    "<a href=\"{}\"><text x=\"{x}\" y=\"{y}\" font-size=\"{size}\" fill=\"{}\" \
                     text-decoration=\"underline\">{text}</text></a>",
                    esc(&href),
                    PALETTE[0]
                );
            }
            None => {
                let _ = write!(
                    s,
                    "<text x=\"{x}\" y=\"{y}\" font-size=\"{size}\" fill=\"{AXIS}\">{text}</text>"
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_absolute_http() {
        assert_eq!(
            absolute_http("https://www.cnb.cz/arad/").as_deref(),
            Some("https://www.cnb.cz/arad/")
        );
        assert_eq!(
            absolute_http("HTTP://Example.com").as_deref(),
            Some("http://example.com/")
        );
        for bad in [
            "javascript:alert(1)",
            "/analyses/x",
            "ftp://x.cz/",
            "data:text/html,x",
            "",
        ] {
            assert_eq!(absolute_http(bad), None, "{bad}");
        }
    }

    #[test]
    fn rows_wrap() {
        let (at, n) = rows([760.0, 50.0, 50.0].into_iter(), 800.0);
        assert_eq!((at, n), (vec![(16.0, 0), (16.0, 1), (78.0, 1)], 2));
        assert_eq!(rows(std::iter::empty(), 800.0), (vec![], 0));
        // Half as wide, rows wrap sooner.
        assert_eq!(rows([300.0, 50.0, 300.0].into_iter(), 400.0).1, 2);
    }
}
