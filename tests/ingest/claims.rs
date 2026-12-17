//! The poller's claim: due feeds only, `SKIP LOCKED` between concurrent
//! claimers, the lease moving `next_poll_at`.

use analysis::ingest::poll;
use axum::http::Method;
use chrono::{Duration, Utc};
use sea_orm::TransactionTrait;
use serde_json::json;

use crate::Ctx;

#[tokio::test]
async fn concurrent_claimers_get_disjoint_feeds() {
    let c = Ctx::new("claims").await;
    let mut ids = Vec::new();
    for path in ["/rss", "/atom", "/rdf"] {
        ids.push(c.feed(path).await);
    }
    // Disabled feeds are never claimed.
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": c.srv.url("/etag"), "enabled": false})),
        )
        .await;
    assert!(res.status.is_success());

    let now = Utc::now() + Duration::seconds(1);
    let first = c.db.conn.begin().await.expect("begin");
    let a = poll::claim(&first, now, 2).await.expect("claim a");
    assert_eq!(a.len(), 2);
    // The first claimer still holds its rows: the second skips them.
    let b = poll::claim(&c.db.conn, now, 10).await.expect("claim b");
    assert_eq!(b.len(), 1);
    assert!(a.iter().all(|f| f.id != b[0].id));
    first.commit().await.expect("commit");

    let mut claimed: Vec<String> = a.iter().chain(&b).map(|f| f.id.to_string()).collect();
    claimed.sort();
    ids.sort();
    assert_eq!(claimed, ids);

    // Leased for 10 minutes: not due again before.
    assert!(
        poll::claim(&c.db.conn, now, 10)
            .await
            .expect("claim")
            .is_empty()
    );
    let leased = c.feed_view(&ids[0]).await;
    assert!(leased["next_poll_at"].as_str().is_some());
    let after = now + Duration::minutes(11);
    assert_eq!(
        poll::claim(&c.db.conn, after, 10)
            .await
            .expect("claim")
            .len(),
        3
    );
}

#[tokio::test]
async fn the_worker_round_polls_due_feeds() {
    let c = Ctx::new("claims").await;
    let id = c.feed("/atom").await;
    // Due at creation: one round polls it and schedules the next poll.
    assert_eq!(
        poll::poll_due(&c.db.conn, &c.fetcher).await.expect("round"),
        1
    );
    assert_eq!(c.news().await.len(), 2);
    let f = c.feed_view(&id).await;
    assert_eq!(f["title"], "Atom News");
    assert_eq!(
        poll::poll_due(&c.db.conn, &c.fetcher).await.expect("round"),
        0
    );
}
