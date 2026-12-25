//! Polling: the formats, conditional GET, redirects, failures with backoff,
//! the size and time limits, dedup and the ignore rule.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use analysis::ingest::fetch::Timeouts;
use analysis::ingest::{Fetcher, poll};

use axum::http::{Method, StatusCode};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::Ctx;

fn time(v: &Value) -> DateTime<Utc> {
    v.as_str()
        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
        .map(|t| t.with_timezone(&Utc))
        .unwrap_or_else(|| panic!("not a time: {v}"))
}

/// `next_poll_at - last_polled_at` in minutes.
fn scheduled_in(feed: &Value) -> i64 {
    (time(&feed["next_poll_at"]) - time(&feed["last_polled_at"])).num_minutes()
}

#[tokio::test]
async fn rss_atom_and_rss1_feeds() {
    let c = Ctx::new("poll").await;
    let rss = c.feed("/rss").await;
    let res = c.poll(&rss).await;
    assert_eq!(
        res,
        json!({"new": 3, "duplicates": 0, "ignored": 0, "skipped": 0, "error": null})
    );
    let one = c.news_titled("One").await;
    assert_eq!(one["feed_id"], rss.as_str());
    assert_eq!(one["guid"], "g1");
    assert_eq!(one["status"], "new");
    assert_eq!(one["article_status"], "pending");
    assert_eq!(one["summary"], "About One");
    assert_eq!(one["domain"], "localhost");
    assert_eq!(one["published_at"], "2026-12-01T10:00:00Z");
    let f = c.feed_view(&rss).await;
    assert_eq!(f["title"], "Local News");
    assert!(f["last_error"].is_null());
    assert_eq!(scheduled_in(&f), 60);

    // Polled again: every item is known.
    assert_eq!(c.poll(&rss).await["duplicates"], 3);

    let atom = c.feed("/atom").await;
    assert_eq!(c.poll(&atom).await["new"], 2);
    assert_eq!(c.news_titled("A1").await["summary"], "S");
    assert_eq!(c.feed_view(&atom).await["title"], "Atom News");
    let rdf = c.feed("/rdf").await;
    assert_eq!(c.poll(&rdf).await["new"], 1);
    let r1 = c.news_titled("R1").await;
    assert_eq!(r1["url"], "https://rdf.example/1");
    assert!(r1["guid"].is_null());
    assert_eq!(c.news().await.len(), 6);
}

#[tokio::test]
async fn conditional_get_answers_not_modified() {
    let c = Ctx::new("poll").await;
    let id = c.feed("/etag").await;
    assert_eq!(c.poll(&id).await["new"], 1);
    let res = c.poll(&id).await;
    assert_eq!(
        res,
        json!({"new": 0, "duplicates": 0, "ignored": 0, "skipped": 0, "error": null})
    );
    assert_eq!(c.srv.knobs.not_modified.load(Ordering::Relaxed), 1);
    let f = c.feed_view(&id).await;
    assert!(f["last_error"].is_null());
    assert_eq!(scheduled_in(&f), 60);
}

#[tokio::test]
async fn redirects_are_followed_up_to_five() {
    let c = Ctx::new("poll").await;
    let ok = c.feed("/redirect/4").await;
    assert_eq!(c.poll(&ok).await["new"], 2);
    let too_many = c.feed("/redirect/5").await;
    let res = c.poll(&too_many).await;
    assert_eq!(
        res["error"],
        "redirect refused (more than 5, or a target not allowed)"
    );
}

#[tokio::test]
async fn failures_back_off_and_a_success_resets() {
    let c = Ctx::new("poll").await;
    c.srv.knobs.failing.store(true, Ordering::Relaxed);
    let id = c.feed("/flaky").await;
    assert_eq!(c.poll(&id).await["error"], "HTTP 500");
    let f = c.feed_view(&id).await;
    assert_eq!(f["last_error"], "HTTP 500");
    assert_eq!(f["consecutive_failures"], 1);
    assert_eq!(f["last_error_at"], f["last_polled_at"]);
    assert_eq!(scheduled_in(&f), 120);

    c.poll(&id).await;
    let f = c.feed_view(&id).await;
    assert_eq!(f["consecutive_failures"], 2);
    assert_eq!(scheduled_in(&f), 240);

    for _ in 0..4 {
        c.poll(&id).await;
    }
    let f = c.feed_view(&id).await;
    assert_eq!(f["consecutive_failures"], 6);
    assert_eq!(scheduled_in(&f), 24 * 60);

    c.srv.knobs.failing.store(false, Ordering::Relaxed);
    assert_eq!(c.poll(&id).await["new"], 2);
    let f = c.feed_view(&id).await;
    assert_eq!(f["consecutive_failures"], 0);
    assert!(f["last_error"].is_null() && f["last_error_at"].is_null());
    assert_eq!(scheduled_in(&f), 60);
}

