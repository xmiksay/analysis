//! `GET /api/series/snapshot` (phase 12 A): the changes against the previous
//! point and the horizons, the 52-week range, volume and gap of an OHLCV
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
        [&json!(0.0), &json!(0.0), &json!(-1.5), &Value::Null]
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
        [&json!(1.01), &json!(11.11), &json!(25.0), &json!(100.0)]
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
