//! OHLCV points (phase 12 A): the write and its validation, reads by field,
//! bucketed candles, gaps (`gap_pct`, `gap_max`, `gaps`), chart field paths.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::series::{times, values, write};
use crate::{Ctx, field};

fn bar(ts: &str, o: f64, h: f64, l: f64, c: f64, v: f64) -> Value {
    json!({"ts": ts, "value": c, "open": o, "high": h, "low": l, "volume": v})
}

/// Mon 2026-01-05 … Mon 01-12; gaps: 01-06 +5.769 %, 01-07 0, 01-09 −5,
/// 01-12 −3; 01-08 a scalar point (no gap, no volume).
async fn seeded(slug: &str) -> Ctx {
    let c = Ctx::new(slug).await;
    c.ok("/api/series/nvda", json!({"name": "NVDA", "unit": "USD"}))
        .await;
    let w = write(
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
    assert_eq!(w["created"], 6);
    c
}

fn approx(v: &Value, want: f64) {
    let got = v.as_f64().unwrap_or_else(|| panic!("not a number: {v}"));
    assert!((got - want).abs() < 1e-6, "{got} != {want}");
}

#[tokio::test]
async fn ohlcv_points_are_written_whole_and_validated() {
    let c = seeded("ohlcv-write").await;
    let p = c.json("/api/series/nvda/points?to=2026-01-08").await;
    assert_eq!(p["field"], "close");
    assert_eq!(
        p["points"][0],
        json!({"ts": "2026-01-05T00:00:00Z", "value": 104.0, "open": 100.0, "high": 105.0,
               "low": 99.0, "close": 104.0, "volume": 1000.0})
    );
    assert_eq!(
        p["points"][3],
        json!({"ts": "2026-01-08T00:00:00Z", "value": 112.0})
    );
    // A rewrite is whole: what it omits is gone.
    write(&c, "nvda", json!([{"ts": "2026-01-05", "value": 103.0}])).await;
    let p = c.json("/api/series/nvda/points?to=2026-01-05").await;
    assert_eq!(
        p["points"][0],
        json!({"ts": "2026-01-05T00:00:00Z", "value": 103.0})
    );
    write(
        &c,
        "nvda",
        json!([{"ts": "2026-01-05", "value": 103.0, "volume": 0.0}]),
    )
    .await;
    let p = c.json("/api/series/nvda/points?to=2026-01-05").await;
    assert_eq!(p["points"][0]["volume"], 0.0);

    let post = |points: Value| {
        c.call(
            Method::POST,
            "/api/series/nvda/points",
            Some(json!({ "points": points })),
        )
    };
    let ok = json!({"ts": "2026-02-01", "value": 1.0});
    for (bad, name, reason) in [
        (
            json!({"ts": "2026-02-02", "value": 10.0, "open": 9.0, "low": 8.0}),
            "points[1].high",
            "required",
        ),
        (
            bar("2026-02-02", 9.0, 12.0, 9.5, 11.0, 1.0),
            "points[1].low",
            "invalid",
        ),
        (
            bar("2026-02-02", 9.0, 10.5, 8.0, 11.0, 1.0),
            "points[1].high",
            "invalid",
        ),
        (
            bar("2026-02-02", 9.0, 12.0, 8.0, 11.0, -1.0),
            "points[1].volume",
            "out_of_range",
        ),
        (
            bar("2026-02-02", 9.0, 2e300, 8.0, 11.0, 1.0),
            "points[1].high",
            "out_of_range",
        ),
    ] {
        let res = post(json!([ok, bad])).await;
        assert_eq!(field(&res, name), reason, "{bad}");
    }
    // Nothing of a refused write is stored.
    let s = c.json("/api/series/nvda").await;
    assert_eq!(s["point_count"], 6);
    assert_eq!(s["last"]["open"], 97.97);
}

#[tokio::test]
async fn fields_and_candles() {
    let c = seeded("ohlcv-reads").await;
    let v = c.json("/api/series/nvda/points?field=volume").await;
    assert_eq!((&v["field"], &v["unit"]), (&json!("volume"), &json!("")));
    assert_eq!(values(&v), [1000.0, 2000.0, 1500.0, 500.0, 700.0]);
    let o = c.json("/api/series/nvda/points?field=open&limit=1").await;
    assert_eq!((values(&o), &o["truncated"]), (vec![97.97], &json!(true)));
    let res = c.get("/api/series/nvda/points?field=nope").await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.text());

    // A week's candle whatever `fn`: first open, max high, min low, last close, summed volume.
    let w = c.json("/api/series/nvda/points?bucket=week&fn=avg").await;
    assert_eq!(times(&w), ["2026-01-05T00:00:00Z", "2026-01-12T00:00:00Z"]);
    assert_eq!(
        w["points"][0],
        json!({"ts": "2026-01-05T00:00:00Z", "value": 108.0, "open": 100.0, "high": 113.0,
               "low": 99.0, "close": 101.0, "volume": 5000.0})
    );
    let wv = c
        .json("/api/series/nvda/points?bucket=week&fn=max&field=volume")
        .await;
    assert_eq!(values(&wv), [2000.0, 700.0]);

    // One number of a field.
    let q = c.json("/api/series/nvda/query?fn=max&field=open").await;
    assert_eq!(
        (&q["field"], &q["value"], &q["at"]["ts"]),
        (
            &json!("open"),
            &json!(111.0),
            &json!("2026-01-07T00:00:00Z")
        )
    );
    assert_eq!(q["count"], 5);
    assert!(q.get("gaps").is_none(), "{q}");
}

