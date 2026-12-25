//! The article of an ignored item: `skipped`, never claimed, `pending` again
//! once the item is restored (or analyzed); a refetch is refused meanwhile.

use std::sync::atomic::Ordering;

use analysis::ingest::articles;
use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement};
use serde_json::{Value, json};

use crate::Ctx;

/// `PUT /api/news/{id}/status` → the item.
async fn set_status(c: &Ctx, id: &str, status: &str) -> Value {
    let path = format!("/api/news/{id}/status");
    let res = c
        .call(Method::PUT, &path, Some(json!({"status": status})))
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    res.json()
}

fn id(v: &Value) -> String {
    v["id"].as_str().expect("id").to_string()
}

#[tokio::test]
async fn an_ignored_items_article_is_skipped_until_restored() {
    let c = Ctx::new("ignored").await;
    let feed = c.feed("/rss").await;
    c.poll(&feed).await;
    let one = id(&c.news_titled("One").await);
    let v = set_status(&c, &one, "ignored").await;
    assert_eq!(
        (&v["status"], &v["article_status"]),
        (&json!("ignored"), &json!("skipped"))
    );

    // The other two are fetched, the skipped one is never claimed.
    assert_eq!(c.fetch_articles().await, 2);
    assert_eq!(c.srv.knobs.article_hits.load(Ordering::Relaxed), 2);
    assert_eq!(c.news_titled("One").await["article_status"], "skipped");

    // Refetching it is refused until it is restored.
    let refetch = format!("/api/news/{one}/refetch");
    let res = c.call(Method::POST, &refetch, None).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json()["code"], "news_ignored");

    // Ignoring again keeps it skipped; ignoring a fetched one keeps its article.
    assert_eq!(
        set_status(&c, &one, "ignored").await["article_status"],
        "skipped"
    );
    let two = id(&c.news_titled("Two").await);
    assert_eq!(
        set_status(&c, &two, "ignored").await["article_status"],
        "ok"
    );
    assert_eq!(set_status(&c, &two, "new").await["article_status"], "ok");

    // Restored: pending again, fetched by the next round.
    let v = set_status(&c, &one, "new").await;
    assert_eq!(
        (&v["status"], &v["article_status"]),
        (&json!("new"), &json!("pending"))
    );
    assert_eq!(c.fetch_articles().await, 1);
    assert_eq!(c.news_titled("One").await["article_status"], "ok");
}

#[tokio::test]
async fn ignoring_a_claimed_article_discards_the_fetch() {
    let c = Ctx::new("ignored").await;
    let feed = c.feed("/rss").await;
    c.poll(&feed).await;
    let claims = articles::claim(&c.db.conn, 3).await.expect("claim");
    assert_eq!(claims.len(), 3);
    let one = id(&c.news_titled("One").await);
    assert_eq!(
        set_status(&c, &one, "ignored").await["article_status"],
        "skipped"
    );
    let slot = c.fetcher.article_slot().await;
    for claim in &claims {
        let stored = articles::process(&c.db.conn, &c.fetcher, None, claim, &slot)
            .await
            .expect("process");
        assert_eq!(stored, claim.id.to_string() != one);
    }
    let v = c.news_titled("One").await;
    assert_eq!(v["article_status"], "skipped");
    // The lease is gone, the attempt counted stays (an ignore / restore
    // cycle never resets the cap).
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                format!(
                    "SELECT article_attempts, article_lease_until IS NULL AS free \
                 FROM news WHERE id = '{one}'"
                ),
            ))
            .await
            .expect("query")
            .expect("row");
    assert_eq!(row.try_get::<i16>("", "article_attempts").expect("n"), 1);
    assert!(row.try_get::<bool>("", "free").expect("free"));
    assert!(v["article_markdown"].is_null());
    assert_eq!(c.news_titled("Two").await["article_status"], "ok");
}

#[tokio::test]
async fn analyzing_an_ignored_item_queues_its_article() {
    let c = Ctx::new("ignored").await;
    let feed = c.feed("/rss").await;
    c.poll(&feed).await;
    let one = id(&c.news_titled("One").await);
    set_status(&c, &one, "ignored").await;
    let res = c
        .call(Method::PUT, "/api/topics/t", Some(json!({"title": "T"})))
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    let analysis = json!({"title": "A", "relevance": "low", "impact": "mixed",
        "confidence": "low", "topics": ["t"], "body": "B", "news": [&one]});
    let res = c.call(Method::PUT, "/api/analyses/a", Some(analysis)).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let v = c.news_titled("One").await;
    assert_eq!(
        (&v["status"], &v["article_status"]),
        (&json!("analyzed"), &json!("pending"))
    );
}

#[tokio::test]
async fn the_database_refuses_a_pending_article_of_an_ignored_item() {
    let c = Ctx::new("ignored").await;
    let feed = c.feed("/rss").await;
    c.poll(&feed).await;
    let res =
        c.db.conn
            .execute_unprepared("UPDATE news SET status = 'ignored'")
            .await;
    assert!(res.is_err(), "pending articles of ignored items");
}
