//! Series (phase 10): create-only `POST /api/series`, topic link / unlink one
//! at a time, the last point in the list and on topics.

use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::series::write;
use crate::{Ctx, code, field};

#[tokio::test]
async fn create_never_changes_an_existing_series() {
    let c = Ctx::new("series-create").await;
    c.topic("rates", None).await;
    let res = c
        .call(
            Method::POST,
            "/api/series",
            Some(json!({"slug": "eur", "name": "EUR", "unit": "CZK", "topics": ["rates"]})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let s = res.json();
    assert_eq!(
        (&s["slug"], &s["topics"]),
        (&json!("eur"), &json!(["rates"]))
    );
    let again = c
        .call(
            Method::POST,
            "/api/series",
            Some(json!({"slug": "eur", "name": "Renamed"})),
        )
        .await;
    assert_eq!(code(&again, StatusCode::CONFLICT), "exists");
    assert_eq!(c.json("/api/series/eur").await["name"], "EUR");
    // Its fields are validated as a new series'.
    let res = c
        .call(Method::POST, "/api/series", Some(json!({"slug": "x"})))
        .await;
    assert_eq!(field(&res, "name"), "required");
    let res = c
        .call(
            Method::POST,
            "/api/series",
            Some(json!({"slug": "Bad Slug", "name": "X"})),
        )
        .await;
    assert_eq!(field(&res, "slug"), "invalid_chars");
    let res = c
        .call(
            Method::POST,
            "/api/series",
            Some(json!({"slug": "y", "name": "Y", "colour": "red"})),
        )
        .await;
    assert!(res.status.is_client_error(), "{}", res.text());
}

#[tokio::test]
async fn topics_link_and_unlink_one_at_a_time() {
    let c = Ctx::new("series-links").await;
    c.topic("rates", None).await;
    c.topic("fx", None).await;
    c.ok(
        "/api/series/eur",
        json!({"name": "EUR", "topics": ["rates"]}),
    )
    .await;
    let link = |t: &str| format!("/api/series/eur/topics/{t}");
    for _ in 0..2 {
        assert_eq!(
            c.call(Method::PUT, &link("fx"), None).await.status,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(
        c.json("/api/series/eur").await["topics"],
        json!(["fx", "rates"])
    );
    for _ in 0..2 {
        assert_eq!(
            c.delete(&link("rates")).await.status,
            StatusCode::NO_CONTENT
        );
    }
    assert_eq!(c.json("/api/series/eur").await["topics"], json!(["fx"]));
    for path in [link("nope"), "/api/series/nope/topics/fx".to_string()] {
        assert_eq!(
            c.call(Method::PUT, &path, None).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
        assert_eq!(
            c.delete(&path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
}

#[tokio::test]
async fn relinking_at_the_topic_cap_is_unchanged() {
    let c = Ctx::new("series-link-cap").await;
    let slugs: Vec<String> = (0..=100).map(|i| format!("t{i}")).collect();
    for s in &slugs {
        c.topic(s, None).await;
    }
    c.ok(
        "/api/series/eur",
        json!({"name": "EUR", "topics": &slugs[..100]}),
    )
    .await;
    let link = |t: &str| format!("/api/series/eur/topics/{t}");
    let res = c.call(Method::PUT, &link("t5"), None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.text());
    let res = c.call(Method::PUT, &link("t100"), None).await;
    assert_eq!(field(&res, "topics"), "too_many");
    let topics = c.json("/api/series/eur").await["topics"].clone();
    assert_eq!(topics.as_array().expect("topics").len(), 100);
}

#[tokio::test]
async fn lists_and_topics_carry_the_last_point() {
    let c = Ctx::new("series-last").await;
    c.topic("rates", None).await;
    for slug in ["a", "b"] {
        c.ok(
            &format!("/api/series/{slug}"),
            json!({"name": slug, "topics": ["rates"]}),
        )
        .await;
    }
    write(
        &c,
        "a",
        json!([{"ts": "2026-01-02", "value": 2}, {"ts": "2026-01-01", "value": 1}]),
    )
    .await;
    let last = json!({"ts": "2026-01-02T00:00:00Z", "value": 2.0});
    let list = c.json("/api/series").await;
    assert_eq!(list["items"][0]["last"], last);
    assert_eq!(list["items"][1]["last"], json!(null));
    let t = c.json("/api/topics/rates").await;
    assert_eq!(t["series"][0]["last"], last);
    assert_eq!(t["series"][1]["last"], json!(null));
}
