//! Time series (phase 10): CRUD and merge, topic links (and the topic views),
//! the caps, points upsert / period delete, raw and bucketed reads, queries
//! with the points they rest on, isolation.

use axum::http::{Method, StatusCode};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::common::request::req;
use crate::{Ctx, code, field, keys};

pub async fn write(c: &Ctx, slug: &str, points: Value) -> Value {
    let res = c
        .call(
            Method::POST,
            &format!("/api/series/{slug}/points"),
            Some(json!({ "points": points })),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    res.json()
}

pub fn values(v: &Value) -> Vec<f64> {
    v["points"]
        .as_array()
        .expect("points")
        .iter()
        .map(|p| p["value"].as_f64().expect("value"))
        .collect()
}

pub fn times(v: &Value) -> Vec<String> {
    v["points"]
        .as_array()
        .expect("points")
        .iter()
        .map(|p| p["ts"].as_str().expect("ts").to_string())
        .collect()
}

#[tokio::test]
async fn series_crud_merge_and_topics() {
    let c = Ctx::new("series").await;
    c.topic("macro", None).await;
    c.topic("rates", Some("macro")).await;
    let res = c
        .put(
            "/api/series/cnb-eur",
            json!({"name": "EUR\nbuy", "unit": "CZK", "topics": ["rates", "rates"]}),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let s = res.json();
    assert_eq!(
        (
            &s["name"],
            &s["unit"],
            &s["topics"],
            &s["point_count"],
            &s["first"]
        ),
        (
            &json!("EUR buy"),
            &json!("CZK"),
            &json!(["rates"]),
            &json!(0),
            &Value::Null
        )
    );
    // Merge: omitted fields and links kept.
    let res = c
        .put("/api/series/cnb-eur", json!({"description": "CNB rate"}))
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let s = res.json();
    assert_eq!(
        (&s["unit"], &s["topics"]),
        (&json!("CZK"), &json!(["rates"]))
    );
    assert_eq!(
        field(&c.put("/api/series/x", json!({})).await, "name"),
        "required"
    );
    assert_eq!(
        field(
            &c.put("/api/series/cnb-eur", json!({"name": null})).await,
            "name"
        ),
        "required"
    );
    assert_eq!(
        field(
            &c.put("/api/series/cnb-eur", json!({"topics": ["nope"]}))
                .await,
            "topics"
        ),
        "unknown"
    );
    assert_eq!(
        field(
            &c.put("/api/series/Bad_Slug", json!({"name": "x"})).await,
            "slug"
        ),
        "invalid_chars"
    );
    assert_eq!(
        field(
            &c.put("/api/series/cnb-eur", json!({"nope": 1})).await,
            "nope"
        ),
        "unknown"
    );
    assert_eq!(
        field(
            &c.put("/api/series/cnb-eur", json!({"unit": "u".repeat(41)}))
                .await,
            "unit"
        ),
        "too_long"
    );

    c.ok(
        "/api/series/cpi",
        json!({"name": "CPI", "unit": "%", "topics": ["macro"]}),
    )
    .await;
    let list = c.json("/api/series").await;
    assert_eq!(keys(&list, "slug"), ["cnb-eur", "cpi"]);
    assert!(list["items"][0].get("description").is_none());
    // The topic filter includes subtopics.
    assert_eq!(
        keys(&c.json("/api/series?topic=macro").await, "slug"),
        ["cnb-eur", "cpi"]
    );
    assert_eq!(
        keys(&c.json("/api/series?topic=rates").await, "slug"),
        ["cnb-eur"]
    );
    assert_eq!(
        field(&c.get("/api/series?topic=nope").await, "topic"),
        "unknown"
    );

    // Topic views list the linked series.
    let t = c.json("/api/topics/rates").await;
    assert_eq!(
        t["series"],
        json!([{"slug": "cnb-eur", "name": "EUR buy", "unit": "CZK", "last": null}])
    );
    assert_eq!(t["topic"]["series"], json!(["cnb-eur"]));
    let topics = c.json("/api/topics").await;
    let macro_ = topics["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|t| t["slug"] == "macro")
        .expect("macro")
        .clone();
    assert_eq!(macro_["series"], json!(["cpi"]));

    // `null` unlinks; a topic delete drops its links.
    c.ok("/api/series/cpi", json!({"topics": null})).await;
    assert_eq!(c.json("/api/series/cpi").await["topics"], json!([]));
    assert_eq!(
        c.delete("/api/topics/rates").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(c.json("/api/series/cnb-eur").await["topics"], json!([]));

    write(&c, "cpi", json!([{"ts": "2026-01-01", "value": 1.0}])).await;
    assert_eq!(
        c.delete("/api/series/cpi").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(c.get("/api/series/cpi").await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        c.delete("/api/series/cpi").await.status,
        StatusCode::NOT_FOUND
    );
    let left =
        c.db.conn
            .query_one(sea_orm::Statement::from_string(
                c.db.conn.get_database_backend(),
                "SELECT count(*) AS n FROM series_points",
            ))
            .await
            .expect("q")
            .expect("row");
    assert_eq!(
        left.try_get::<i64>("", "n").expect("n"),
        0,
        "points cascade"
    );
}

#[tokio::test]
async fn points_upsert_delete_and_caps() {
    let c = Ctx::new("points").await;
    c.ok("/api/series/s", json!({"name": "S"})).await;
    let w = write(
        &c,
        "s",
        json!([
            {"ts": "2026-01-02", "value": 2.0},
            {"ts": "2026-01-01T00:00:00Z", "value": 1.0},
            {"ts": "2026-01-01T12:00:00+02:00", "value": 1.5},
            {"ts": "2026-01-02T00:00:00Z", "value": 2.5},
        ]),
    )
    .await;
    assert_eq!(w, json!({"written": 3, "created": 3, "point_count": 3}));
    let w = write(
        &c,
        "s",
        json!([{"ts": "2026-01-02", "value": 3.0}, {"ts": "2026-01-03", "value": 4.0}]),
    )
    .await;
    assert_eq!(w, json!({"written": 2, "created": 1, "point_count": 4}));
    let p = c.json("/api/series/s/points").await;
    assert_eq!(values(&p), [1.0, 1.5, 3.0, 4.0]);
    assert_eq!(times(&p)[1], "2026-01-01T10:00:00Z");
    assert_eq!(
        (&p["bucket"], &p["fn"], &p["truncated"]),
        (&json!("none"), &Value::Null, &json!(false))
    );
    let s = c.json("/api/series/s").await;
    assert_eq!(
        (&s["first"]["value"], &s["last"]["value"], &s["point_count"]),
        (&json!(1.0), &json!(4.0), &json!(4))
    );

    // Validation.
    let post = |body: Value| c.call(Method::POST, "/api/series/s/points", Some(body));
    assert_eq!(
        field(&post(json!({"points": []})).await, "points"),
        "required"
    );
    assert_eq!(
        field(
            &post(json!({"points": [{"ts": "x", "value": 1}]})).await,
            "points[0].ts"
        ),
        "invalid"
    );
    assert_eq!(
        field(
            &post(json!({"points": [{"ts": "2026-01-01", "value": 1e301}]})).await,
            "points[0].value"
        ),
        "out_of_range"
    );
    assert_eq!(
        field(
            &post(json!({"points": [{"ts": "2026-01-01", "value": 1, "x": 1}]})).await,
            "points[0].x"
        ),
        "unknown"
    );
    let many: Vec<Value> = (0..10_001)
        .map(|i| json!({"ts": format!("2026-01-01T00:00:{:02}Z", i % 60), "value": i}))
        .collect();
    assert_eq!(
        field(&post(json!({"points": many})).await, "points"),
        "too_many"
    );
    assert_eq!(
        c.call(
            Method::POST,
            "/api/series/nope/points",
            Some(json!({"points": [{"ts": "2026-01-01", "value": 1}]}))
        )
        .await
        .status,
        StatusCode::NOT_FOUND
    );

    // The 1 000 000 cap counts only new times.
    c.db.conn
        .execute_unprepared("UPDATE series SET point_count = 999999")
        .await
        .expect("count");
    let res = post(
        json!({"points": [{"ts": "2027-01-01", "value": 1}, {"ts": "2027-01-02", "value": 1}]}),
    )
    .await;
    assert_eq!(
        code(&res, StatusCode::UNPROCESSABLE_ENTITY),
        "too_many_points"
    );
    let w = write(
        &c,
        "s",
        json!([{"ts": "2026-01-03", "value": 5.0}, {"ts": "2027-01-01", "value": 1}]),
    )
    .await;
    assert_eq!(w["point_count"], 1_000_000);
    c.db.conn
        .execute_unprepared("UPDATE series SET point_count = 5")
        .await
        .expect("count");

    // Period deletes.
    let del = "/api/series/s/points";
    let res = c.call(Method::DELETE, del, None).await;
    assert_eq!(field(&res, "from"), "required");
    let res = c
        .call(
            Method::DELETE,
            &format!("{del}?from=2026-02-01&to=2026-01-01"),
            None,
        )
        .await;
    assert_eq!(field(&res, "to"), "before_from");
    let res = c
        .call(Method::DELETE, &format!("{del}?from=soon"), None)
        .await;
    assert_eq!(field(&res, "from"), "invalid");
    let res = c
        .call(
            Method::DELETE,
            &format!("{del}?from=2026-01-01&to=2026-01-02"),
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json(), json!({"deleted": 3, "point_count": 2}));
    assert_eq!(values(&c.json("/api/series/s/points").await), [5.0, 1.0]);
}

#[tokio::test]
async fn series_cap_holds() {
    let c = Ctx::new("series-cap").await;
    c.db.conn
        .execute_unprepared(&format!(
            "INSERT INTO series (id, space_id, slug, name) \
             SELECT gen_random_uuid(), '{}', 's' || i, 'S' FROM generate_series(1, 999) i",
            c.f.space.id
        ))
        .await
        .expect("999 series");
    c.ok("/api/series/last", json!({"name": "Last"})).await;
    let res = c.put("/api/series/over", json!({"name": "Over"})).await;
    assert_eq!(
        code(&res, StatusCode::UNPROCESSABLE_ENTITY),
        "too_many_series"
    );
    // Updates still work at the cap.
    c.ok("/api/series/last", json!({"unit": "x"})).await;
}

#[tokio::test]
async fn series_stay_in_their_space() {
    let c = Ctx::new("series-iso").await;
    c.foreign_put("series-other", "/api/series/s", json!({"name": "Theirs"}))
        .await;
    assert_eq!(c.get("/api/series/s").await.status, StatusCode::NOT_FOUND);
    assert_eq!(c.json("/api/series").await["total"], 0);
    c.ok("/api/series/s", json!({"name": "Ours"})).await;
    write(&c, "s", json!([{"ts": "2026-01-01", "value": 1}])).await;
    let other = crate::common::seed::Fixture::new(&c.db.conn, "series-third").await;
    let res = req(Method::GET, &other.host(), "/api/series/s/points")
        .session(&other.viewer.session)
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    // A viewer reads but does not write.
    let res = req(Method::GET, &c.f.host(), "/api/series/s/query?fn=last")
        .session(&c.f.viewer.session)
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let res = req(Method::POST, &c.f.host(), "/api/series/s/points")
        .session(&c.f.viewer.session)
        .json(json!({"points": [{"ts": "2026-01-01", "value": 1}]}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}
