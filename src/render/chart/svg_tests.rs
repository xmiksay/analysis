//! Snapshots of the chart renderer (`snapshots/*.svg`; `UPDATE_SNAPSHOTS=1`
//! rewrites them — look at the result before committing it) and its rules.

use chrono::{DateTime, Duration, Utc};

use super::*;
use crate::render::chart::layout::ChartLayout;
use crate::render::sanitize::sanitize;

pub(super) fn at(s: &str) -> DateTime<Utc> {
    DateTime::parse_from_rfc3339(s)
        .expect(s)
        .with_timezone(&Utc)
}

pub(super) fn series(start: &str, days: i64, f: impl Fn(i64) -> f64) -> Vec<Point> {
    (0..days)
        .map(|i| Point::new(at(start) + Duration::days(i), f(i)))
        .collect()
}

pub(super) fn line(name: &str, unit: &str, axis: Axis, points: Vec<Point>) -> Line {
    Line {
        name: name.into(),
        unit: unit.into(),
        axis,
        mark: Mark::Line,
        points,
    }
}

pub(super) fn snapshot(name: &str, svg: &str) {
    let path = format!(
        "{}/src/render/chart/snapshots/{name}.svg",
        env!("CARGO_MANIFEST_DIR")
    );
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, svg).expect("write snapshot");
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    assert_eq!(
        svg, want,
        "{name}: run with UPDATE_SNAPSHOTS=1 and review the diff"
    );
}

fn two_axes() -> Chart {
    Chart {
        title: Some("EUR & CZK <rates>".into()),
        lines: vec![
            line(
                "EUR buy",
                "CZK",
                Axis::Left,
                series("2026-01-01T00:00:00Z", 90, |i| {
                    24.0 + (i as f64 / 9.0).sin()
                }),
            ),
            line(
                "EUR sell",
                "CZK",
                Axis::Left,
                series("2026-01-01T00:00:00Z", 90, |i| {
                    24.6 + (i as f64 / 9.0).sin()
                }),
            ),
            line(
                "Inflation",
                "%",
                Axis::Right,
                series("2026-01-01T00:00:00Z", 3, |i| 2.0 + i as f64 * 0.4),
            ),
        ],
        area: false,
        ..Chart::default()
    }
}

#[test]
fn snapshots() {
    snapshot("two_axes", &draw(&two_axes()));
    let area = Chart {
        title: None,
        lines: vec![line(
            "Debt",
            "USD bn",
            Axis::Left,
            series("2020-01-01T00:00:00Z", 400, |i| {
                ((i * 7 % 300) as f64 + 1000.0) * 1e6
            }),
        )],
        area: true,
        ..Chart::default()
    };
    snapshot("area", &draw(&area));
    let empty = Chart {
        title: Some("Nothing yet".into()),
        lines: vec![line("A", "", Axis::Left, Vec::new())],
        area: false,
        ..Chart::default()
    };
    snapshot("empty", &draw(&empty));
    let single = Chart {
        title: None,
        lines: vec![line(
            "One",
            "",
            Axis::Left,
            series("2026-05-05T12:00:00Z", 1, |_| -3.5),
        )],
        area: true,
        ..Chart::default()
    };
    snapshot("single", &draw(&single));
}

#[test]
fn output_is_deterministic_and_safe() {
    let a = draw(&two_axes());
    assert_eq!(a, draw(&two_axes()));
    assert!(a.contains("EUR &amp; CZK &lt;rates&gt;"), "{a}");
    assert!(!a.contains("<rates>"));
    // The sanitizer keeps all of it (ids aside, the chart has none).
    assert_eq!(sanitize(&a).expect("sanitized"), a);
    for c in [
        Chart::default(),
        Chart {
            title: None,
            lines: vec![line("A", "", Axis::Left, Vec::new())],
            area: false,
            ..Chart::default()
        },
    ] {
        let svg = draw(&c);
        assert!(svg.contains(">No data<"), "{svg}");
        assert_eq!(sanitize(&svg).expect("sanitized"), svg);
    }
}

