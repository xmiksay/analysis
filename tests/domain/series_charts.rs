//! Chart styles (phase 12 B) through `POST /api/render`: candles (raw and
//! bucketed), bars, steps, rebase (and its refusals), the sources' credits.

use axum::http::Method;
use serde_json::{Value, json};

use crate::Ctx;
use crate::series::write;

fn bar(ts: &str, o: f64, h: f64, l: f64, c: f64, v: f64) -> Value {
    json!({"ts": ts, "value": c, "open": o, "high": h, "low": l, "volume": v})
}

/// `nvda` (Tiingo): five OHLCV days over two weeks, one falling, and a
/// scalar point; `rate` (ARAD, credited with a link) and `flat` (no
/// connector, starting at 0).
async fn seeded(slug: &str) -> Ctx {
    let c = Ctx::new(slug).await;
    let tiingo = json!({"kind": "tiingo", "params": {"symbol": "NVDA"}});
    c.ok(
        "/api/series/nvda",
        json!({"name": "NVDA", "unit": "USD", "connector": tiingo}),
    )
    .await;
    let arad = json!({"kind": "arad", "params": {"indicator": "SRUMSPCZK"}});
    c.ok(
        "/api/series/rate",
        json!({"name": "Rate", "unit": "%", "connector": arad}),
    )
    .await;
    c.ok("/api/series/flat", json!({"name": "Flat"})).await;
    write(
        &c,
        "nvda",
        json!([
            bar("2026-01-05", 100.0, 105.0, 99.0, 104.0, 1000.0),
            bar("2026-01-06", 110.0, 112.0, 108.0, 111.0, 2000.0),
            bar("2026-01-07", 111.0, 113.0, 110.0, 112.0, 1500.0),
            {"ts": "2026-01-08", "value": 112.0},
            bar("2026-01-09", 106.4, 107.0, 100.0, 101.0, 500.0),
            bar("2026-01-12", 97.97, 99.0, 97.0, 98.0, 700.0),
        ]),
    )
    .await;
    let rate = json!([{"ts": "2026-01-05", "value": 4.0}, {"ts": "2026-01-09", "value": 3.5}]);
    write(&c, "rate", rate).await;
    let flat = json!([{"ts": "2026-01-05", "value": 0.0}, {"ts": "2026-01-09", "value": 1.0}]);
    write(&c, "flat", flat).await;
    c
}

/// The block's SVG and whether it is an error box.
async fn render(c: &Ctx, source: &str) -> (String, bool) {
    let res = crate::common::request::req(Method::POST, &c.f.host(), "/api/render")
        .session(&c.f.viewer.session)
        .json(json!({"kind": "chart", "source": source}))
        .send(&c.app)
        .await;
    let error = res.header("x-render-status") == "error";
    (res.text(), error)
}

const HOLLOW: &str = "fill=\"none\" stroke=\"#16a34a\"/>";
const FILLED: &str = "fill=\"#dc2626\" stroke=\"#dc2626\"/>";

#[tokio::test]
async fn candles_bars_and_credits() {
    let c = seeded("chart-candles").await;
    let (svg, error) = render(
        &c,
        "series: nvda\nstyle: candle\nbars: nvda.volume\nbucket: none",
    )
    .await;
    assert!(!error, "{svg}");
    // Four rising days (hollow) and 01-09 falling (filled), plus the legend's pair;
    // the scalar day draws no candle; five volume bars and the legend's swatch.
    assert_eq!(svg.matches(HOLLOW).count(), 5, "{svg}");
    assert_eq!(svg.matches(FILLED).count(), 2, "{svg}");
    assert_eq!(svg.matches("fill-opacity=\"0.5\"/>").count(), 6, "{svg}");
    assert!(svg.contains(">NVDA volume</text>"), "{svg}");
    assert!(svg.contains(">Source: Tiingo</text>"), "{svg}");
    assert!(!svg.contains("<a "), "{svg}");
    // Weekly buckets: each week one candle of its first open and last close (both rising).
    let (week, error) = render(&c, "series: nvda\nstyle: candle\nbucket: week").await;
    assert!(!error, "{week}");
    assert_eq!(week.matches(HOLLOW).count(), 3, "{week}");
    assert_eq!(week.matches(FILLED).count(), 1, "{week}");
}

