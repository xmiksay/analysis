//! `GET /api/series/snapshot` (phase 12 A): the changes against a recent
//! previous point and the horizons, values rounded for reading, the 52-week range, volume and gap of an OHLCV
//! series, percentage points and the last change of a `%` series, filters.

use axum::http::StatusCode;
use chrono::{Duration, Utc};
use serde_json::{Value, json};

use crate::series::write;
use crate::{Ctx, field};

/// The date `days` before today (00:00 UTC).
fn ago(days: i64) -> String {
    (Utc::now() - Duration::days(days))
        .format("%Y-%m-%d")
        .to_string()
}

fn stamp(days: i64) -> String {
    format!("{}T00:00:00Z", ago(days))
}

fn bar(days: i64, o: f64, h: f64, l: f64, c: f64, v: f64) -> Value {
    json!({"ts": ago(days), "value": c, "open": o, "high": h, "low": l, "volume": v})
}

async fn seeded() -> Ctx {
    let c = Ctx::new("snapshot").await;
    c.topic("markets", None).await;
    c.topic("cz", Some("markets")).await;
    c.ok(
        "/api/series/stock",
        json!({"name": "Stock", "unit": "USD", "topics": ["markets"]}),
    )
    .await;
    c.ok(
        "/api/series/rate",
        json!({"name": "Rate", "unit": "%", "topics": ["cz"]}),
    )
    .await;
    c.ok("/api/series/other", json!({"name": "Other", "unit": "EUR"}))
        .await;
    write(
        &c,
        "stock",
        json!([
            {"ts": ago(2200), "value": 50.0},
            {"ts": ago(400), "value": 80.0},
            bar(40, 90.0, 91.0, 89.0, 90.0, 100.0),
            bar(20, 95.0, 96.0, 94.0, 95.0, 100.0),
            bar(10, 96.0, 100.0, 95.0, 99.0, 100.0),
            bar(2, 99.0, 101.0, 98.0, 100.0, 400.0),
        ]),
    )
    .await;
    let rate: Vec<Value> = [(800, 5.0), (300, 4.0), (100, 3.5), (50, 3.5), (5, 3.5)]
        .into_iter()
        .map(|(d, v)| json!({"ts": ago(d), "value": v}))
        .collect();
    write(&c, "rate", json!(rate)).await;
    c
}