#[test]
fn units_and_legend() {
    let svg = draw(&two_axes());
    // Both units name their axis; each line has a legend entry.
    assert!(
        svg.contains(">CZK</text>") && svg.contains(">%</text>"),
        "{svg}"
    );
    for l in ["EUR buy (CZK)", "EUR sell (CZK)", "Inflation (%)"] {
        assert!(svg.contains(&format!(">{l}</text>")), "{l}");
    }
    assert_eq!(svg.matches("<path d=\"M").count(), 3);
    // Eight long names wrap into more than one legend row.
    let many = Chart {
        title: None,
        lines: (0..8)
            .map(|i| {
                line(
                    &format!("A rather long series name {i}"),
                    "",
                    Axis::Left,
                    series("2026-01-01T00:00:00Z", 2, |d| d as f64),
                )
            })
            .collect(),
        area: false,
        ..Chart::default()
    };
    let (_, rows) = super::super::legend::layout(&many.lines, ChartLayout::Wide.dims());
    assert!(rows > 1, "{rows}");
    assert!(draw(&many).contains(PALETTE[7]));
}

#[test]
fn numbers_are_compact() {
    assert_eq!(n(1.0), "1");
    assert_eq!(n(1.256), "1.26");
    assert_eq!(n(-0.001), "0");
    assert_eq!(n(10.10), "10.1");
}

/// The contents of `svg`'s `<text>` elements whose attributes contain `attr`.
fn texts<'a>(svg: &'a str, attr: &str) -> Vec<&'a str> {
    svg.split("<text ")
        .skip(1)
        .filter(|t| t.split('>').next().is_some_and(|a| a.contains(attr)))
        .filter_map(|t| t.split('>').nth(1)?.split('<').next())
        .collect()
}

#[test]
fn the_narrow_layout_is_legible_on_a_phone() {
    let wide = draw(&two_axes());
    let narrow = draw(&Chart {
        layout: ChartLayout::Narrow,
        ..two_axes()
    });
    snapshot("two_axes_narrow", &narrow);
    assert!(
        narrow.contains("viewBox=\"0 0 400 340\"") && narrow.contains("font-size=\"14\">"),
        "{narrow}"
    );
    assert!(narrow.contains("font-size=\"16\" font-weight=\"bold\""));
    assert_eq!(sanitize(&narrow).expect("sanitized"), narrow);
    // Fewer time ticks (4 at most, dates without the year where a day is
    // the step), no more value steps.
    let time = |svg| texts(svg, &format!("text-anchor=\"middle\" fill=\"{TEXT}\"")).len();
    let (tw, tn) = (time(&wide), time(&narrow));
    assert!(tn <= 4 && tn < tw, "{tn} / {tw}");
    let values = |svg| texts(svg, &format!("text-anchor=\"end\" fill=\"{TEXT}\"")).len();
    assert!(values(&narrow) <= values(&wide), "{narrow}");
    // A legend label too long for 400 px is cut.
    let name = "A very long series name that would not fit a phone";
    let long = Chart {
        lines: vec![line(
            name,
            "USD",
            Axis::Left,
            series("2026-01-01T00:00:00Z", 3, |i| i as f64),
        )],
        layout: ChartLayout::Narrow,
        ..Chart::default()
    };
    let svg = draw(&long);
    let legend = texts(&svg, "dy=\"4\" fill");
    assert!(
        legend
            .iter()
            .any(|l| l.ends_with('…') && l.chars().count() == 40),
        "{legend:?}"
    );
    assert!(!svg.contains(name), "{svg}");
    assert!(
        draw(&Chart {
            layout: ChartLayout::Wide,
            ..long
        })
        .contains(name)
    );
}

#[test]
fn a_tall_legend_makes_the_drawing_taller_not_the_plot_negative() {
    let many = Chart {
        title: Some("Eight".into()),
        lines: (0..8)
            .map(|i| {
                line(
                    &format!("A long enough series name {i}"),
                    "CZK",
                    Axis::Left,
                    series("2026-01-01T00:00:00Z", 3, |d| d as f64),
                )
            })
            .collect(),
        layout: ChartLayout::Narrow,
        ..Chart::default()
    };
    let svg = draw(&many);
    let height: f64 = svg
        .split("viewBox=\"0 0 400 ")
        .nth(1)
        .and_then(|r| r.split('"').next())
        .and_then(|h| h.parse().ok())
        .expect("viewBox");
    assert!(height > 340.0, "{height}");
    // The axis line sits at least 120 px under the plot's top (20 + the title's 30).
    let axis_y: f64 = svg
        .split(&format!("stroke=\"{AXIS}\"/>"))
        .next()
        .and_then(|s| s.rsplit("y1=\"").next())
        .and_then(|r| r.split('"').next())
        .and_then(|y| y.parse().ok())
        .expect("axis");
    assert!(axis_y >= 170.0, "{axis_y}");
}
