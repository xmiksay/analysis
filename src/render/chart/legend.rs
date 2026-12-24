//! The legend under a chart (a swatch of each series' mark with its name
//! and unit) and below it the credits of the series' sources, a link where
//! the source gives one (pure).

use std::fmt::Write as _;

use super::svg::{AXIS, DOWN, Line, Mark, PALETTE, TEXT, UP, W, n};
use crate::connectors::Attribution;
use crate::render::xml_escape as esc;

const CREDIT_SIZE: f64 = 11.0;

fn label(line: &Line) -> String {
    if line.unit.is_empty() {
        line.name.clone()
    } else {
        format!("{} ({})", line.name, line.unit)
    }
}

/// Items of rough widths placed in rows: `(x, row)` each, and the number of
/// rows.
fn rows(widths: impl Iterator<Item = f64>) -> (Vec<(f64, usize)>, usize) {
    let (mut x, mut row, mut out) = (16.0, 0, Vec::new());
    for w in widths {
        if x + w > W - 16.0 && x > 16.0 {
            x = 16.0;
            row += 1;
        }
        out.push((x, row));
        x += w + 12.0;
    }
    let n = if out.is_empty() { 0 } else { row + 1 };
    (out, n)
}

/// Legend entries placed in rows (a rough width of the label at 12 px: no
/// font metrics here).
pub(super) fn layout(lines: &[Line]) -> (Vec<(f64, usize)>, usize) {
    rows(
        lines
            .iter()
            .map(|l| 28.0 + 7.0 * label(l).chars().count().min(60) as f64),
    )
}

/// Credits placed in rows, as the legend (at 11 px).
pub(super) fn credit_layout(credits: &[Attribution]) -> (Vec<(f64, usize)>, usize) {
    rows(
        credits
            .iter()
            .map(|a| 6.5 * a.text.chars().count().min(110) as f64),
    )
}

pub(super) fn items(
    s: &mut String,
    lines: &[Line],
    colors: &[&str],
    at: &[(f64, usize)],
    bottom: f64,
) {
    for ((l, color), (lx, row)) in lines.iter().zip(colors).zip(at) {
        let ly = bottom + 40.0 + 20.0 * *row as f64;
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
            esc(&label(l))
        );
    }
}

/// An absolute http(s) link, normalized as the sanitizer writes it.
fn link(url: &str) -> Option<String> {
    let u = url::Url::parse(url).ok()?;
    (matches!(u.scheme(), "http" | "https") && u.has_host()).then(|| u.to_string())
}

/// The credits under the legend's `legend_rows`.
pub(super) fn credits(
    s: &mut String,
    credits: &[Attribution],
    at: &[(f64, usize)],
    bottom: f64,
    legend_rows: usize,
) {
    for (a, (x, row)) in credits.iter().zip(at) {
        let y = n(bottom + 36.0 + 20.0 * legend_rows as f64 + 16.0 * *row as f64);
        let text = esc(&a.text);
        let x = n(*x);
        match a.url.as_deref().and_then(link) {
            Some(href) => {
                let _ = write!(
                    s,
                    "<a href=\"{}\"><text x=\"{x}\" y=\"{y}\" font-size=\"{CREDIT_SIZE}\" fill=\"{}\" \
                     text-decoration=\"underline\">{text}</text></a>",
                    esc(&href),
                    PALETTE[0]
                );
            }
            None => {
                let _ = write!(
                    s,
                    "<text x=\"{x}\" y=\"{y}\" font-size=\"{CREDIT_SIZE}\" fill=\"{AXIS}\">{text}</text>"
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
            link("https://www.cnb.cz/arad/").as_deref(),
            Some("https://www.cnb.cz/arad/")
        );
        assert_eq!(
            link("HTTP://Example.com").as_deref(),
            Some("http://example.com/")
        );
        for bad in [
            "javascript:alert(1)",
            "/analyses/x",
            "ftp://x.cz/",
            "data:text/html,x",
            "",
        ] {
            assert_eq!(link(bad), None, "{bad}");
        }
    }

    #[test]
    fn rows_wrap() {
        let (at, n) = rows([760.0, 50.0, 50.0].into_iter());
        assert_eq!((at, n), (vec![(16.0, 0), (16.0, 1), (78.0, 1)], 2));
        assert_eq!(rows(std::iter::empty()), (vec![], 0));
    }
}