#[tokio::test]
async fn size_limits_apply_after_decompression() {
    let c = Ctx::new("poll").await;
    for path in ["/big", "/bomb"] {
        let id = c.feed(path).await;
        assert_eq!(
            c.poll(&id).await["error"],
            "response larger than 5 MiB",
            "{path}"
        );
    }
    let garbage = c.feed("/article/1").await;
    assert_eq!(
        c.poll(&garbage).await["error"],
        "not a valid RSS / Atom feed"
    );
    let missing = c.feed("/nope").await;
    assert_eq!(c.poll(&missing).await["error"], "HTTP 404");
    let refused = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": "http://127.0.0.1:1/rss"})),
        )
        .await;
    let id = refused.json()["id"].as_str().expect("id").to_string();
    assert_eq!(c.poll(&id).await["error"], "connection failed");
}

#[tokio::test]
async fn an_entry_bomb_is_refused_and_backs_off() {
    let c = Ctx::new("poll").await;
    let id = c.feed("/entry-bomb").await;
    let start = Instant::now();
    let res = c.poll(&id).await;
    assert_eq!(res["error"], analysis::ingest::parse::TOO_MANY_NODES);
    assert!(
        start.elapsed() < Duration::from_secs(10),
        "{:?}",
        start.elapsed()
    );
    let f = c.feed_view(&id).await;
    assert_eq!(f["last_error"], analysis::ingest::parse::TOO_MANY_NODES);
    assert_eq!(f["consecutive_failures"], 1);
    assert_eq!(f["enabled"], true);
    assert_eq!(scheduled_in(&f), 120);
    assert!(c.news().await.is_empty());
}

#[tokio::test]
async fn a_slow_feed_times_out() {
    let c = Ctx::new("poll").await;
    let id = c.feed("/slow").await;
    let timeouts = Timeouts {
        feed: Duration::from_secs(1),
        ..Timeouts::default()
    };
    let fetcher = Fetcher::with_timeouts(true, timeouts).expect("fetcher");
    let start = Instant::now();
    let id = id.parse().expect("uuid");
    let res = poll::poll_now(&c.db.conn, &fetcher, c.f.space.id, id)
        .await
        .expect("poll");
    assert_eq!(res.error.as_deref(), Some("timed out"));
    assert!(start.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn dedup_by_guid_and_by_canonical_url_across_feeds() {
    let c = Ctx::new("poll").await;
    let a = c.feed("/shared/a").await;
    let b = c.feed("/shared/b").await;
    assert_eq!(c.poll(&a).await["new"], 2);
    let res = c.poll(&b).await;
    assert_eq!(
        (res["new"].as_u64(), res["duplicates"].as_u64()),
        (Some(1), Some(1))
    );
    let story = c.news_titled("Story").await;
    assert_eq!(story["feed_id"], a.as_str());
    assert_eq!(story["canonical_url"], "https://news.example/story");

    // Same GUID under a new link: still the same item.
    let moving = c.feed("/moving").await;
    assert_eq!(c.poll(&moving).await["new"], 1);
    c.srv.knobs.moving.store(1, Ordering::Relaxed);
    let res = c.poll(&moving).await;
    assert_eq!(
        (res["new"].as_u64(), res["duplicates"].as_u64()),
        (Some(0), Some(1))
    );
    assert_eq!(c.news_titled("M").await["url"], "https://moving.example/0");

    assert_eq!(c.news().await.len(), 4);
}

#[tokio::test]
async fn ignored_domains_are_stored_ignored_without_an_article() {
    let c = Ctx::new("poll").await;
    let res = c
        .call(
            Method::PUT,
            "/api/sources/ignored.example",
            Some(json!({"relevance": "ignore"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    let id = c.feed("/ignore").await;
    let res = c.poll(&id).await;
    assert_eq!(
        (res["new"].as_u64(), res["ignored"].as_u64()),
        (Some(1), Some(1))
    );
    let ignored = c.news_titled("Ignored").await;
    assert_eq!(ignored["status"], "ignored");
    assert_eq!(ignored["article_status"], "none");
    assert_eq!(c.news_titled("Kept").await["article_status"], "pending");

    assert_eq!(c.fetch_articles().await, 1);
    assert_eq!(c.srv.knobs.article_hits.load(Ordering::Relaxed), 1);
    assert_eq!(c.news_titled("Ignored").await["article_status"], "none");

    // Refetching an ignored item is refused.
    let path = format!("/api/news/{}/refetch", ignored["id"].as_str().expect("id"));
    let res = c.call(Method::POST, &path, None).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json()["code"], "news_ignored");
}

#[tokio::test]
async fn triage_lists_new_news_oldest_first() {
    let c = Ctx::new("poll").await;
    let id = c.feed("/rss").await;
    c.poll(&id).await;
    let titles = |v: Value| -> Vec<String> {
        v["items"]
            .as_array()
            .expect("items")
            .iter()
            .map(|n| n["title"].as_str().unwrap_or_default().to_string())
            .collect()
    };
    let asc = c.json("/api/news?status=new&sort=published_asc").await;
    assert_eq!(titles(asc), ["One", "Two", "Three"]);
    let desc = c.json("/api/news?status=new").await;
    assert_eq!(titles(desc), ["Three", "Two", "One"]);
    assert_eq!(c.json("/api/work-queue").await["new_news"], 3);
    let res = c.call(Method::GET, "/api/news?sort=newest", None).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
}
