//! The article fetcher: ok / failed results, refetch, lease recovery.

use analysis::ingest::articles;
use axum::http::{Method, StatusCode};
use chrono::{Duration, Utc};

use crate::Ctx;

#[tokio::test]
async fn articles_are_fetched_as_sanitized_markdown() {
    let c = Ctx::new("articles").await;
    let id = c.feed("/articles").await;
    assert_eq!(c.poll(&id).await["new"], 3);
    assert_eq!(c.fetch_articles().await, 3);

    let html = c.news_titled("Html").await;
    assert_eq!(html["article_status"], "ok", "{html}");
    assert!(html["article_error"].is_null());
    let md = html["article_markdown"].as_str().expect("markdown");
    assert!(md.contains("explains the matter in detail"), "{md}");
    assert!(md.contains(&format!("{}/related", c.srv.local)), "{md}");
    for bad in [
        "tracker",
        "steal",
        "onclick",
        "javascript",
        "iframe",
        "ads.example",
    ] {
        assert!(!md.contains(bad), "{bad} in {md}");
    }

    let pdf = c.news_titled("Pdf").await;
    assert_eq!(pdf["article_status"], "failed");
    assert_eq!(pdf["article_error"], "unsupported content type");
    assert!(pdf["article_markdown"].is_null());
    let missing = c.news_titled("Missing").await;
    assert_eq!(missing["article_status"], "failed");
    assert_eq!(missing["article_error"], "HTTP 404");

    // Full-text search covers the article.
    let found = c.json("/api/news?q=explains").await;
    assert_eq!(found["total"], 1);

    // Nothing left: a second round claims nothing.
    assert_eq!(c.fetch_articles().await, 0);
}

#[tokio::test]
async fn refetch_queues_the_article_again() {
    let c = Ctx::new("articles").await;
    let id = c.feed("/articles").await;
    c.poll(&id).await;
    c.fetch_articles().await;
    let html = c.news_titled("Html").await;
    let path = format!("/api/news/{}/refetch", html["id"].as_str().expect("id"));
    let res = c.call(Method::POST, &path, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let v = res.json();
    assert_eq!(v["article_status"], "pending");
    // The previous text stays until the new fetch.
    assert!(v["article_markdown"].as_str().is_some());
    assert_eq!(c.fetch_articles().await, 1);
    assert_eq!(c.news_titled("Html").await["article_status"], "ok");

    // A manual item (article `none`) can be fetched too.
    let res = c
        .call(
            Method::PUT,
            "/api/news",
            Some(
                serde_json::json!({"url": format!("{}/article/9", c.srv.local), "title": "Manual"}),
            ),
        )
        .await;
    let manual = res.json();
    assert_eq!(manual["article_status"], "none");
    let path = format!("/api/news/{}/refetch", manual["id"].as_str().expect("id"));
    assert_eq!(
        c.call(Method::POST, &path, None).await.status,
        StatusCode::OK
    );
    assert_eq!(c.fetch_articles().await, 1);
    let manual = c.news_titled("Manual").await;
    assert_eq!(manual["article_status"], "ok");
    assert!(
        manual["article_markdown"]
            .as_str()
            .is_some_and(|m| m.contains("Article 9"))
    );

    let res = c
        .call(
            Method::POST,
            "/api/news/00000000-0000-0000-0000-000000000000/refetch",
            None,
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_crashed_workers_claim_expires() {
    let c = Ctx::new("articles").await;
    let res = c
        .call(
            Method::PUT,
            "/api/source-relevance/ignored.example",
            Some(serde_json::json!({"relevance": "ignore"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let id = c.feed("/ignore").await;
    c.poll(&id).await;
    let now = Utc::now();
    let stuck = articles::claim(&c.db.conn, now, 4).await.expect("claim");
    assert_eq!(stuck.len(), 1);
    // Leased: nobody claims it again, the item stays `pending`.
    assert!(
        articles::claim(&c.db.conn, now, 4)
            .await
            .expect("claim")
            .is_empty()
    );
    let later = now + Duration::minutes(9);
    assert!(
        articles::claim(&c.db.conn, later, 4)
            .await
            .expect("claim")
            .is_empty()
    );
    assert_eq!(c.news_titled("Kept").await["article_status"], "pending");

    let after = now + Duration::minutes(11);
    let retry = articles::claim(&c.db.conn, after, 4).await.expect("claim");
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].id, stuck[0].id);

    // The crashed worker's late result is dropped; the new claim's counts.
    let stale = articles::process(&c.db.conn, &c.fetcher, &stuck[0])
        .await
        .expect("process");
    assert!(!stale);
    assert_eq!(c.news_titled("Kept").await["article_status"], "pending");
    let stored = articles::process(&c.db.conn, &c.fetcher, &retry[0])
        .await
        .expect("process");
    assert!(stored);
    assert_eq!(c.news_titled("Kept").await["article_status"], "ok");
}
