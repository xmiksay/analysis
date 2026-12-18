//! Merge semantics of the upserts: an omitted field is kept, `null` clears it
//! (or resets it to its default), `[]` empties a list, and a create still
//! needs its required fields. Analyses and sources: `analyses.rs`,
//! `ingest/sites_api.rs`; the space switch: `access/spaces.rs`.

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::{Ctx, code, field, tag_slugs};

#[tokio::test]
async fn tags_and_topics() {
    let c = Ctx::new("merge-topics").await;
    let res = c.put("/api/tags/ai", json!({"color": "#ff0000"})).await;
    assert_eq!(field(&res, "name"), "required", "a new tag needs a name");
    c.ok(
        "/api/tags/ai",
        json!({"name": "AI", "description": "D", "color": "#ff0000"}),
    )
    .await;
    let t = c.ok("/api/tags/ai", json!({"description": null})).await;
    assert_eq!(
        (&t["name"], &t["description"], &t["color"]),
        (&json!("AI"), &json!(""), &json!("#ff0000"))
    );
    let t = c.ok("/api/tags/ai", json!({"color": null})).await;
    assert_eq!(t["color"], "#64748b", "null resets to the default");
    let res = c.put("/api/tags/ai", json!({"name": null})).await;
    assert_eq!(field(&res, "name"), "required");

    let res = c.put("/api/topics/root", json!({"description": "x"})).await;
    assert_eq!(
        field(&res, "title"),
        "required",
        "a new topic needs a title"
    );
    c.topic("root", None).await;
    let t = c
        .ok(
            "/api/topics/child",
            json!({"title": "C", "parent": "root", "description": "D", "position": 4,
                   "tags": ["ai"]}),
        )
        .await;
    assert_eq!(tag_slugs(&t), ["ai"]);
    let kept = c.ok("/api/topics/child", json!({})).await;
    for k in ["title", "parent", "description", "position", "tags"] {
        assert_eq!(kept[k], t[k], "{k} kept");
    }
    let emptied = c.ok("/api/topics/child", json!({"tags": []})).await;
    assert_eq!(tag_slugs(&emptied), Vec::<String>::new());
    let res = c.put("/api/topics/child", json!({"title": null})).await;
    assert_eq!(field(&res, "title"), "required");
}

#[tokio::test]
async fn news_upsert() {
    let c = Ctx::new("merge-news").await;
    c.tag("ai").await;
    let url = "https://x.cz/a";
    let res = c
        .put("/api/news", json!({"url": url, "summary": "S"}))
        .await;
    assert_eq!(field(&res, "title"), "required", "a new item needs a title");
    let first = c
        .ok(
            "/api/news",
            json!({"url": url, "title": "T", "summary": "S", "guid": "g", "tags": ["ai"],
                   "published_at": "2026-12-01T00:00:00Z", "article_markdown": "Text"}),
        )
        .await;
    assert_eq!(first["article_status"], "ok");
    let kept = c.ok("/api/news", json!({"url": url})).await;
    for k in [
        "title",
        "summary",
        "guid",
        "published_at",
        "article_markdown",
        "tags",
    ] {
        assert_eq!(kept[k], first[k], "{k} kept");
    }
    let cleared = c
        .ok(
            "/api/news",
            json!({"url": url, "summary": null, "guid": null, "published_at": null,
                   "article_markdown": null, "tags": null}),
        )
        .await;
    assert_eq!(cleared["summary"], "");
    for k in ["guid", "published_at", "article_markdown"] {
        assert_eq!(cleared[k], Value::Null, "{k} cleared");
    }
    assert_eq!(cleared["article_status"], "none");
    assert_eq!(tag_slugs(&cleared), Vec::<String>::new());
    assert_eq!(cleared["title"], "T");
    let res = c.put("/api/news", json!({"url": url, "title": null})).await;
    assert_eq!(field(&res, "title"), "required");
}

