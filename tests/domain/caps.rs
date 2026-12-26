//! The per-space caps of topics and tags and the per-topic cap of overview
//! pages: a new record beyond them is a 422, an existing one stays writable,
//! and parallel creates at the cap admit exactly one.

use axum::http::StatusCode;
use serde_json::json;

use crate::row_locks::{hold, one_fits, run, waits_for};
use crate::{Ctx, code};

/// 998 topics: with topic `t`, one below the cap.
const SEED_TOPICS: &str = "INSERT INTO topics (id, space_id, slug, title) \
    SELECT gen_random_uuid(), $1, 's' || g, 'S' FROM generate_series(1, 998) g";
const SEED_TAGS: &str = "INSERT INTO tags (space_id, slug, name, color) \
    SELECT $1, 's' || g, 'S', '#000000' FROM generate_series(1, 499) g";
/// 99 overview pages of topic `t`, each with its version (one statement: the
/// page → version key is deferred, the version → page one checked at its end).
const SEED_PAGES: &str = "WITH p AS ( \
    INSERT INTO pages (id, space_id, topic_id, kind, slug, title, position, summary, body, \
        version_id, version_at) \
    SELECT gen_random_uuid(), t.space_id, t.id, 'page', 'p' || g, 'P', g, 'S', 'Body', \
        gen_random_uuid(), now() \
    FROM topics t, generate_series(1, 99) g WHERE t.space_id = $1 AND t.slug = 't' \
    RETURNING id, space_id, version_id) \
    INSERT INTO page_versions (id, space_id, page_id, summary, body, author_label) \
    SELECT version_id, space_id, id, 'S', 'Body', 'seed' FROM p";

#[tokio::test]
async fn new_records_beyond_a_cap_are_refused() {
    let c = Ctx::new("caps").await;
    c.topic("t", None).await;
    run(&c.db.conn, &c, SEED_TOPICS).await;
    c.topic("last", None).await;
    let res = c.put("/api/topics/over", json!({"title": "O"})).await;
    assert_eq!(
        code(&res, StatusCode::UNPROCESSABLE_ENTITY),
        "too_many_topics"
    );
    let res = c.put("/api/topics/t", json!({"title": "T2"})).await;
    assert_eq!(
        res.status,
        StatusCode::OK,
        "an existing topic: {}",
        res.text()
    );

    run(&c.db.conn, &c, SEED_TAGS).await;
    c.tag("last").await;
    let res = c.put("/api/tags/over", json!({"name": "O"})).await;
    assert_eq!(
        code(&res, StatusCode::UNPROCESSABLE_ENTITY),
        "too_many_tags"
    );
    let res = c.put("/api/tags/last", json!({"name": "L2"})).await;
    assert_eq!(
        res.status,
        StatusCode::OK,
        "an existing tag: {}",
        res.text()
    );
    assert_eq!(c.json("/api/tags").await["total"], 500);

    run(&c.db.conn, &c, SEED_PAGES).await;
    let page = json!({"title": "P", "body": "B"});
    c.ok("/api/topics/t/overview/last", page.clone()).await;
    let res = c.put("/api/topics/t/overview/over", page.clone()).await;
    assert_eq!(
        code(&res, StatusCode::UNPROCESSABLE_ENTITY),
        "too_many_overview_pages"
    );
    // The review is not an overview page; an existing page stays writable.
    c.ok("/api/topics/t/review", json!({"body": "R"})).await;
    c.ok("/api/topics/t/overview/last", json!({"body": "B2"}))
        .await;

    // The topic detail lists every page by its summary, never the body.
    let detail = c.json("/api/topics/t").await;
    let pages = detail["pages"].as_array().expect("pages");
    assert_eq!(pages.len(), 100);
    assert!(pages.iter().all(|p| p.get("body").is_none()));
    assert_eq!(pages[0]["summary"], "S");
    assert_eq!(detail["review"]["exists"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parallel_creates_at_the_domain_caps_admit_exactly_one() {
    const PARALLEL: usize = 6;
    let c = Ctx::new("caps-lock").await;
    c.topic("t", None).await;
    run(&c.db.conn, &c, SEED_TAGS).await;
    let tags = (0..PARALLEL)
        .map(|i| (format!("/api/tags/n{i}"), json!({"name": "N"})))
        .collect();
    one_fits(&c, tags, "too_many_tags").await;

    run(&c.db.conn, &c, SEED_TOPICS).await;
    let topics = (0..PARALLEL)
        .map(|i| (format!("/api/topics/n{i}"), json!({"title": "N"})))
        .collect();
    one_fits(&c, topics, "too_many_topics").await;

    run(&c.db.conn, &c, SEED_PAGES).await;
    let pages = (0..PARALLEL)
        .map(|i| {
            (
                format!("/api/topics/t/overview/n{i}"),
                json!({"title": "N", "body": "B"}),
            )
        })
        .collect();
    one_fits(&c, pages, "too_many_overview_pages").await;
}

/// A new tag is counted under the space row's lock (as feeds and sources); a
/// change of an existing one takes only its own row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_tag_waits_for_the_space_row() {
    let c = Ctx::new("caps-space").await;
    c.tag("a").await;
    let txn = hold(&c, "SELECT 1 FROM spaces WHERE id = $1 FOR NO KEY UPDATE").await;
    let free = async {
        c.ok("/api/tags/a", json!({"name": "A2"})).await;
    };
    let res = waits_for(txn, free, c.put("/api/tags/b", json!({"name": "B"}))).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
}
