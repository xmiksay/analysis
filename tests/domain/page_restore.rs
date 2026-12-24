//! Restoring an overview page or review version: the old summary and body as a
//! new current version by the restorer (title, position and tags kept), a
//! no-op when it is the current text, editors only.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::request::req;
use crate::{Ctx, keys};

fn id(v: &Value) -> &str {
    v["version_id"].as_str().expect("version_id")
}

/// Restores version `v` of the page at `path` as the editor's API token.
async fn restore(c: &Ctx, path: &str, v: &str) -> Value {
    let res = req(
        Method::POST,
        &c.f.host(),
        &format!("{path}/versions/{v}/restore"),
    )
    .bearer(&c.f.editor_token)
    .send(&c.app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    res.json()
}

#[tokio::test]
async fn restore_a_page_and_a_review_version() {
    let c = Ctx::new("page-restore").await;
    c.topic("t", None).await;
    c.tag("x").await;
    for (path, first) in [
        (
            "/api/topics/t/overview/intro",
            json!({"title": "Intro", "summary": "S1", "body": "Body 1"}),
        ),
        (
            "/api/topics/t/review",
            json!({"summary": "S1", "body": "Body 1"}),
        ),
    ] {
        let v1 = c.ok(path, first).await;
        let v2 = c
            .ok(
                path,
                json!({"summary": "S2", "body": "Body 2", "tags": ["x"]}),
            )
            .await;
        let viewer = req(
            Method::POST,
            &c.f.host(),
            &format!("{path}/versions/{}/restore", id(&v1)),
        )
        .session(&c.f.viewer.session)
        .send(&c.app)
        .await;
        assert_eq!(viewer.status, StatusCode::FORBIDDEN, "{path}");

        let restored = restore(&c, path, id(&v1)).await;
        assert_eq!(
            (&restored["summary"], &restored["body"]),
            (&json!("S1"), &json!("Body 1")),
            "{path}"
        );
        assert!(restored["warnings"].as_array().is_some_and(Vec::is_empty));
        assert!(![id(&v1), id(&v2)].contains(&id(&restored)), "{path}");
        assert_eq!(restored["author"]["label"], "API token Editor token");
        assert_eq!(restored["tags"], v2["tags"], "tags kept");
        assert_eq!(restored["title"], v1["title"], "title kept");

        // The current text again: no new version.
        let again = restore(&c, path, id(&v1)).await;
        assert_eq!(id(&again), id(&restored), "{path}");
        let versions = c.json(&format!("{path}/versions")).await;
        assert_eq!(keys(&versions, "summary"), ["S1", "S2", "S1"], "{path}");

        let unknown = format!("{path}/versions/{}/restore", uuid::Uuid::new_v4());
        let res = c.call(Method::POST, &unknown, None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
    }

    // A version of another page; a page or review that does not exist.
    let page = c.json("/api/topics/t/overview/intro").await;
    let review_version = format!("/api/topics/t/review/versions/{}/restore", id(&page));
    let res = c.call(Method::POST, &review_version, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    for path in [
        format!("/api/topics/t/overview/gone/versions/{}/restore", id(&page)),
        format!("/api/topics/gone/review/versions/{}/restore", id(&page)),
    ] {
        let res = c.call(Method::POST, &path, None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
    }
}
