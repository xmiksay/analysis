//! Snapshots of the chart styles (phase 12 B: steps, candles, bars, rebased
//! lines, credits) and their rules; helpers from `svg_tests.rs`.

use chrono::Duration;

use super::tests::{at, line, series, snapshot};
use super::*;
use crate::render::sanitize::sanitize;

fn marked(mark: Mark, l: Line) -> Line {
    Line { mark, ..l }
}

/// `days` OHLCV points from `start`, `step` days apart: rising, falling and
/// flat bodies; every seventh point a plain close (no candle).
fn candles(start: &str, days: i64, step: i64) -> Vec<Point> {
    (0..days)
        .map(|i| {
            let ts = at(start) + Duration::days(i * step);
            let open = 100.0 + (i as f64 / 3.0).sin() * 5.0;
            let close = open + (i % 5) as f64 - 2.0;
            if i % 7 == 6 {
                return Point::new(ts, close);
            }
            Point {
                ts,
                value: close,
                open: Some(open),
                high: Some(open.max(close) + 1.5),
                low: Some(open.min(close) - 1.2),
                close: Some(close),
                volume: Some(1000.0 + (i * 137 % 500) as f64),
            }
        })
        .collect()
}

fn volume(points: &[Point]) -> Vec<Point> {
    points
        .iter()
        .filter_map(|p| Some(Point::new(p.ts, p.volume?)))
        .collect()
}

fn credit(text: &str, url: Option<&str>) -> Attribution {
    Attribution {
        text: text.into(),
        url: url.map(str::to_string),
    }
}

fn charts() -> Vec<(&'static str, Chart)> {
    let rate = |name: &str, f: fn(i64) -> f64| {
        let pts = series("2025-01-01T00:00:00Z", 12, f);
        // Monthly-ish decisions: every 30 days.
        let pts = pts
            .into_iter()
            .enumerate()
            .map(|(i, p)| Point::new(p.ts + Duration::days(29 * i as i64), p.value))
            .collect();
        marked(Mark::Step, line(name, "%", Axis::Left, pts))
    };
    let steps = Chart {
        title: Some("Policy rates".into()),
        lines: vec![
            rate("Repo", |i| {
                if i < 4 {
                    4.0
                } else {
                    3.75 - 0.25 * (i / 4) as f64
                }
            }),
            rate("Deposit", |i| if i < 6 { 3.0 } else { 2.5 }),
        ],
        ..Chart::default()
    };
    let step_area = Chart {
        area: true,
        lines: vec![steps.lines[0].clone()],
        ..Chart::default()
    };
    let daily = candles("2026-03-02T00:00:00Z", 40, 1);
    let candle = Chart {
        title: Some("NVDA".into()),
        lines: vec![
            marked(Mark::Candle, line("NVDA", "USD", Axis::Left, daily.clone())),
            line(
                "SMA",
                "USD",
                Axis::Left,
                series("2026-03-02T00:00:00Z", 40, |i| {
                    100.0 + (i as f64 / 6.0).sin()
                }),
            ),
            marked(
                Mark::Bar,
                line("NVDA volume", "", Axis::Right, volume(&daily)),
            ),
        ],
        attribution: vec![credit("Source: Tiingo", None)],
        ..Chart::default()
    };
    let weekly = Chart {
        lines: vec![marked(
            Mark::Candle,
            line(
                "NVDA",
                "USD",
                Axis::Left,
                candles("2024-01-01T00:00:00Z", 60, 7),
            ),
        )],
        ..Chart::default()
    };
    // `b` starts 10 days later: both rebased from its first day.
    let (pa, pb) = (
        crate::domain::series::FieldPath::parse("a").expect("a"),
        crate::domain::series::FieldPath::parse("b").expect("b"),
    );
    let mut both = vec![
        (
            &pa,
            series("2026-01-01T00:00:00Z", 60, |i| 50.0 + i as f64 * 0.4),
        ),
        (
            &pb,
            series("2026-01-11T00:00:00Z", 50, |i| 200.0 - i as f64),
        ),
    ];
    super::super::rebase::rebase(&mut both).expect("rebased");
    let [(_, a), (_, b)] = [both.remove(0), both.remove(0)];
    let rebased = Chart {
        lines: vec![
            line("A", "% change", Axis::Left, a),
            line("B", "% change", Axis::Left, b),
        ],
        attribution: vec![
            credit("Source: Twelve Data", None),
            credit("Zdroj: ČNB ARAD", Some("https://www.cnb.cz/arad/")),
        ],
        ..Chart::default()
    };
    let gaps = Chart {
        lines: vec![
            line(
                "NVDA",
                "USD",
                Axis::Left,
                series("2026-02-02T00:00:00Z", 20, |i| 120.0 + i as f64),
            ),
            marked(
                Mark::Bar,
                line(
                    "NVDA gap_pct",
                    "%",
                    Axis::Right,
                    series("2026-02-02T00:00:00Z", 20, |i| {
                        ((i * 5 % 9) as f64 - 4.0) * 0.6
                    }),
                ),
            ),
        ],
        ..Chart::default()
    };
    vec![
        ("step", steps),
        ("step_area", step_area),
        ("candle", candle),
        ("candle_weekly", weekly),
        ("rebase", rebased),
        ("bars_signed", gaps),
    ]
}

