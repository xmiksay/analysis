//! Topic tree: upsert by slug, cycles, depth, delete rules.

use axum::http::StatusCode;
use serde_json::json;

use crate::{Ctx, code, field, keys};

#[tokio::test]
async fn topic_tree_crud() {
    let c = Ctx::new("topics").await;
    let res = c
        .put("/api/topics/stocks", json!({"title": "Stocks"}))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let stocks = res.json();
    let nvidia = c
        .ok(
            "/api/topics/nvidia",
            json!({"title": "NVIDIA", "parent": "stocks", "description": "**GPU**", "position": 3}),
        )
        .await;
    assert_eq!(nvidia["parent"], "stocks");
    assert_eq!(nvidia["parent_id"], stocks["id"]);
    assert_eq!(nvidia["description"], "**GPU**");

    // A merge keeps the id and creation time, and every field omitted.
    let res = c
        .put(
            "/api/topics/nvidia",
            json!({"title": "Nvidia Corp", "parent": "stocks"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let updated = res.json();
    assert_eq!(updated["id"], nvidia["id"]);
    assert_eq!(updated["created_at"], nvidia["created_at"]);
    assert_eq!(updated["position"], 3);
    assert_eq!(updated["description"], "**GPU**", "omitted: kept");
    let res = c
        .put(
            "/api/topics/nvidia",
            json!({"description": null, "position": null}),
        )
        .await;
    let cleared = res.json();
    assert_eq!(
        (&cleared["description"], &cleared["position"]),
        (&json!(""), &json!(0))
    );
    assert_eq!(
        (&cleared["title"], &cleared["parent"]),
        (&json!("Nvidia Corp"), &json!("stocks"))
    );
    let res = c
        .put(
            "/api/topics/nvidia",
            json!({"position": 3, "description": "**GPU**"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);

    let list = c.json("/api/topics").await;
    assert_eq!(list["total"], 2);
    assert_eq!(keys(&list, "slug"), ["stocks", "nvidia"]);

    let detail = c.json("/api/topics/stocks").await;
    assert_eq!(detail["topic"]["slug"], "stocks");
    assert_eq!(detail["children"], json!(["nvidia"]));
    assert_eq!(detail["pages"], json!([]));
    assert_eq!(detail["review"]["exists"], false);
    assert_eq!(detail["review"]["stale"], false);

    // Cycles: under itself or under its own descendant.
    let res = c
        .put(
            "/api/topics/stocks",
            json!({"title": "S", "parent": "nvidia"}),
        )
        .await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "topic_cycle");
    let res = c
        .put(
            "/api/topics/stocks",
            json!({"title": "S", "parent": "stocks"}),
        )
        .await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "topic_cycle");

    let res = c
        .put("/api/topics/x", json!({"title": "X", "parent": "nope"}))
        .await;
    assert_eq!(field(&res, "parent"), "unknown");
    let res = c.put("/api/topics/Bad_Slug", json!({"title": "X"})).await;
    assert_eq!(field(&res, "slug"), "invalid_chars");
    let res = c.put("/api/topics/x", json!({"title": " "})).await;
    assert_eq!(field(&res, "title"), "required");
    assert_eq!(
        c.get("/api/topics/nope").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.get("/api/topics/NOPE").await.status,
        StatusCode::NOT_FOUND
    );

    // Moving to the root: `null` (omitted keeps the parent).
    let kept = c.ok("/api/topics/nvidia", json!({"title": "N"})).await;
    assert_eq!(kept["parent"], "stocks");
    let moved = c.ok("/api/topics/nvidia", json!({"parent": null})).await;
    assert_eq!(moved["parent"], serde_json::Value::Null);
    c.topic("nvidia", Some("stocks")).await;

    let res = c.delete("/api/topics/stocks").await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "topic_has_children");
    assert_eq!(
        c.delete("/api/topics/nvidia").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.get("/api/topics/nvidia").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.delete("/api/topics/stocks").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.delete("/api/topics/stocks").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn depth_is_limited_to_eight() {
    let c = Ctx::new("depth").await;
    c.topic("t1", None).await;
    for i in 2..=8 {
        c.topic(&format!("t{i}"), Some(&format!("t{}", i - 1)))
            .await;
    }
    let res = c
        .put("/api/topics/t9", json!({"title": "T9", "parent": "t8"}))
        .await;
    assert_eq!(field(&res, "parent"), "too_deep");

    // A two-level subtree fits under depth 6, not under depth 7.
    c.topic("x", None).await;
    c.topic("y", Some("x")).await;
    let res = c
        .put("/api/topics/x", json!({"title": "X", "parent": "t7"}))
        .await;
    assert_eq!(field(&res, "parent"), "too_deep");
    let moved = c
        .ok("/api/topics/x", json!({"title": "X", "parent": "t6"}))
        .await;
    assert_eq!(moved["parent"], "t6");
}

#[tokio::test]
async fn deleting_a_topic_keeps_news_and_analyses() {
    let c = Ctx::new("keep").await;
    c.topic("a", None).await;
    c.topic("b", None).await;
    let id = c.news("https://hn.cz/1", "News").await;
    c.ok(&format!("/api/news/{id}/topics"), json!({"topics": ["a"]}))
        .await;
    c.analysis("an", &["a", "b"], json!({})).await;
    c.ok(
        "/api/topics/a/overview/intro",
        json!({"title": "Intro", "body": "x"}),
    )
    .await;
    assert_eq!(
        c.delete("/api/topics/a").await.status,
        StatusCode::NO_CONTENT
    );
    let news = c.json(&format!("/api/news/{id}")).await;
    assert_eq!(news["topics"], json!([]));
    assert_eq!(news["status"], "triaged");
    let an = c.json("/api/analyses/an").await;
    assert_eq!(an["topics"], json!(["b"]));
    // Recreating the slug starts empty.
    c.topic("a", None).await;
    assert_eq!(
        c.get("/api/topics/a/overview/intro").await.status,
        StatusCode::NOT_FOUND
    );
}