#[tokio::test]
async fn gaps_are_derived() {
    let c = seeded("ohlcv-gaps").await;
    // The period's first point has its previous one from before the period.
    let g = c
        .json("/api/series/nvda/points?field=gap_pct&from=2026-01-06")
        .await;
    assert_eq!(g["unit"], "%");
    assert_eq!(
        times(&g),
        [
            "2026-01-06T00:00:00Z",
            "2026-01-07T00:00:00Z",
            "2026-01-09T00:00:00Z",
            "2026-01-12T00:00:00Z"
        ]
    );
    let want = [600.0 / 104.0, 0.0, -5.0, -3.0];
    for (p, w) in g["points"].as_array().expect("points").iter().zip(want) {
        approx(&p["value"], w);
    }

    let m = c.json("/api/series/nvda/query?fn=gap_max").await;
    assert_eq!(m["field"], "gap_pct");
    approx(&m["value"], 600.0 / 104.0);
    assert_eq!(m["at"]["ts"], "2026-01-06T00:00:00Z");
    let gap = &m["gaps"][0];
    assert_eq!(
        (&gap["prev"], &gap["point"]["open"], &gap["point"]["value"]),
        (
            &json!({"ts": "2026-01-05T00:00:00Z", "value": 104.0}),
            &json!(110.0),
            &json!(111.0)
        )
    );
    let late = c
        .json("/api/series/nvda/query?fn=gap_max&from=2026-01-08")
        .await;
    approx(&late["value"], -5.0);

    let all = c.json("/api/series/nvda/query?fn=gaps").await;
    assert_eq!(
        (&all["value"], &all["threshold"]),
        (&json!(3.0), &json!(2.0))
    );
    let at: Vec<&str> = all["gaps"]
        .as_array()
        .expect("gaps")
        .iter()
        .map(|g| g["ts"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(
        at,
        [
            "2026-01-12T00:00:00Z",
            "2026-01-09T00:00:00Z",
            "2026-01-06T00:00:00Z"
        ]
    );
    let big = c.json("/api/series/nvda/query?fn=gaps&threshold=5").await;
    assert_eq!(big["value"], 2.0);
    let none = c.json("/api/series/nvda/query?fn=gaps&to=2026-01-05").await;
    assert_eq!((&none["value"], &none["gaps"]), (&json!(0.0), &json!([])));
    for (path, name, reason) in [
        ("fn=gaps&threshold=1001", "threshold", "out_of_range"),
        ("fn=gaps&threshold=-1", "threshold", "out_of_range"),
        ("fn=gap_max&field=volume", "field", "invalid"),
    ] {
        let res = c.get(&format!("/api/series/nvda/query?{path}")).await;
        assert_eq!(field(&res, name), reason, "{path}");
    }
}

#[tokio::test]
async fn gaps_never_overflow() {
    let c = Ctx::new("ohlcv-extreme").await;
    c.ok("/api/series/x", json!({"name": "X"})).await;
    write(
        &c,
        "x",
        json!([
            {"ts": "2026-01-01", "value": 0.0},
            bar("2026-01-02", 1.0, 1.0, 1e-300, 1e-300, 1.0),
            bar("2026-01-03", 1e300, 1e300, 1e300, 1e300, 1e300),
            bar("2026-01-04", 1e300, 1e300, 1e300, 1e300, 1e300),
            bar("2026-01-05", 1e-300, 1e300, 1e-300, 1e300, 0.0),
        ]),
    )
    .await;
    // From 0: none; 1e-300 → 1e300: beyond f64 (null), still the largest;
    // 1e300 → 1e-300: −100 %.
    let g = c.json("/api/series/x/points?field=gap_pct").await;
    assert_eq!(times(&g), ["2026-01-04T00:00:00Z", "2026-01-05T00:00:00Z"]);
    approx(&g["points"][1]["value"], -100.0);
    let m = c.json("/api/series/x/query?fn=gap_max").await;
    assert_eq!(m["gaps"][0]["ts"], "2026-01-03T00:00:00Z");
    assert_eq!(m["gaps"][0]["gap_pct"], Value::Null);
    let all = c.json("/api/series/x/query?fn=gaps&threshold=0").await;
    assert_eq!(all["value"], 3.0);
}

#[tokio::test]
async fn charts_draw_field_paths() {
    let c = seeded("ohlcv-chart").await;
    let res = crate::common::request::req(Method::POST, &c.f.host(), "/api/render")
        .session(&c.f.viewer.session)
        .json(json!({"kind": "chart", "source": "series: nvda, nvda.volume\nbucket: none"}))
        .send(&c.app)
        .await;
    assert_eq!(res.header("x-render-status"), "ok", "{}", res.text());
    let svg = res.text();
    assert!(svg.contains("NVDA (USD)"), "{svg}");
    assert!(svg.contains("NVDA volume"), "{svg}");
    assert_eq!(svg.matches("<path d=\"M").count(), 2);
}