#[tokio::test]
async fn triage_sets_topics_tags_and_status_in_one_call() {
    let c = Ctx::new("merge-triage").await;
    c.topic("t", None).await;
    c.tag("ai").await;
    let id = c.news("https://x.cz/a", "A").await;
    let path = format!("/api/news/{id}/topics");
    let triage = |body: Value| c.put(&path, body);
    let t = triage(json!({"topics": ["t"], "tags": ["ai"]}))
        .await
        .json();
    assert_eq!(
        (&t["status"], &t["topics"]),
        (&json!("triaged"), &json!(["t"]))
    );

    // Omitted: kept; ignoring keeps the links.
    let t = triage(json!({"status": "ignored"})).await.json();
    assert_eq!(
        (&t["status"], &t["topics"]),
        (&json!("ignored"), &json!(["t"]))
    );
    assert_eq!(tag_slugs(&t), ["ai"]);
    // Restore and relink at once: `triaged` (it has topics after the write).
    let t = triage(json!({"status": "new", "topics": ["t"]}))
        .await
        .json();
    assert_eq!(t["status"], "triaged");
    // Restore without topics (`null` clears them): back to `new`.
    triage(json!({"status": "ignored"})).await;
    let t = triage(json!({"status": "new", "topics": null, "tags": []}))
        .await
        .json();
    assert_eq!((&t["status"], &t["topics"]), (&json!("new"), &json!([])));
    assert_eq!(tag_slugs(&t), Vec::<String>::new());

    // The transition rules and their errors, also here.
    let res = triage(json!({"status": "new"})).await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "news_not_ignored");
    let res = triage(json!({"status": "triaged"})).await;
    assert_eq!(field(&res, "status"), "invalid");
    c.analysis("a", &["t"], json!({"news": [id]})).await;
    let res = triage(json!({"status": "ignored", "topics": []})).await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "news_analyzed");
    let n = c.json(&format!("/api/news/{id}")).await;
    assert_eq!(n["topics"], json!([]), "a refused triage changes nothing");
    // The status route is the same triage with only `status`.
    let res = c
        .put(
            &format!("/api/news/{id}/status"),
            json!({"status": "ignored"}),
        )
        .await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "news_analyzed");
}

#[tokio::test]
async fn pages_and_reviews() {
    let c = Ctx::new("merge-pages").await;
    c.topic("t", None).await;
    c.tag("ai").await;
    let path = "/api/topics/t/overview/p";
    let res = c.put(path, json!({"title": "P"})).await;
    assert_eq!(field(&res, "body"), "required", "a new page needs a body");
    let res = c.put(path, json!({"body": "B"})).await;
    assert_eq!(field(&res, "title"), "required", "and a title");
    c.ok(
        "/api/topics/t/overview/a",
        json!({"title": "A", "body": "B"}),
    )
    .await;
    let first = c
        .ok(
            path,
            json!({"title": "P", "summary": "S", "body": "B", "tags": ["ai"]}),
        )
        .await;
    assert_eq!(first["position"], 1, "a new page goes last");

    // Omitted texts are kept: no new version.
    let moved = c.ok(path, json!({"title": "P2", "position": 7})).await;
    assert_eq!(
        (&moved["title"], &moved["position"]),
        (&json!("P2"), &json!(7))
    );
    assert_eq!(moved["version_id"], first["version_id"], "no new version");
    assert_eq!(
        (&moved["summary"], &moved["body"]),
        (&json!("S"), &json!("B"))
    );
    assert_eq!(tag_slugs(&moved), ["ai"]);
    // `null` position: last again (after the other pages).
    let last = c.ok(path, json!({"position": null})).await;
    assert_eq!(last["position"], 1);
    // `null` summary clears it: a new version.
    let cleared = c.ok(path, json!({"summary": null, "tags": null})).await;
    assert_eq!(cleared["summary"], "");
    assert_ne!(cleared["version_id"], first["version_id"]);
    assert_eq!(tag_slugs(&cleared), Vec::<String>::new());
    let versions = c.json(&format!("{path}/versions")).await;
    assert_eq!(versions["total"], 2);
    let res = c.put(path, json!({"body": null})).await;
    assert_eq!(field(&res, "body"), "required");

    let review = "/api/topics/t/review";
    let res = c.put(review, json!({"summary": "S"})).await;
    assert_eq!(
        field(&res, "body"),
        "required",
        "the first review needs a body"
    );
    let r = c.ok(review, json!({"summary": "S", "body": "B"})).await;
    let same = c.ok(review, json!({"tags": ["ai"]})).await;
    assert_eq!(same["version_id"], r["version_id"], "a retag is no version");
    assert_eq!(
        (&same["summary"], &same["body"]),
        (&json!("S"), &json!("B"))
    );
    let same = c.ok(review, json!({"body": "B"})).await;
    assert_eq!(
        same["version_id"], r["version_id"],
        "an unchanged text is no version"
    );
}

#[tokio::test]
async fn feeds() {
    let c = Ctx::new("merge-feeds").await;
    let url = "https://news.example/rss";
    let f = c
        .ok(
            "/api/feeds",
            json!({"url": url, "title": "T", "poll_interval_minutes": 30, "enabled": false,
                   "articles": "fetch"}),
        )
        .await;
    let kept = c.ok("/api/feeds", json!({"url": url})).await;
    for k in ["title", "poll_interval_minutes", "enabled", "articles"] {
        assert_eq!(kept[k], f[k], "{k} kept");
    }
    let reset = c
        .ok(
            "/api/feeds",
            json!({"url": url, "title": null, "poll_interval_minutes": null, "enabled": null,
                   "articles": null}),
        )
        .await;
    assert_eq!(
        (
            &reset["title"],
            &reset["poll_interval_minutes"],
            &reset["enabled"],
            &reset["articles"]
        ),
        (&json!(""), &json!(60), &json!(true), &json!("auto"))
    );
}