#[tokio::test]
async fn steps_rebase_and_their_limits() {
    let c = seeded("chart-rebase").await;
    let (svg, error) = render(&c, "series: nvda, rate\nrebase: true").await;
    assert!(!error, "{svg}");
    assert!(
        svg.contains(">NVDA (% change)</text>") && svg.contains(">Rate (% change)</text>"),
        "{svg}"
    );
    // Credits in series order, ARAD as a link.
    let tiingo = svg.find(">Source: Tiingo<").expect("tiingo");
    let arad = svg
        .find("<a href=\"https://www.cnb.cz/arad/\">")
        .expect("arad link");
    assert!(tiingo < arad, "{svg}");
    let (step, error) = render(&c, "series: rate\nstyle: step\narea: true").await;
    assert!(!error, "{step}");
    assert_eq!(step.matches("<path d=\"M").count(), 2, "{step}");
    // A series without a connector adds no credit.
    let (flat, _) = render(&c, "series: flat").await;
    assert!(
        !flat.contains("Source") && !flat.contains("Zdroj"),
        "{flat}"
    );
    let refused = [
        (
            "series: nvda, flat\nrebase: true",
            "`flat` is 0 at the rebase date 2026-01-05",
        ),
        (
            "series: nvda\nstyle: candle\nrebase: true",
            "`rebase` does not go with",
        ),
        ("series: nvda.volume\nstyle: candle", "name it by its slug"),
        (
            "series: nvda\nbars: nvda.volume, nvda.gap_pct",
            "at most 2 units",
        ),
        ("series: nvda\nbars: nvda", "in both `series` and `bars`"),
        ("series: nvda\nstyle: area", "invalid style"),
    ];
    for (source, msg) in refused {
        let (svg, error) = render(&c, source).await;
        assert!(error && svg.contains(msg), "{source}: {svg}");
    }
}

/// The start of each line's path (`M x y`).
fn starts(svg: &str) -> Vec<&str> {
    svg.split("<path d=\"M")
        .skip(1)
        .filter_map(|p| p.split('L').next())
        .collect()
}

/// The right axis' tick labels sit at x = 742.
const RIGHT_AXIS: &str = "<text x=\"742\"";

#[tokio::test]
async fn axes_buckets_and_limits() {
    let c = seeded("chart-axes").await;
    // Weekly volume bars are the weeks' sums (5000, 700), not their means.
    let (svg, error) = render(&c, "series: nvda\nbars: nvda.volume\nbucket: week").await;
    assert!(!error && svg.contains(">5000</text>"), "{svg}");
    // A rebased line never shares the axis of a level in %.
    let (svg, error) = render(&c, "series: nvda\nrebase: true\nbars: nvda.gap_pct").await;
    assert!(!error && svg.contains(RIGHT_AXIS), "{svg}");
    assert!(svg.contains(">NVDA gap_pct (%)</text>"), "{svg}");
    // One base date: `late` starts on 01-07, so both lines start there at 0 %.
    c.ok("/api/series/late", json!({"name": "Late"})).await;
    let late = json!([{"ts": "2026-01-07", "value": 8.0}, {"ts": "2026-01-12", "value": 10.0}]);
    write(&c, "late", late).await;
    let (svg, error) = render(&c, "series: nvda, late\nrebase: true").await;
    assert!(!error, "{svg}");
    let s = starts(&svg);
    assert!(s.len() == 2 && s[0] == s[1], "{s:?}");
    // A unit-less price and its volume: two axes, the volume on the right.
    c.ok("/api/series/idx", json!({"name": "Index"})).await;
    let t0 = chrono::DateTime::parse_from_rfc3339("2020-01-01T00:00:00Z").expect("t0");
    let idx: Vec<Value> = (0..300)
        .map(|i| {
            let day = t0 + chrono::Duration::days(i);
            let o = 100.0 + i as f64;
            bar(&day.to_rfc3339(), o, o + 2.0, o - 1.0, o + 1.0, 10.0)
        })
        .collect();
    write(&c, "idx", Value::Array(idx)).await;
    let (svg, error) = render(
        &c,
        "series: idx\nstyle: candle\nbars: idx.volume\nbucket: none",
    )
    .await;
    assert!(!error && svg.contains(RIGHT_AXIS), "{svg}");
    // Candles stop at 250 (the latest) even unbucketed: 250 + the legend's.
    assert_eq!(svg.matches(HOLLOW).count(), 251, "candles");
    let (svg, error) = render(&c, "series: idx, nvda\nbars: idx.volume").await;
    assert!(error && svg.contains("found none, USD, volume"), "{svg}");
    // `style: candle` on a series without OHLC: an error box; without points: no data.
    let (svg, error) = render(&c, "series: rate\nstyle: candle").await;
    assert!(
        error && svg.contains("`rate` has no OHLC data in the period"),
        "{svg}"
    );
    c.ok("/api/series/empty", json!({"name": "Empty"})).await;
    let (svg, error) = render(&c, "series: empty\nstyle: candle").await;
    assert!(!error && svg.contains(">No data<"), "{svg}");
}
