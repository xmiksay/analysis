//! Concurrency by row locks and unique keys (no advisory locks): writes of
//! different rows wait for each other only on the space row of a space-wide
//! rule, a held row blocks only its own writers, same-key upserts converge on one row, and the space-wide rules
//! (caps, the topic tree, the supersede graph) hold under parallel writers.

use std::collections::HashSet;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use futures::future::join_all;
use sea_orm::{
    ConnectionTrait, DatabaseTransaction, DbBackend, Statement, TransactionTrait, Value,
};
use serde_json::{Value as Json, json};

use crate::common::TestResponse;
use crate::{Ctx, field};

const PARALLEL: usize = 6;

/// A transaction of its own that ran `sql` (`$1` = the space id) and stays open.
pub(crate) async fn hold(c: &Ctx, sql: &str) -> DatabaseTransaction {
    let txn = c.db.conn.begin().await.expect("begin");
    run(&txn, c, sql).await;
    txn
}

pub(crate) async fn run(db: &impl ConnectionTrait, c: &Ctx, sql: &str) {
    let space: Value = c.f.space.id.into();
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        sql,
        [space],
    ))
    .await
    .unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// Runs `waiting` while `txn` holds its locks: `free` must finish meanwhile
/// (within a timeout), then `txn` commits; `waiting` must finish only after.
pub(crate) async fn waits_for<T>(
    txn: DatabaseTransaction,
    free: impl Future<Output = ()>,
    waiting: impl Future<Output = T>,
) -> T {
    let released = AtomicBool::new(false);
    let (out, ()) = tokio::join!(
        async {
            let out = waiting.await;
            assert!(released.load(Ordering::SeqCst), "did not wait for the lock");
            out
        },
        async {
            tokio::time::timeout(Duration::from_secs(10), free)
                .await
                .expect("a write waited for a lock it does not need");
            tokio::time::sleep(Duration::from_millis(300)).await;
            released.store(true, Ordering::SeqCst);
            txn.commit().await.expect("release");
        },
    );
    out
}

fn status_is(res: &TestResponse, expected: StatusCode) {
    assert_eq!(res.status, expected, "{}", res.text());
}

