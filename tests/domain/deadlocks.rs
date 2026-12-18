//! Writers that touch many rows of one table at once take them in one global
//! order, so they wait for each other but never deadlock (no `503 busy`):
//! ingests of shared entries, a feed delete against a domain-wide refetch,
//! supersede / delete churn of analyses.

use axum::http::StatusCode;
use chrono::Utc;
use sea_orm::{ConnectionTrait, DbBackend, Statement, Value};
use serde_json::json;
use uuid::Uuid;

use crate::Ctx;
use crate::common::TestResponse;

const ROUNDS: usize = 5;

async fn feed(c: &Ctx, url: &str) -> Uuid {
    let f = c.ok("/api/feeds", json!({"url": url})).await;
    f["id"].as_str().expect("feed id").parse().expect("uuid")
}

/// Two feeds listing the same 200 entries in opposite orders, ingested at
/// once: without a common insert order each holds the entries it stored first
/// and waits for the other's.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ingests_sharing_entries_in_opposite_orders_never_deadlock() {
    use analysis::domain::news::{FeedArticle, FeedItem, service};
    const SHARED: u32 = 200;
    let c = Ctx::new("dead-ingest").await;
    let space = c.f.space.id;
    for round in 0..ROUNDS {
        let f1 = feed(&c, &format!("https://a.cz/feed{round}")).await;
        let f2 = feed(&c, &format!("https://b.cz/feed{round}")).await;
        let items = |reverse: bool| {
            let mut v: Vec<FeedItem> = (0..SHARED)
                .map(|i| FeedItem {
                    url: format!("https://x.cz/{round}/{i}"),
                    canonical_url: format!("https://x.cz/{round}/{i}"),
                    domain: "x.cz".into(),
                    guid: Some(format!("g{i}")),
                    title: format!("N{i}"),
                    summary: String::new(),
                    published_at: Utc::now(),
                    article: FeedArticle::None,
                    article_note: None,
                })
                .collect();
            if reverse {
                v.reverse();
            }
            v
        };
        let (a, b) = tokio::join!(
            service::ingest(&c.db.conn, space, f1, items(false)),
            service::ingest(&c.db.conn, space, f2, items(true)),
        );
        let (a, b) = (
            a.unwrap_or_else(|e| panic!("round {round}: ingest a: {e:?}")),
            b.unwrap_or_else(|e| panic!("round {round}: ingest b: {e:?}")),
        );
        assert_eq!(a.new + b.new, SHARED, "round {round}");
        assert_eq!(a.duplicates + b.duplicates, SHARED, "round {round}");
    }
}

fn not_busy(res: &TestResponse, what: &str) {
    assert!(
        res.status != StatusCode::SERVICE_UNAVAILABLE && !res.status.is_server_error(),
        "{what}: {} {}",
        res.status,
        res.text()
    );
}

/// Deleting a feed nulls `feed_id` of its news (the FK's `SET NULL`) while a
/// domain-wide refetch updates the same rows in id order.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_a_feed_never_deadlocks_with_a_refetch() {
    let c = Ctx::new("dead-feed").await;
    let space: Value = c.f.space.id.into();
    for round in 0..ROUNDS {
        let f = feed(&c, &format!("https://x.cz/feed{round}")).await;
        let f_id: Value = f.into();
        c.db.conn
            .execute(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "INSERT INTO news (id, space_id, feed_id, guid, url, canonical_url, domain, title) \
                 SELECT gen_random_uuid(), $1, $2, 'g' || g, u, u, 'x.cz', 'N' \
                 FROM generate_series(1, 300) g, LATERAL (SELECT $3 || g AS u) x",
                [space.clone(), f_id, format!("https://x.cz/{round}/").into()],
            ))
            .await
            .expect("seed news");
        let path = format!("/api/feeds/{f}");
        let (delete, refetch) = tokio::join!(
            c.delete(&path),
            c.call(axum::http::Method::POST, "/api/sources/x.cz/refetch", None),
        );
        not_busy(&delete, "delete");
        not_busy(&refetch, "refetch");
        assert_eq!(delete.status, StatusCode::NO_CONTENT, "{}", delete.text());
    }
}

fn analysis(supersedes: Option<&str>) -> serde_json::Value {
    json!({"title": "A", "body": "B", "relevance": "low", "impact": "mixed",
           "confidence": "low", "topics": ["t"], "supersedes": supersedes})
}

/// One writer adds an edge `x → q`, one rewrites `x` without it, one deletes
/// `q` (and so nulls `x`'s edge): the rows each locks depend on the others'.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn supersede_churn_never_deadlocks() {
    let c = Ctx::new("dead-supersede").await;
    c.topic("t", None).await;
    for round in 0..ROUNDS * 4 {
        let (q, x) = (format!("q{round}"), format!("x{round}"));
        c.ok(&format!("/api/analyses/{q}"), analysis(None)).await;
        c.ok(&format!("/api/analyses/{x}"), analysis(None)).await;
        let (px, pq) = (format!("/api/analyses/{x}"), format!("/api/analyses/{q}"));
        let (set, clear, delete) = tokio::join!(
            c.put(&px, analysis(Some(&q))),
            c.put(&px, analysis(None)),
            c.delete(&pq),
        );
        for (res, what) in [(&set, "set"), (&clear, "clear"), (&delete, "delete")] {
            not_busy(res, what);
        }
        // Whatever the order, `x` never points at a deleted analysis.
        let x = c.json(&px).await;
        if delete.status == StatusCode::NO_CONTENT {
            assert_eq!(x["supersedes"], serde_json::Value::Null, "round {round}");
        }
    }
}
