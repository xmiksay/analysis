//! Time series reads (phase 10): day / week / month buckets with every
//! `fn`, `limit`, queries with the points they rest on; concurrent point
//! writes keeping `point_count` exact.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::series::{times, values, write};
use crate::{Ctx, field};

async fn seeded(slug: &str) -> Ctx {
    let c = Ctx::new(slug).await;
    c.ok("/api/series/r", json!({"name": "Rate", "unit": "CZK"}))
        .await;
    // Jan 1–31 2026: day d has value d at 00:00 and d + 0.5 at 12:00.
    let pts: Vec<Value> = (1..=31)
        .flat_map(|d| {
            [
                json!({"ts": format!("2026-01-{d:02}T00:00:00Z"), "value": d as f64}),
                json!({"ts": format!("2026-01-{d:02}T12:00:00Z"), "value": d as f64 + 0.5}),
            ]
        })
        .collect();
    write(&c, "r", json!(pts)).await;
    write(&c, "r", json!([{"ts": "2026-02-01", "value": 0.0}])).await;
    c
}

#[tokio::test]
async fn buckets_and_functions() {
    let c = seeded("buckets").await;
    let p = c
        .json("/api/series/r/points?from=2026-01-01&to=2026-01-02&bucket=day&fn=avg")
        .await;
    assert_eq!(values(&p), [1.25, 2.25]);
    assert_eq!(times(&p), ["2026-01-01T00:00:00Z", "2026-01-02T00:00:00Z"]);
    assert_eq!(
        (&p["fn"], &p["to"]),
        (&json!("avg"), &json!("2026-01-02T23:59:59.999999Z"))
    );
    for (agg, want) in [
        ("min", 1.0),
        ("max", 1.5),
        ("first", 1.0),
        ("last", 1.5),
        ("sum", 2.5),
    ] {
        let path =
            format!("/api/series/r/points?from=2026-01-01&to=2026-01-01&bucket=day&fn={agg}");
        assert_eq!(values(&c.json(&path).await), [want], "{agg}");
    }
    // Months; weeks from Monday (2026-01-05).
    let m = c.json("/api/series/r/points?bucket=month&fn=last").await;
    assert_eq!(values(&m), [31.5, 0.0]);
    assert_eq!(times(&m), ["2026-01-01T00:00:00Z", "2026-02-01T00:00:00Z"]);
    let w = c
        .json("/api/series/r/points?bucket=week&fn=first&to=2026-01-12")
        .await;
    assert_eq!(
        times(&w),
        [
            "2025-12-29T00:00:00Z",
            "2026-01-05T00:00:00Z",
            "2026-01-12T00:00:00Z"
        ]
    );
    assert_eq!(values(&w), [1.0, 5.0, 12.0]);
    // `limit` keeps the latest, oldest first.
    let l = c.json("/api/series/r/points?limit=3").await;
    assert_eq!(
        (values(&l), &l["truncated"]),
        (vec![31.0, 31.5, 0.0], &json!(true))
    );
    assert_eq!(
        field(&c.get("/api/series/r/points?limit=0").await, "limit"),
        "out_of_range"
    );
    assert_eq!(
        field(&c.get("/api/series/r/points?limit=10001").await, "limit"),
        "out_of_range"
    );
    assert_eq!(
        c.get("/api/series/r/points?bucket=hour").await.status,
        StatusCode::BAD_REQUEST
    );
    // A relative period: nothing in the last day.
    assert_eq!(
        values(&c.json("/api/series/r/points?from=-1d").await),
        Vec::<f64>::new()
    );
}

#[tokio::test]
async fn queries_cite_their_points() {
    let c = seeded("queries").await;
    let q = |s: &str| {
        let path = format!("/api/series/r/query?{s}");
        let c = &c;
        async move { c.json(&path).await }
    };
    let r = q("fn=change&from=2026-01-01&to=2026-01-31").await;
    assert_eq!((&r["value"], &r["count"]), (&json!(30.5), &json!(62)));
    assert_eq!(
        (&r["first"]["ts"], &r["last"]["ts"]),
        (
            &json!("2026-01-01T00:00:00Z"),
            &json!("2026-01-31T12:00:00Z")
        )
    );
    assert_eq!(&r["unit"], "CZK");
    let r = q("fn=change_pct&from=2026-01-10&to=2026-01-20").await;
    assert_eq!(r["value"], json!((20.5 - 10.0) / 10.0 * 100.0));
    let r = q("fn=min&from=2026-01-05").await;
    assert_eq!(
        (&r["value"], &r["at"]["ts"]),
        (&json!(0.0), &json!("2026-02-01T00:00:00Z"))
    );
    let r = q("fn=max").await;
    assert_eq!(
        (&r["value"], &r["at"]["ts"]),
        (&json!(31.5), &json!("2026-01-31T12:00:00Z"))
    );
    let r = q("fn=avg&from=2026-01-01&to=2026-01-02").await;
    assert_eq!(r["value"], json!(1.75));
    assert_eq!(q("fn=first").await["value"], json!(1.0));
    assert_eq!(q("fn=last").await["value"], json!(0.0));
    // From 0 there is no percentage; an empty period has no value.
    assert_eq!(
        q("fn=change_pct&from=2026-02-01").await["value"],
        Value::Null
    );
    let r = q("fn=avg&from=2030-01-01").await;
    assert_eq!(
        (&r["value"], &r["count"], &r["first"]),
        (&Value::Null, &json!(0), &Value::Null)
    );
    assert_eq!(
        c.get("/api/series/r/query").await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        c.get("/api/series/nope/query?fn=avg").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn concurrent_writes_keep_the_count_exact() {
    let c = Ctx::new("series-race").await;
    c.ok("/api/series/s", json!({"name": "S"})).await;
    let writes = (0..8).map(|w| {
        // Overlapping times: each write shares half its points with the next.
        let pts: Vec<Value> = (w * 50..w * 50 + 100)
            .map(|i| json!({"ts": format!("2026-01-01T00:{:02}:{:02}Z", i / 60, i % 60), "value": w}))
            .collect();
        let c = &c;
        async move {
            let res = c
                .call(Method::POST, "/api/series/s/points", Some(json!({"points": pts})))
                .await;
            assert_eq!(res.status, StatusCode::OK, "{}", res.text());
        }
    });
    futures::future::join_all(writes).await;
    let s = c.json("/api/series/s").await;
    assert_eq!(s["point_count"], 450);
    let p = c.json("/api/series/s/points?limit=10000").await;
    assert_eq!(p["points"].as_array().expect("points").len(), 450);
}

#[tokio::test]
async fn sub_microsecond_times_are_one_point() {
    let c = Ctx::new("series-nanos").await;
    c.ok("/api/series/n", json!({"name": "N"})).await;
    // Both truncate to the stored microsecond: one point, the last one wins.
    write(
        &c,
        "n",
        json!([
            {"ts": "2026-01-02T10:00:00.0000001Z", "value": 1.0},
            {"ts": "2026-01-02T10:00:00.0000009Z", "value": 2.0}
        ]),
    )
    .await;
    let p = c.json("/api/series/n/points").await;
    assert_eq!(values(&p), [2.0]);
    assert_eq!(times(&p), ["2026-01-02T10:00:00Z"]);
    assert_eq!(c.json("/api/series/n").await["point_count"], 1);
}
