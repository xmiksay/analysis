//! The claims: due feeds only, `SKIP LOCKED` between concurrent claimers,
//! the lease (database time), fairness across spaces, poll-now's lease.

use analysis::ingest::{articles, poll};
use axum::http::{Method, StatusCode};
use sea_orm::TransactionTrait;
use serde_json::json;

use crate::Ctx;
use crate::common::request::req;
use crate::common::seed::Fixture;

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

    let first = c.db.conn.begin().await.expect("begin");
    let a = poll::claim(&first, 2).await.expect("claim a");
    assert_eq!(a.len(), 2);
    // The first claimer still holds its rows: the second skips them.
    let b = poll::claim(&c.db.conn, 10).await.expect("claim b");
    assert_eq!(b.len(), 1);
    assert!(a.iter().all(|f| f.id != b[0].id));
    first.commit().await.expect("commit");

    let mut claimed: Vec<String> = a.iter().chain(&b).map(|f| f.id.to_string()).collect();
    claimed.sort();
    ids.sort();
    assert_eq!(claimed, ids);

    // Leased: not claimed again, also when an interval change makes it due.
    assert!(poll::claim(&c.db.conn, 10).await.expect("claim").is_empty());
    let url = c.srv.url("/rss");
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": url, "poll_interval_minutes": 5})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(poll::claim(&c.db.conn, 10).await.expect("claim").is_empty());
    // A leased feed is not polled now either.
    let res = c
        .call(Method::POST, &format!("/api/feeds/{}/poll", ids[0]), None)
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json()["code"], "poll_in_progress");

    c.expire_leases().await;
    assert_eq!(poll::claim(&c.db.conn, 10).await.expect("claim").len(), 3);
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
    // The recorded poll released its lease: poll-now works.
    c.poll(&id).await;
}

#[tokio::test]
async fn a_busy_space_does_not_starve_another() {
    let c = Ctx::new("busy").await;
    for i in 0..5 {
        c.feed(&format!("/rss?n={i}")).await;
    }
    let b = Fixture::new(&c.db.conn, "quiet").await;
    let res = req(Method::PUT, &b.host(), "/api/feeds")
        .session(&b.editor.session)
        .json(json!({"url": c.srv.url("/atom")}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED);

    // The busy space's feeds are older, but one in progress puts the quiet
    // space's single feed first.
    let first = poll::claim(&c.db.conn, 1).await.expect("claim");
    assert_eq!(first[0].space_id, c.f.space.id);
    let second = poll::claim(&c.db.conn, 1).await.expect("claim");
    assert_eq!(second[0].space_id, b.space.id);
    c.expire_leases().await;
    // One claim of several takes a turn per space.
    let batch = poll::claim(&c.db.conn, 2).await.expect("claim");
    assert!(batch.iter().any(|f| f.space_id == b.space.id), "{batch:?}");

    // Articles alike: three pending in the busy space, then one in the quiet one.
    let rss = c.feed("/rss").await;
    c.expire_leases().await;
    assert_eq!(c.poll(&rss).await["new"], 3);
    let res = req(Method::PUT, &b.host(), "/api/news")
        .session(&b.editor.session)
        .json(json!({"url": format!("{}/article/9", c.srv.local), "title": "Q"}))
        .send(&c.app)
        .await;
    let id = res.json()["id"].as_str().expect("id").to_string();
    let res = req(Method::POST, &b.host(), &format!("/api/news/{id}/refetch"))
        .session(&b.editor.session)
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let first = articles::claim(&c.db.conn, 1).await.expect("claim");
    assert_eq!(first[0].space_id, c.f.space.id);
    let second = articles::claim(&c.db.conn, 1).await.expect("claim");
    assert_eq!(second[0].space_id, b.space.id);
}
