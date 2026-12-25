//! Phase 12 C: `pinned` series, the snapshot's `pinned` / `spark` filters and
//! row topics, its per-process cache, 200 rows with the total matched; phase
//! 13: a series' `polarity` (a merge field, in the snapshot rows).

use axum::http::{Method, StatusCode};
use chrono::{Datelike, Duration, Utc};
use serde_json::{Value, json};

use crate::series::write;
use crate::{Ctx, field};

/// A date `days` after the Monday of three weeks ago (00:00 UTC).
fn from_monday(days: i64) -> String {
    let today = Utc::now().date_naive();
    let monday = today - Duration::days(i64::from(today.weekday().num_days_from_monday()) + 21);
    (monday + Duration::days(days))
        .format("%Y-%m-%d")
        .to_string()
}

fn slugs(v: &Value) -> Vec<&str> {
    v["rows"]
        .as_array()
        .expect("rows")
        .iter()
        .map(|r| r["series"].as_str().unwrap_or_default())
        .collect()
}

#[tokio::test]
async fn pinned_is_a_merge_field_and_a_snapshot_filter() {
    let c = Ctx::new("markets").await;
    c.topic("trhy", None).await;
    let s = c
        .ok(
            "/api/series/a",
            json!({"name": "A", "pinned": true, "topics": ["trhy"]}),
        )
        .await;
    assert_eq!(s["pinned"], true);
    c.ok("/api/series/b", json!({"name": "B", "topics": ["trhy"]}))
        .await;
    c.ok("/api/series/c", json!({"name": "C", "pinned": true}))
        .await;
    assert_eq!(
        c.ok("/api/series/a", json!({"unit": "%"})).await["pinned"],
        true
    );
    let list = c.json("/api/series").await;
    let pins: Vec<&Value> = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| &i["pinned"])
        .collect();
    assert_eq!(pins, [&json!(true), &json!(false), &json!(true)]);

    let pinned = c.json("/api/series/snapshot?pinned=true").await;
    assert_eq!(slugs(&pinned), ["a", "c"]);
    let both = c.json("/api/series/snapshot?pinned=true&topic=trhy").await;
    assert_eq!(slugs(&both), ["a"]);
    assert_eq!(both["rows"][0]["pinned"], true);
    assert_eq!(
        both["rows"][0]["topics"],
        json!([{"slug": "trhy", "title": "TRHY"}])
    );
    // No `spark` unless asked for.
    assert!(both["rows"][0].get("spark").is_none());

    assert_eq!(
        c.ok("/api/series/a", json!({"pinned": null})).await["pinned"],
        false
    );
    let pinned = c.json("/api/series/snapshot?pinned=true").await;
    assert_eq!(slugs(&pinned), ["c"]);
}

