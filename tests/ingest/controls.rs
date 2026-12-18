//! Postgres refuses `\0` in `text`: feed data is stored without C0 controls,
//! and an item that still does not fit the columns is skipped, never failing
//! the rest of its batch.

use analysis::domain::news::{FeedArticle, FeedItem, service};
use chrono::Utc;
use serde_json::json;

use crate::Ctx;

#[tokio::test]
async fn controls_in_feed_data_are_dropped() {
    let c = Ctx::new("ctl").await;
    let id = c.feed("/controls").await;
    assert_eq!(
        c.poll(&id).await,
        json!({"new": 2, "duplicates": 0, "ignored": 0, "skipped": 1, "error": null})
    );
    let bad = c.news_titled("Bad title here").await;
    assert_eq!(bad["guid"], "g 8");
    assert_eq!(bad["url"], format!("{}/article/8%00x", c.srv.local));
    // An HTML description: the line break is a space.
    assert_eq!(bad["summary"], "Summary line");
    c.news_titled("Clean").await;
    assert_eq!(c.feed_view(&id).await["title"], "Ctl Feed");
    // The cleaned guid is stable: polled again, both are known.
    assert_eq!(c.poll(&id).await["duplicates"], 2);
}

fn feed_item(n: u32, title: &str, guid: &str) -> FeedItem {
    FeedItem {
        url: format!("https://x.example/{n}"),
        canonical_url: format!("https://x.example/{n}"),
        domain: "x.example".into(),
        guid: Some(guid.into()),
        title: title.into(),
        summary: String::new(),
        published_at: Utc::now(),
        article: FeedArticle::None,
        article_note: None,
    }
}

#[tokio::test]
async fn an_unfit_item_is_skipped_not_failing_the_batch() {
    let c = Ctx::new("unfit").await;
    let feed = c.feed("/rss").await;
    let feed: uuid::Uuid = feed.parse().expect("feed uuid");
    let items = vec![
        feed_item(1, "Fine", "g1"),
        feed_item(2, "Nul", "g\0"),
        feed_item(3, "", "g3"),
        feed_item(4, "Also fine", "g4"),
    ];
    let done = service::ingest(&c.db.conn, c.f.space.id, feed, items)
        .await
        .expect("ingest");
    assert_eq!((done.new, done.skipped), (2, 2));
    c.news_titled("Fine").await;
    c.news_titled("Also fine").await;
}
