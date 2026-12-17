//! C0 controls (`\0`, which Postgres cannot store in `text`, and the rest but
//! `\t` / `\n`) in request strings are dropped before validation: the write
//! succeeds with the text without them, never a 500.

use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::{Ctx, field, tag_slugs};

#[tokio::test]
async fn controls_in_body_strings_are_dropped() {
    let c = Ctx::new("ctl").await;
    let tag = c.ok("/api/tags/t", json!({"name": "N\0\x01ame"})).await;
    assert_eq!(tag["name"], "Name");
    let body = json!({
        "url": "https://x.cz/a\0",
        "title": "Ti\0tle",
        "summary": "Sum\0mary\r\nline",
        "guid": "g\0\x02",
        "article_markdown": "# A\0rticle",
        "tags": ["t\0"],
    });
    let res = c.put("/api/news", body).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let id = res.json()["id"].as_str().expect("id").to_string();
    let n = c.json(&format!("/api/news/{id}")).await;
    assert_eq!(n["url"], "https://x.cz/a");
    assert_eq!(n["title"], "Title");
    assert_eq!(n["summary"], "Summary\nline");
    assert_eq!(n["guid"], "g");
    assert_eq!(n["article_markdown"], "# Article");
    assert_eq!(tag_slugs(&n), ["t"]);

    let topic = c
        .ok(
            "/api/topics/x",
            json!({"title": "T\0", "description": "d\0\te"}),
        )
        .await;
    assert_eq!(
        (&topic["title"], &topic["description"]),
        (&json!("T"), &json!("d\te"))
    );
    // Nothing but controls is blank: the usual rule applies.
    let res = c
        .put("/api/news", json!({"url": "https://x.cz/b", "title": "\0"}))
        .await;
    assert_eq!(field(&res, "title"), "required");
}

#[tokio::test]
async fn controls_in_query_parameters_are_dropped() {
    let c = Ctx::new("ctlq").await;
    c.news("https://x.cz/a", "Alpha news").await;
    let res = c.call(Method::GET, "/api/news?q=al%00pha", None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json()["total"], 1);
    let res = c.call(Method::GET, "/api/search?q=%00", None).await;
    assert_ne!(
        res.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        res.text()
    );
}
