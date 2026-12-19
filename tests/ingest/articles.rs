//! The article fetcher: ok / failed results, refetch, lease recovery.

use analysis::ingest::fetch::Timeouts;
use analysis::ingest::{Fetcher, articles};
use axum::http::{Method, StatusCode};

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

    // A PDF (by its signature) needs the blob storage (`pdf_articles.rs`).
    let pdf = c.news_titled("Pdf").await;
    assert_eq!(pdf["article_status"], "failed");
    assert_eq!(pdf["article_error"], "PDF articles need the blob storage");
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
            "/api/sources/ignored.example",
            Some(serde_json::json!({"relevance": "ignore"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    let id = c.feed("/ignore").await;
    c.poll(&id).await;
    let stuck = articles::claim(&c.db.conn, 4).await.expect("claim");
    assert_eq!(stuck.len(), 1);
    // Leased: nobody claims it again, the item stays `pending`.
    assert!(
        articles::claim(&c.db.conn, 4)
            .await
            .expect("claim")
            .is_empty()
    );
    assert_eq!(c.news_titled("Kept").await["article_status"], "pending");

    // The lease runs out (simulated).
    c.expire_leases().await;
    let retry = articles::claim(&c.db.conn, 4).await.expect("claim");
    assert_eq!(retry.len(), 1);
    assert_eq!(retry[0].id, stuck[0].id);

    // The crashed worker's late result is dropped; the new claim's counts.
    let slot = c.fetcher.article_slot().await;
    let stale = articles::process(&c.db.conn, &c.fetcher, None, &stuck[0], &slot)
        .await
        .expect("process");
    assert!(!stale);
    assert_eq!(c.news_titled("Kept").await["article_status"], "pending");
    let stored = articles::process(&c.db.conn, &c.fetcher, None, &retry[0], &slot)
        .await
        .expect("process");
    assert!(stored);
    assert_eq!(c.news_titled("Kept").await["article_status"], "ok");
}

/// A manual item of this server's `path`, queued for its article.
async fn manual(c: &Ctx, path: &str, title: &str) {
    let res = c
        .call(
            Method::PUT,
            "/api/news",
            Some(serde_json::json!({"url": format!("{}{path}", c.srv.local), "title": title})),
        )
        .await;
    let id = res.json()["id"].as_str().expect("id").to_string();
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
}

#[tokio::test]
async fn markdown_answers_are_sanitized() {
    let c = Ctx::new("articles").await;
    manual(&c, "/md", "Md").await;
    assert_eq!(c.fetch_articles().await, 1);
    let accept = c.srv.knobs.article_accept.lock().expect("lock").clone();
    assert_eq!(
        accept.as_deref(),
        Some("text/markdown, text/html;q=0.9, application/xhtml+xml;q=0.9")
    );
    let md = c.news_titled("Md").await;
    assert_eq!(md["article_status"], "ok");
    assert_eq!(md["article_source"], "markdown");
    let text = md["article_markdown"].as_str().expect("markdown");
    assert!(
        text.contains("# Markdown article") && text.contains("**text**"),
        "{text}"
    );
    assert!(
        text.contains(&format!("[rel]({}/related)", c.srv.local)),
        "{text}"
    );
    for bad in [
        "<script",
        "tracker",
        "onerror",
        "steal",
        "javascript",
        "<img",
    ] {
        assert!(!text.contains(bad), "{bad} in {text}");
    }

    // HTML still works, under the same Accept.
    manual(&c, "/article/5", "Html").await;
    assert_eq!(c.fetch_articles().await, 1);
    assert_eq!(c.news_titled("Html").await["article_source"], "html");
}

#[tokio::test]
async fn processing_that_runs_out_of_time_fails_the_article() {
    let mut c = Ctx::new("articles").await;
    let timeouts = Timeouts {
        processing: std::time::Duration::from_millis(1),
        ..Timeouts::default()
    };
    c.fetcher = Fetcher::with_timeouts(true, timeouts).expect("fetcher");
    manual(&c, "/heavy", "Heavy").await;
    assert_eq!(c.fetch_articles().await, 1);
    let heavy = c.news_titled("Heavy").await;
    assert_eq!(heavy["article_status"], "failed");
    assert_eq!(heavy["article_error"], "processing timed out");
    // Not claimed again.
    assert_eq!(c.fetch_articles().await, 0);
}
