//! Space isolation and roles on the domain routes (the full route × caller
//! matrix is `tests/access/roles.rs`).

use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::Ctx;
use crate::common::request::req;
use crate::common::seed::Fixture;

#[tokio::test]
async fn nothing_of_another_space_is_reachable() {
    let c = Ctx::new("alpha").await;
    let b = Fixture::new(&c.db.conn, "beta").await;
    let as_b = |method: Method, path: &str, body: Option<serde_json::Value>| {
        let mut r = req(method, &b.host(), path).session(&b.editor.session);
        if let Some(body) = body {
            r = r.json(body);
        }
        r.send(&c.app)
    };
    // Space B's content.
    for (path, body) in [
        ("/api/topics/bt", json!({"title": "B"})),
        (
            "/api/topics/bt/overview/p",
            json!({"title": "P", "body": "x"}),
        ),
        ("/api/topics/bt/review", json!({"body": "x"})),
        (
            "/api/analyses/ba",
            json!({"title": "B", "body": "x", "relevance": "low", "impact": "mixed",
                   "confidence": "low", "topics": ["bt"]}),
        ),
    ] {
        let res = as_b(Method::PUT, path, Some(body)).await;
        assert!(res.status.is_success(), "{path}: {}", res.text());
    }
    let res = as_b(
        Method::PUT,
        "/api/news",
        Some(json!({"url": "https://b.cz/1", "title": "B"})),
    )
    .await;
    let b_news = res.json()["id"].as_str().expect("id").to_string();

    // Space A's editor sees none of it.
    for path in [
        "/api/topics/bt".to_string(),
        "/api/topics/bt/overview/p".into(),
        "/api/topics/bt/review".into(),
        "/api/topics/bt/source-relevance".into(),
        "/api/analyses/ba".into(),
        format!("/api/news/{b_news}"),
    ] {
        assert_eq!(c.get(&path).await.status, StatusCode::NOT_FOUND, "{path}");
    }
    for res in [
        c.put(&format!("/api/news/{b_news}/topics"), json!({"topics": []}))
            .await,
        c.put(
            &format!("/api/news/{b_news}/status"),
            json!({"status": "ignored"}),
        )
        .await,
        c.delete(&format!("/api/news/{b_news}")).await,
        c.delete("/api/analyses/ba").await,
        c.delete("/api/topics/bt").await,
        c.put(
            "/api/topics/bt/overview/p",
            json!({"title": "P", "body": "y"}),
        )
        .await,
    ] {
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{}", res.text());
    }
    assert_eq!(c.json("/api/topics").await["total"], 0);
    assert_eq!(c.json("/api/news").await["total"], 0);
    assert_eq!(c.json("/api/analyses?status=any").await["total"], 0);
    assert_eq!(c.json("/api/search?q=b").await["total"], 0);
    assert_eq!(c.json("/api/work-queue").await["stale"], json!([]));

    // Linking or superseding B's rows from A: unknown, as if they did not exist.
    c.topic("at", None).await;
    let base = json!({"title": "A", "body": "x", "relevance": "low", "impact": "mixed",
                      "confidence": "low", "topics": ["at"]});
    for (extra, name) in [
        (json!({"topics": ["bt"]}), "topics"),
        (json!({"supersedes": "ba"}), "supersedes"),
        (json!({"news": [b_news]}), "news"),
    ] {
        let mut body = base.clone();
        if let (Some(o), Some(e)) = (body.as_object_mut(), extra.as_object()) {
            o.extend(e.clone());
        }
        let res = c.put("/api/analyses/aa", body).await;
        assert_eq!(crate::field(&res, name), "unknown");
    }
    let res = c
        .put("/api/topics/at", json!({"title": "A", "parent": "bt"}))
        .await;
    assert_eq!(crate::field(&res, "parent"), "unknown");
    // B is untouched.
    let news = as_b(Method::GET, &format!("/api/news/{b_news}"), None).await;
    assert_eq!(news.json()["status"], "new");
}

#[tokio::test]
async fn viewers_read_editors_and_editor_tokens_write() {
    let c = Ctx::new("roles").await;
    let put_topic = |slug: &str| req(Method::PUT, &c.f.host(), &format!("/api/topics/{slug}"));
    let body = json!({"title": "T"});
    let viewer = put_topic("v")
        .session(&c.f.viewer.session)
        .json(body.clone())
        .send(&c.app)
        .await;
    assert_eq!(viewer.status, StatusCode::FORBIDDEN);
    let vtoken = put_topic("v")
        .bearer(&c.f.viewer_token)
        .json(body.clone())
        .send(&c.app)
        .await;
    assert_eq!(vtoken.status, StatusCode::FORBIDDEN);
    let etoken = put_topic("e")
        .bearer(&c.f.editor_token)
        .json(body.clone())
        .send(&c.app)
        .await;
    assert_eq!(etoken.status, StatusCode::CREATED);
    let read = req(Method::GET, &c.f.host(), "/api/topics/e")
        .session(&c.f.viewer.session)
        .send(&c.app)
        .await;
    assert_eq!(read.status, StatusCode::OK);
    let anon = req(Method::GET, &c.f.host(), "/api/topics")
        .send(&c.app)
        .await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
}