fn slugs(v: &Value) -> Vec<String> {
    v["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|r| r["series"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[tokio::test]
async fn snapshot_sums_series_up() {
    let c = seeded().await;
    let all = c.json("/api/series/snapshot").await;
    assert_eq!(slugs(&all), ["other", "rate", "stock"]);
    assert_eq!(all["truncated"], false);
    let other = &all["rows"][0];
    assert_eq!(
        (&other["last"], &other["change_1d"], &other["min_52w"]),
        (&Value::Null, &Value::Null, &Value::Null)
    );

    let rate = &all["rows"][1];
    assert_eq!(rate["change_unit"], "pp");
    assert_eq!(rate["last"], json!({"ts": stamp(5), "value": 3.5}));
    assert_eq!(
        [
            &rate["change_1d"],
            &rate["change_1m"],
            &rate["change_1y"],
            &rate["change_5y"]
        ],
        // The previous point is 45 days old: no 1d change.
        [&Value::Null, &json!(0.0), &json!(-1.5), &Value::Null]
    );
    assert_eq!(rate["last_change"], stamp(100));
    assert_eq!(rate["min_52w"]["ts"], stamp(100));
    // 4.0 three hundred days ago is within 52 weeks.
    assert_eq!(rate["max_52w"], json!({"ts": stamp(300), "value": 4.0}));
    assert_eq!(
        (&rate["volume_ratio"], &rate["max_gap_pct"]),
        (&Value::Null, &Value::Null)
    );

    let stock = &all["rows"][2];
    assert_eq!(stock["change_unit"], "pct");
    assert_eq!(stock["last"]["volume"], 400.0);
    assert_eq!(
        [
            &stock["change_1d"],
            &stock["change_1m"],
            &stock["change_1y"],
            &stock["change_5y"]
        ],
        // The previous bar is 8 days old: no 1d change.
        [&Value::Null, &json!(11.11), &json!(25.0), &json!(100.0)]
    );
    assert_eq!(
        (&stock["min_52w"]["value"], &stock["min_52w"]["ts"]),
        (&json!(90.0), &json!(stamp(40)))
    );
    assert_eq!(stock["max_52w"]["value"], 100.0);
    assert_eq!(stock["volume_ratio"], 2.29);
    assert_eq!(
        (&stock["max_gap_pct"], &stock["max_gap_at"]),
        (&json!(5.56), &json!(stamp(20)))
    );
    assert_eq!(stock["last_change"], Value::Null);
}

#[tokio::test]
async fn snapshot_filters() {
    let c = seeded().await;
    let markets = c.json("/api/series/snapshot?topic=markets").await;
    assert_eq!(slugs(&markets), ["rate", "stock"]);
    let cz = c.json("/api/series/snapshot?topic=cz").await;
    assert_eq!(slugs(&cz), ["rate"]);
    let picked = c
        .json("/api/series/snapshot?series=stock,%20other,stock")
        .await;
    assert_eq!(slugs(&picked), ["other", "stock"]);
    let both = c
        .json("/api/series/snapshot?topic=cz&series=stock,rate")
        .await;
    assert_eq!(slugs(&both), ["rate"]);
    let res = c.get("/api/series/snapshot?topic=nope").await;
    assert_eq!(field(&res, "topic"), "unknown");
    let res = c.get("/api/series/snapshot?series=stock,nope").await;
    assert_eq!(field(&res, "series"), "unknown");
    // The route's slug is taken (`PUT` there is no series write; MCP's
    // `upsert_series` and `POST` are refused).
    let res = c
        .put("/api/series/snapshot", json!({"name": "Snapshot"}))
        .await;
    assert_eq!(res.status, StatusCode::METHOD_NOT_ALLOWED);
    let res = c
        .call(
            axum::http::Method::POST,
            "/api/series",
            Some(json!({"slug": "snapshot", "name": "Snapshot"})),
        )
        .await;
    assert_eq!(field(&res, "slug"), "reserved");
    assert_eq!(c.get("/api/series/snapshot").await.status, StatusCode::OK);
}

/// 1d counts only from a point at most 5 days before the last; values are
/// rounded to 4 decimals (an FX quote of 3 stays exact).
#[tokio::test]
async fn snapshot_rounds_and_limits_1d() {
    let c = Ctx::new("snapshot-1d").await;
    let series: [(&str, &str, Value); 4] = [
        // Friday → Monday.
        (
            "weekend",
            "CZK",
            json!([{"ts": "2026-12-17", "value": 1.0}, {"ts": "2026-12-18", "value": 25.0},
                   {"ts": "2026-12-21", "value": 25.5}]),
        ),
        // Exactly 5 days (a holiday) still counts.
        (
            "holiday",
            "CZK",
            json!([{"ts": "2026-12-19", "value": 100.0}, {"ts": "2026-12-24", "value": 101.0}]),
        ),
        // 6 days: a sparse series has no 1d change.
        (
            "sparse",
            "%",
            json!([{"ts": "2026-10-31", "value": 3.5}, {"ts": "2026-11-06", "value": 3.75}]),
        ),
        (
            "fx",
            "CZK",
            json!([{"ts": ago(30), "value": 24.0}, {"ts": ago(1), "value": 22.915}]),
        ),
    ];
    for (slug, unit, points) in series {
        c.ok(
            &format!("/api/series/{slug}"),
            json!({"name": slug, "unit": unit}),
        )
        .await;
        write(&c, slug, points).await;
    }
    c.ok("/api/series/cpi", json!({"name": "CPI", "unit": "%"}))
        .await;
    write(
        &c,
        "cpi",
        json!([
            {"ts": ago(200), "value": 1.4084507042253502},
            {"ts": ago(100), "value": 2.6919242273180544},
            {"ts": ago(31), "value": 2.3928215353938187},
        ]),
    )
    .await;
    let snap = c.json("/api/series/snapshot").await;
    let row = |slug: &str| {
        snap["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|r| r["series"] == slug)
            .cloned()
            .expect(slug)
    };
    assert_eq!(row("weekend")["change_1d"], json!(2.0));
    assert_eq!(row("holiday")["change_1d"], json!(1.0));
    assert_eq!(row("sparse")["change_1d"], Value::Null);
    let fx = row("fx");
    assert_eq!(fx["last"]["value"], json!(22.915));
    assert_eq!(fx["change_1d"], Value::Null);
    let cpi = row("cpi");
    assert_eq!(cpi["last"], json!({"ts": stamp(31), "value": 2.3928}));
    assert_eq!(
        (&cpi["min_52w"]["value"], &cpi["max_52w"]["value"]),
        (&json!(1.4085), &json!(2.6919))
    );
}

/// 1m / 1y / 5y count back from each series' last point, not from now: a
/// monthly series compares with the previous month (month-end dates with the
/// previous month's end), a stale one still shows its moves, a window before
/// the first point has no change.
#[tokio::test]
async fn snapshot_windows_count_from_the_last_point() {
    let c = Ctx::new("snapshot-windows").await;
    let series: [(&str, Value); 4] = [
        (
            "monthly",
            json!([{"ts": "2026-08-01", "value": 100.0}, {"ts": "2026-09-01", "value": 101.0},
                   {"ts": "2026-10-01", "value": 102.0}, {"ts": "2026-11-01", "value": 104.0}]),
        ),
        (
            "month-end",
            json!([{"ts": "2026-09-30", "value": 100.0}, {"ts": "2026-10-31", "value": 110.0},
                   {"ts": "2026-11-30", "value": 121.0}]),
        ),
        // Daily, but its last point is half a year old.
        (
            "stale",
            json!([{"ts": "2025-12-01", "value": 50.0}, {"ts": "2026-05-01", "value": 90.0},
                   {"ts": "2026-05-29", "value": 99.0}, {"ts": "2026-06-01", "value": 100.0}]),
        ),
        // A gap of years: every window starts from the one old point.
        (
            "gappy",
            json!([{"ts": "2020-01-15", "value": 10.0}, {"ts": "2026-03-15", "value": 20.0}]),
        ),
    ];
    for (slug, points) in series {
        c.ok(
            &format!("/api/series/{slug}"),
            json!({"name": slug, "unit": "USD"}),
        )
        .await;
        write(&c, slug, points).await;
    }
    let snap = c.json("/api/series/snapshot").await;
    let changes = |slug: &str| {
        let r = snap["rows"]
            .as_array()
            .expect("rows")
            .iter()
            .find(|r| r["series"] == slug)
            .cloned()
            .expect(slug);
        [
            r["change_1m"].clone(),
            r["change_1y"].clone(),
            r["change_5y"].clone(),
        ]
    };
    let none = Value::Null;
    assert_eq!(
        changes("monthly"),
        [json!(1.96), none.clone(), none.clone()]
    );
    assert_eq!(
        changes("month-end"),
        [json!(10.0), none.clone(), none.clone()]
    );
    // 1m against 2026-05-01; no point a year before 2026-06-01.
    assert_eq!(changes("stale"), [json!(11.11), none.clone(), none.clone()]);
    assert_eq!(changes("gappy"), [json!(100.0), json!(100.0), json!(100.0)]);
}