#[tokio::test]
async fn polarity_is_a_merge_field_defaulting_to_neutral() {
    let c = Ctx::new("markets").await;
    let s = c.ok("/api/series/rate", json!({"name": "Rate"})).await;
    assert_eq!(s["polarity"], "neutral");
    let res = c
        .call(
            Method::POST,
            "/api/series",
            Some(json!({"slug": "gdp", "name": "GDP", "polarity": "up_good"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    assert_eq!(res.json()["polarity"], "up_good");
    let s = c
        .ok("/api/series/rate", json!({"polarity": "up_bad"}))
        .await;
    assert_eq!(s["polarity"], "up_bad");
    // Omitted: kept.
    assert_eq!(
        c.ok("/api/series/rate", json!({"unit": "%"})).await["polarity"],
        "up_bad"
    );
    assert_eq!(c.json("/api/series/rate").await["polarity"], "up_bad");
    let list = c.json("/api/series").await;
    let items: Vec<&Value> = list["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| &i["polarity"])
        .collect();
    assert_eq!(items, [&json!("up_good"), &json!("up_bad")]);
    let snap = c.json("/api/series/snapshot").await;
    assert_eq!(slugs(&snap), ["gdp", "rate"]);
    assert_eq!(
        (&snap["rows"][0]["polarity"], &snap["rows"][1]["polarity"]),
        (&json!("up_good"), &json!("up_bad"))
    );
    // `null`: back to neutral; the cached snapshot is dropped by the write.
    assert_eq!(
        c.ok("/api/series/rate", json!({"polarity": null})).await["polarity"],
        "neutral"
    );
    let snap = c.json("/api/series/snapshot").await;
    assert_eq!(snap["rows"][1]["polarity"], "neutral");
    // An unknown value is a malformed body, like every typed enum (docs/api.md).
    let res = c.put("/api/series/rate", json!({"polarity": "up"})).await;
    assert_eq!(res.json()["code"], "bad_request");
    assert_eq!(res.status, StatusCode::BAD_REQUEST, "{}", res.text());
    assert_eq!(c.json("/api/series/rate").await["polarity"], "neutral");
}

#[tokio::test]
async fn spark_is_the_last_close_of_each_week() {
    let c = Ctx::new("markets").await;
    c.ok("/api/series/s", json!({"name": "S"})).await;
    c.ok("/api/series/empty", json!({"name": "Empty"})).await;
    write(
        &c,
        "s",
        json!([
            {"ts": (Utc::now() - Duration::days(400)).format("%Y-%m-%d").to_string(), "value": 9.0},
            {"ts": from_monday(1), "value": 1.0},
            {"ts": from_monday(3), "value": 2.0},
            {"ts": from_monday(8), "value": 3.0},
            {"ts": from_monday(15), "value": 4.0, "open": 4.0, "high": 5.0, "low": 3.0},
        ]),
    )
    .await;
    let snap = c.json("/api/series/snapshot?spark=true").await;
    assert_eq!(slugs(&snap), ["empty", "s"]);
    assert_eq!(snap["rows"][0]["spark"], json!([]));
    assert_eq!(snap["rows"][1]["spark"], json!([2.0, 3.0, 4.0]));
}

#[tokio::test]
async fn snapshots_are_cached_until_a_write() {
    let c = Ctx::new("markets").await;
    c.ok("/api/series/s", json!({"name": "S"})).await;
    write(&c, "s", json!([{"ts": from_monday(1), "value": 1.0}])).await;
    let first = c.json("/api/series/snapshot?series=s").await;
    assert_eq!(first["rows"][0]["last"]["value"], 1.0);
    // A point written past the routes (no invalidation): the cached answer stays.
    analysis::domain::series::service::points::write(
        &c.db.conn,
        c.f.space.id,
        "s",
        &serde_json::from_value(json!({"points": [{"ts": from_monday(2), "value": 2.0}]}))
            .expect("points"),
    )
    .await
    .expect("write");
    let again = c.json("/api/series/snapshot?series=%20s").await;
    assert_eq!(again, first);
    // Another query is read anew.
    let other = c.json("/api/series/snapshot?series=s&spark=true").await;
    assert_eq!(other["rows"][0]["last"]["value"], 2.0);
    // A write through the API drops the space's snapshots.
    write(&c, "s", json!([{"ts": from_monday(3), "value": 3.0}])).await;
    let fresh = c.json("/api/series/snapshot?series=s").await;
    assert_eq!(fresh["rows"][0]["last"]["value"], 3.0);
    // A failed read is not kept.
    let res = c.get("/api/series/snapshot?topic=nope").await;
    assert_eq!(field(&res, "topic"), "unknown");
    c.topic("nope", None).await;
    assert_eq!(
        c.get("/api/series/snapshot?topic=nope").await.status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn overview_is_an_ordinary_slug_and_200_rows_show_with_the_total() {
    use sea_orm::ConnectionTrait;
    let c = Ctx::new("markets").await;
    // The SPA's page is `/markets`: only the API path `snapshot` is reserved.
    let res = c
        .call(
            Method::POST,
            "/api/series",
            Some(json!({"slug": "overview", "name": "Overview"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    c.db.conn
        .execute_unprepared(&format!(
            "INSERT INTO series (id, space_id, slug, name, point_count) \
             SELECT gen_random_uuid(), '{}', 's' || lpad(i::text, 3, '0'), 'S', 0 \
             FROM generate_series(1, 210) AS i",
            c.f.space.id
        ))
        .await
        .expect("210 series");
    let all = c.json("/api/series/snapshot").await;
    assert_eq!(all["rows"].as_array().map(Vec::len), Some(200));
    assert_eq!(
        (&all["total"], &all["truncated"]),
        (&json!(211), &json!(true))
    );
    assert_eq!(all["rows"][0]["series"], "overview");
    let few = c.json("/api/series/snapshot?series=s001,s002").await;
    assert_eq!(
        (&few["total"], &few["truncated"]),
        (&json!(2), &json!(false))
    );
}