/// `PARALLEL` concurrent `PUT path` with `body`: exactly one creates (201), the
/// others replace (200).
async fn same_key(c: &Ctx, path: &str, body: Json) -> Vec<TestResponse> {
    let all = join_all((0..PARALLEL).map(|_| c.put(path, body.clone()))).await;
    let created = all
        .iter()
        .filter(|r| r.status == StatusCode::CREATED)
        .count();
    let replaced = all.iter().filter(|r| r.status == StatusCode::OK).count();
    let texts: Vec<String> = all
        .iter()
        .map(|r| format!("{} {}", r.status, r.text()))
        .collect();
    assert_eq!(
        (created, replaced),
        (1, PARALLEL - 1),
        "PUT {path}: {texts:?}"
    );
    all
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_held_tag_row_blocks_only_its_own_writers() {
    let c = Ctx::new("lock-tag").await;
    c.tag("a").await;
    let txn = hold(
        &c,
        "SELECT 1 FROM tags WHERE space_id = $1 AND slug = 'a' FOR NO KEY UPDATE",
    )
    .await;
    let free = async {
        status_is(
            &c.put("/api/tags/b", json!({"name": "B"})).await,
            StatusCode::CREATED,
        );
        status_is(&c.delete("/api/tags/b").await, StatusCode::NO_CONTENT);
    };
    let a = waits_for(txn, free, c.put("/api/tags/a", json!({"name": "A2"}))).await;
    status_is(&a, StatusCode::OK);
    assert_eq!(a.json()["name"], "A2");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_space_row_lock_holds_only_the_space_wide_rules() {
    let c = Ctx::new("lock-space").await;
    c.topic("t", None).await;
    let news = c.news("https://x.cz/1", "N").await;
    c.ok("/api/sources/x.cz", json!({"relevance": "low"})).await;
    let txn = hold(&c, "SELECT 1 FROM spaces WHERE id = $1 FOR NO KEY UPDATE").await;
    // Inserts check their foreign key to the space with `KEY SHARE`: no wait.
    let free = async {
        c.news("https://x.cz/2", "N2").await;
        c.ok(
            &format!("/api/news/{news}/topics"),
            json!({"topics": ["t"]}),
        )
        .await;
        c.ok(
            "/api/topics/t/overview/p",
            json!({"title": "P", "body": "B"}),
        )
        .await;
        c.ok("/api/sources/x.cz", json!({"relevance": "high"}))
            .await;
    };
    // A new topic: the tree rules are space-wide.
    let topic = waits_for(txn, free, c.put("/api/topics/u", json!({"title": "U"}))).await;
    status_is(&topic, StatusCode::CREATED);

    // A new feed / source: the caps are counted under the space row's lock.
    let txn = hold(&c, "SELECT 1 FROM spaces WHERE id = $1 FOR NO KEY UPDATE").await;
    let feed = c.put("/api/feeds", json!({"url": "https://x.cz/feed"}));
    status_is(&waits_for(txn, async {}, feed).await, StatusCode::CREATED);
    let txn = hold(&c, "SELECT 1 FROM spaces WHERE id = $1 FOR NO KEY UPDATE").await;
    let source = c.put("/api/sources/y.cz", json!({}));
    status_is(&waits_for(txn, async {}, source).await, StatusCode::CREATED);
    // Every analysis write: the supersede graph is space-wide.
    let txn = hold(&c, "SELECT 1 FROM spaces WHERE id = $1 FOR NO KEY UPDATE").await;
    let body = json!({"title": "A", "body": "B", "relevance": "low", "impact": "mixed",
                      "confidence": "low", "topics": ["t"], "news": [&news]});
    let analysis = c.put("/api/analyses/a", body);
    status_is(
        &waits_for(txn, async {}, analysis).await,
        StatusCode::CREATED,
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn same_key_upserts_converge_on_one_row() {
    let c = Ctx::new("lock-same").await;
    c.topic("t", None).await;
    same_key(&c, "/api/tags/x", json!({"name": "X"})).await;
    assert_eq!(c.json("/api/tags").await["total"], 1);

    let all = same_key(
        &c,
        "/api/news",
        json!({"url": "https://x.cz/a", "title": "N"}),
    )
    .await;
    let ids: HashSet<String> = all.iter().map(|r| r.json()["id"].to_string()).collect();
    assert_eq!(ids.len(), 1, "one item: {ids:?}");

    let body = json!({"title": "A", "body": "B", "relevance": "low", "impact": "mixed",
                      "confidence": "low", "topics": ["t"]});
    same_key(&c, "/api/analyses/a", body).await;
    same_key(
        &c,
        "/api/topics/t/overview/p",
        json!({"title": "P", "body": "B"}),
    )
    .await;
    same_key(&c, "/api/topics/t/review", json!({"body": "R"})).await;
    same_key(&c, "/api/topics/u", json!({"title": "U"})).await;
    same_key(&c, "/api/feeds", json!({"url": "https://x.cz/feed"})).await;
    same_key(&c, "/api/sources/x.cz", json!({"relevance": "high"})).await;
    let skill = json!({"name": "S", "description": "D", "body": "B"});
    same_key(&c, "/api/skills/s", skill).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deleting_a_topic_never_leaves_a_link_to_it() {
    let c = Ctx::new("lock-topic").await;
    c.topic("keep", None).await;
    for i in 0..8 {
        let slug = format!("t{i}");
        c.topic(&slug, None).await;
        let news = c.news(&format!("https://x.cz/{i}"), "N").await;
        let body = json!({"title": "A", "body": "B", "relevance": "low", "impact": "mixed",
                          "confidence": "low", "topics": ["keep", &slug]});
        let paths = [
            format!("/api/topics/{slug}"),
            format!("/api/news/{news}/topics"),
            format!("/api/analyses/a{i}"),
        ];
        let (delete, link, analysis) = tokio::join!(
            c.delete(&paths[0]),
            c.put(&paths[1], json!({"topics": [&slug]})),
            c.put(&paths[2], body),
        );
        status_is(&delete, StatusCode::NO_CONTENT);
        for (res, ok) in [(&link, StatusCode::OK), (&analysis, StatusCode::CREATED)] {
            if res.status != ok {
                assert_eq!(field(res, "topics"), "unknown", "{}", res.text());
            }
        }
        let n = c.json(&format!("/api/news/{news}")).await;
        assert_eq!(n["topics"], json!([]), "round {i}");
        if analysis.status == StatusCode::CREATED {
            let a = c.json(&format!("/api/analyses/a{i}")).await;
            assert_eq!(a["topics"], json!(["keep"]), "round {i}");
        }
    }
}

/// One of two conflicting writes succeeds (200), the other is a 409 `code`.
fn one_wins(x: &TestResponse, y: &TestResponse, code: &str) {
    let (won, lost) = if x.status == StatusCode::CONFLICT {
        (y, x)
    } else {
        (x, y)
    };
    status_is(won, StatusCode::OK);
    status_is(lost, StatusCode::CONFLICT);
    assert_eq!(lost.json()["code"], code);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_moves_never_build_a_cycle() {
    let c = Ctx::new("lock-cycle").await;
    for i in 0..8 {
        let (a, b) = (format!("a{i}"), format!("b{i}"));
        c.topic(&a, None).await;
        c.topic(&b, None).await;
        let paths = [format!("/api/topics/{a}"), format!("/api/topics/{b}")];
        let (x, y) = tokio::join!(
            c.put(&paths[0], json!({"title": "A", "parent": &b})),
            c.put(&paths[1], json!({"title": "B", "parent": &a})),
        );
        one_wins(&x, &y, "topic_cycle");
    }
    let body = |sup: &str| {
        json!({"title": "A", "body": "B", "relevance": "low", "impact": "mixed",
               "confidence": "low", "topics": ["a0"], "supersedes": sup})
    };
    for i in 0..8 {
        let (a, b) = (format!("x{i}"), format!("y{i}"));
        c.analysis(&a, &["a0"], json!({})).await;
        c.analysis(&b, &["a0"], json!({})).await;
        let paths = [format!("/api/analyses/{a}"), format!("/api/analyses/{b}")];
        let (x, y) = tokio::join!(c.put(&paths[0], body(&b)), c.put(&paths[1], body(&a)));
        one_wins(&x, &y, "supersede_cycle");
    }
}

/// `PARALLEL` creates at one below `cap`: exactly one fits.
pub(crate) async fn one_fits(c: &Ctx, paths: Vec<(String, Json)>, code: &str) {
    let all = join_all(paths.iter().map(|(p, b)| c.put(p, b.clone()))).await;
    let created = all
        .iter()
        .filter(|r| r.status == StatusCode::CREATED)
        .count();
    assert_eq!(
        created,
        1,
        "{:?}",
        all.iter().map(TestResponse::text).collect::<Vec<_>>()
    );
    for res in all.iter().filter(|r| r.status != StatusCode::CREATED) {
        assert_eq!(
            res.status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            res.text()
        );
        assert_eq!(res.json()["code"], code);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_creates_at_a_cap_admit_exactly_one() {
    let c = Ctx::new("lock-caps").await;
    run(
        &c.db.conn,
        &c,
        "INSERT INTO feeds (id, space_id, url) SELECT gen_random_uuid(), $1, \
         'https://f' || g || '.cz/feed' FROM generate_series(1, 199) g",
    )
    .await;
    let feeds = (0..PARALLEL)
        .map(|i| {
            (
                "/api/feeds".to_string(),
                json!({"url": format!("https://n{i}.cz/feed")}),
            )
        })
        .collect();
    one_fits(&c, feeds, "too_many_feeds").await;

    run(
        &c.db.conn,
        &c,
        "INSERT INTO sources (space_id, domain, relevance) \
         SELECT $1, 'd' || g || '.cz', 'normal' FROM generate_series(1, 499) g",
    )
    .await;
    let sources = (0..PARALLEL)
        .map(|i| (format!("/api/sources/n{i}.cz"), json!({})))
        .collect();
    one_fits(&c, sources, "too_many_sources").await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_page_writes_get_sequential_versions() {
    let c = Ctx::new("lock-page").await;
    c.topic("t", None).await;
    let path = "/api/topics/t/overview/p";
    let all = join_all((0..PARALLEL).map(|i| {
        c.put(
            path,
            json!({"title": "P", "summary": format!("S{i}"), "body": format!("B{i}")}),
        )
    }))
    .await;
    let created = all
        .iter()
        .filter(|r| r.status == StatusCode::CREATED)
        .count();
    assert_eq!(created, 1);
    assert!(all.iter().all(|r| r.status.is_success()));
    let versions = c.json(&format!("{path}/versions?limit=100")).await;
    let items = versions["items"].as_array().expect("items");
    assert_eq!(items.len(), PARALLEL, "one version per write");
    let ids: HashSet<&str> = items.iter().filter_map(|v| v["id"].as_str()).collect();
    assert_eq!(ids.len(), PARALLEL, "no duplicate version");
    let at: Vec<DateTime<Utc>> = items
        .iter()
        .map(|v| {
            v["created_at"]
                .as_str()
                .expect("created_at")
                .parse()
                .expect("time")
        })
        .collect();
    assert!(
        at.windows(2).all(|w| w[0] > w[1]),
        "strictly sequential: {at:?}"
    );
    assert_eq!(items[0]["current"], true, "the last write is current");
    let page = c.json(path).await;
    assert_eq!(page["summary"], items[0]["summary"]);
}

/// Two ingests of the same entries at once (the unique keys decide, no lock):
/// each entry is stored once, the loser counts it a duplicate.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_ingests_store_each_entry_once() {
    use analysis::domain::news::{FeedArticle, FeedItem, service};
    let c = Ctx::new("lock-ingest").await;
    let feed = c
        .ok("/api/feeds", json!({"url": "https://x.cz/feed"}))
        .await;
    let feed_id = feed["id"].as_str().expect("feed id").parse().expect("uuid");
    let items = || {
        (0..10)
            .map(|i| FeedItem {
                url: format!("https://x.cz/{i}"),
                canonical_url: format!("https://x.cz/{i}"),
                domain: "x.cz".into(),
                guid: Some(format!("g{i}")),
                title: format!("N{i}"),
                summary: String::new(),
                published_at: Utc::now(),
                article: FeedArticle::None,
                article_note: None,
            })
            .collect::<Vec<_>>()
    };
    let space = c.f.space.id;
    let (a, b) = tokio::join!(
        service::ingest(&c.db.conn, space, feed_id, items()),
        service::ingest(&c.db.conn, space, feed_id, items()),
    );
    let (a, b) = (a.expect("ingest a"), b.expect("ingest b"));
    assert_eq!((a.new + b.new, a.duplicates + b.duplicates), (10, 10));
    assert_eq!(c.json("/api/news?limit=100").await["total"], 10);
}
