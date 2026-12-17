//! A feed's own content as the article: the `articles` setting.

use std::sync::atomic::Ordering;

use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::Ctx;

/// Creates the `/content` feed with `articles`, polls it and runs the article
/// worker; the article requests the test server saw.
async fn ingest(c: &Ctx, articles: &str) -> u32 {
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": c.srv.url("/content"), "articles": articles})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    assert_eq!(res.json()["articles"], articles);
    let id = res.json()["id"].as_str().expect("id").to_string();
    assert_eq!(c.poll(&id).await["new"], 3);
    c.fetch_articles().await;
    c.srv.knobs.article_hits.load(Ordering::Relaxed)
}

#[tokio::test]
async fn auto_uses_long_content_and_fetches_teasers() {
    let c = Ctx::new("content").await;
    // Only `Teaser` and `Bare` are fetched.
    assert_eq!(ingest(&c, "auto").await, 2);
    let full = c.news_titled("Full").await;
    assert_eq!(full["article_status"], "ok");
    assert_eq!(full["article_source"], "feed");
    assert_eq!(full["summary"], "About Full");
    let md = full["article_markdown"].as_str().expect("markdown");
    assert!(
        md.contains("Full story text.") && !md.contains("evil"),
        "{md}"
    );
    for title in ["Teaser", "Bare"] {
        let n = c.news_titled(title).await;
        assert_eq!(n["article_source"], "html", "{title}");
        assert!(
            n["article_markdown"]
                .as_str()
                .is_some_and(|m| m.contains("Article 2"))
        );
    }
}

#[tokio::test]
async fn feed_never_fetches() {
    let c = Ctx::new("content").await;
    assert_eq!(ingest(&c, "feed").await, 0);
    let teaser = c.news_titled("Teaser").await;
    assert_eq!(teaser["article_status"], "ok");
    assert_eq!(teaser["article_source"], "feed");
    assert_eq!(teaser["article_markdown"], "Read more…");
    let bare = c.news_titled("Bare").await;
    assert_eq!(bare["article_status"], "none");
    assert!(bare["article_markdown"].is_null() && bare["article_source"].is_null());
}

#[tokio::test]
async fn fetch_always_fetches() {
    let c = Ctx::new("content").await;
    assert_eq!(ingest(&c, "fetch").await, 3);
    let full = c.news_titled("Full").await;
    assert_eq!(full["article_source"], "html");
    assert!(
        full["article_markdown"]
            .as_str()
            .is_some_and(|m| m.contains("Article 21"))
    );

    // The setting changes with an upsert of only it.
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": c.srv.url("/content"), "articles": "feed"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["articles"], "feed");
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": c.srv.url("/content"), "articles": "sometimes"})),
        )
        .await;
    assert!(res.status.is_client_error());
}