#[test]
fn style_snapshots_survive_the_sanitizer() {
    for (name, chart) in charts() {
        let svg = draw(&chart);
        snapshot(name, &svg);
        assert_eq!(svg, draw(&chart), "{name}: deterministic");
        assert_eq!(sanitize(&svg).expect("sanitized"), svg, "{name}");
    }
}

#[test]
fn candles_tell_up_from_down_without_color() {
    let svg = draw(&charts().swap_remove(2).1);
    // Rising (and flat) bodies are hollow, falling ones filled.
    assert!(svg.contains("fill=\"none\" stroke=\"#16a34a\"/>"), "{svg}");
    assert!(
        svg.contains("fill=\"#dc2626\" stroke=\"#dc2626\"/>"),
        "{svg}"
    );
    // 40 days, every seventh without OHLC (no candle, no volume): 35 bodies.
    let bodies = svg.matches("<rect").count();
    assert_eq!(
        bodies,
        35 + 2 + 35 + 1,
        "candles, legend, volume bars, legend"
    );
    // Lines in a candle chart skip green and red.
    assert!(svg.contains(&format!("stroke=\"{}\" stroke-width=\"2\"", PALETTE[0])));
    let colors = colors(&charts().swap_remove(2).1.lines);
    assert_eq!(colors, [UP, PALETTE[0], PALETTE[3]]);
}

#[test]
fn signed_bars_go_both_ways() {
    let svg = draw(&charts().swap_remove(5).1);
    let bars: Vec<&str> = svg
        .split("<rect ")
        .skip(1)
        .filter(|r| r.contains("fill-opacity=\"0.5\"/>"))
        .collect();
    assert_eq!(bars.len(), 21, "20 bars and the legend's");
    // A baseline at 0 on the right axis.
    assert!(svg.contains(&format!("stroke=\"{AXIS}\"/>")), "{svg}");
}

#[test]
fn credits_link_only_http() {
    let mut chart = charts().swap_remove(4).1;
    let svg = draw(&chart);
    assert!(svg.contains(">Source: Twelve Data</text>"), "{svg}");
    assert!(
        svg.contains("<a href=\"https://www.cnb.cz/arad/\"><text"),
        "{svg}"
    );
    chart.attribution = vec![credit("Bad", Some("javascript:alert(1)"))];
    let svg = draw(&chart);
    assert!(!svg.contains("<a ") && svg.contains(">Bad</text>"), "{svg}");
    chart.attribution.clear();
    assert!(!draw(&chart).contains("Bad"));
}

#[test]
fn one_close_pair_keeps_the_bars_wide() {
    let mut pts = series("2026-01-01T00:00:00Z", 10, |i| i as f64 + 1.0);
    // Two points an hour apart among daily ones.
    pts.insert(1, Point::new(at("2026-01-01T01:00:00Z"), 1.5));
    let bars = vec![marked(Mark::Bar, line("V", "", Axis::Left, pts))];
    assert_eq!(slot_ms(&bars), Some(86_400_000));
    let svg = draw(&Chart {
        lines: bars,
        ..Chart::default()
    });
    assert!(!svg.contains("width=\"1\" height"), "{svg}");
}
