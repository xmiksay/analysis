//! Source relevance: space defaults, topic overrides inherited by subtopics,
//! longest-suffix matching.

use axum::http::StatusCode;
use serde_json::json;

use crate::{Ctx, field, keys};

async fn eff(c: &Ctx, domain: &str, topic: Option<&str>) -> serde_json::Value {
    let q = match topic {
        Some(t) => format!("/api/source-relevance/effective?domain={domain}&topic={t}"),
        None => format!("/api/source-relevance/effective?domain={domain}"),
    };
    c.json(&q).await
}

#[tokio::test]
async fn inheritance_and_longest_suffix() {
    let c = Ctx::new("relevance").await;
    for (slug, parent) in [
        ("root", None),
        ("child", Some("root")),
        ("leaf", Some("child")),
    ] {
        c.topic(slug, parent).await;
    }
    c.topic("other", None).await;
    let d = c
        .ok(
            "/api/source-relevance/WWW.HN.CZ.",
            json!({"relevance": "ignore"}),
        )
        .await;
    assert_eq!(d["domain"], "hn.cz");
    c.ok("/api/source-relevance/cz", json!({"relevance": "low"}))
        .await;
    c.ok(
        "/api/topics/root/source-relevance/hn.cz",
        json!({"relevance": "high"}),
    )
    .await;
    c.ok(
        "/api/topics/child/source-relevance/zpravy.hn.cz",
        json!({"relevance": "primary"}),
    )
    .await;

    let e = eff(&c, "a.zpravy.hn.cz", Some("leaf")).await;
    assert_eq!(
        (&e["relevance"], &e["origin"], &e["topic"], &e["matched"]),
        (
            &json!("primary"),
            &json!("topic"),
            &json!("child"),
            &json!("zpravy.hn.cz")
        )
    );
    let e = eff(&c, "byznys.hn.cz", Some("leaf")).await;
    assert_eq!(
        (&e["relevance"], &e["topic"]),
        (&json!("high"), &json!("root"))
    );
    let e = eff(&c, "hn.cz", Some("other")).await;
    assert_eq!(
        (&e["relevance"], &e["origin"]),
        (&json!("ignore"), &json!("space"))
    );
    let e = eff(&c, "seznam.cz", None).await;
    assert_eq!(
        (&e["relevance"], &e["matched"]),
        (&json!("low"), &json!("cz"))
    );
    let e = eff(&c, "example.com", Some("leaf")).await;
    assert_eq!(
        (&e["relevance"], &e["origin"], &e["matched"]),
        (
            &json!("normal"),
            &json!("default"),
            &serde_json::Value::Null
        )
    );
    let res = c
        .get("/api/source-relevance/effective?domain=1.2.3.4")
        .await;
    assert_eq!(field(&res, "domain"), "invalid");
    let res = c
        .get("/api/source-relevance/effective?domain=hn.cz&topic=nope")
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    let defaults = c.json("/api/source-relevance").await;
    assert_eq!(keys(&defaults, "domain"), ["cz", "hn.cz"]);
    let page = c.json("/api/source-relevance?limit=1&offset=1").await;
    assert_eq!(
        (page["total"].as_u64(), keys(&page, "domain")),
        (Some(2), vec!["hn.cz".to_string()])
    );
    assert_eq!(
        c.json("/api/topics/root/source-relevance").await["total"],
        1
    );
    assert_eq!(
        c.json("/api/topics/leaf/source-relevance").await["total"],
        0
    );

    let res = c
        .put("/api/source-relevance/1.2.3.4", json!({"relevance": "low"}))
        .await;
    assert_eq!(field(&res, "domain"), "invalid");
    let res = c.get("/api/source-relevance?limit=500").await;
    assert_eq!(field(&res, "limit"), "out_of_range");

    let path = "/api/topics/child/source-relevance/zpravy.hn.cz";
    assert_eq!(c.delete(path).await.status, StatusCode::NO_CONTENT);
    assert_eq!(c.delete(path).await.status, StatusCode::NOT_FOUND);
    let e = eff(&c, "a.zpravy.hn.cz", Some("leaf")).await;
    assert_eq!(e["relevance"], "high", "now the root's override");
    assert_eq!(
        c.delete("/api/source-relevance/hn.cz").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.delete("/api/source-relevance/hn.cz").await.status,
        StatusCode::NOT_FOUND
    );
}
