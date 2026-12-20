//! The claims: due feeds only, `SKIP LOCKED` between concurrent claimers,
//! the lease (database time), fairness across spaces, poll-now's lease, an
//! article's attempt limit.

use analysis::ingest::{ARTICLE_ATTEMPTS, INTERRUPTED, articles, poll};
use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement, TransactionTrait};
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

/// A pending article (refetched by the editor); its id.
async fn pending_article(c: &Ctx, n: u32) -> String {
    let url = format!("{}/article/{n}", c.srv.local);
    let res = c
        .call(
            Method::PUT,
            "/api/news",
            Some(json!({"url": url, "title": "A"})),
        )
        .await;
    let id = res.json()["id"].as_str().expect("id").to_string();
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    id
}

async fn attempts(c: &Ctx, id: &str) -> i16 {
    let sql = format!("SELECT article_attempts AS n FROM news WHERE id = '{id}'");
    c.db.conn
        .query_one(Statement::from_string(
            c.db.conn.get_database_backend(),
            sql,
        ))
        .await
        .expect("attempts")
        .expect("a row")
        .try_get("", "n")
        .expect("n")
}

#[tokio::test]
async fn an_article_claimed_without_result_fails_after_three_attempts() {
    let c = Ctx::new("attempts").await;
    let id = pending_article(&c, 1).await;
    // Each claim ends without a result (the process killed), its lease runs out.
    for n in 1..=ARTICLE_ATTEMPTS {
        let claimed = articles::claim(&c.db.conn, 10).await.expect("claim");
        assert_eq!(claimed.len(), 1, "attempt {n}");
        assert_eq!(attempts(&c, &id).await, n);
        c.expire_leases().await;
    }
    assert!(
        articles::claim(&c.db.conn, 10)
            .await
            .expect("claim")
            .is_empty()
    );
    let n = c.json(&format!("/api/news/{id}")).await;
    assert_eq!(n["article_status"], "failed");
    assert_eq!(n["article_error"], INTERRUPTED);
    assert_eq!(attempts(&c, &id).await, 0);
    assert!(
        articles::claim(&c.db.conn, 10)
            .await
            .expect("claim")
            .is_empty()
    );

    // A refetch starts over.
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(attempts(&c, &id).await, 0);
}

#[tokio::test]
async fn a_stored_article_resets_its_attempts() {
    let c = Ctx::new("attempts-ok").await;
    let id = pending_article(&c, 2).await;
    assert_eq!(
        articles::claim(&c.db.conn, 10).await.expect("claim").len(),
        1
    );
    c.expire_leases().await;
    // The second claim stores its result.
    assert_eq!(c.fetch_articles().await, 1);
    let n = c.json(&format!("/api/news/{id}")).await;
    assert_eq!(n["article_status"], "ok", "{n}");
    assert_eq!(attempts(&c, &id).await, 0);
}
