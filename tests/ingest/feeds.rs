//! Feed CRUD, validation, the egress rule at save and at fetch, delete keeping
//! the news, space isolation.

use analysis::domain::feeds::{FeedInput, MAX_FEEDS, service as feeds};
use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::Ctx;
use crate::common::request::req;
use crate::common::seed::Fixture;

#[tokio::test]
async fn upsert_by_url_changes_only_the_fields_sent() {
    let c = Ctx::new("feeds").await;
    let url = c.srv.url("/rss");
    let res = c
        .call(Method::PUT, "/api/feeds", Some(json!({"url": url})))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let f = res.json();
    assert_eq!(f["title"], "");
    assert_eq!(f["poll_interval_minutes"], 60);
    assert_eq!(f["enabled"], true);
    assert_eq!(f["consecutive_failures"], 0);
    assert!(f["last_polled_at"].is_null());

    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": url, "title": "Mine", "poll_interval_minutes": 15})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let g = res.json();
    assert_eq!(g["id"], f["id"]);
    assert_eq!(g["title"], "Mine");
    assert_eq!(g["poll_interval_minutes"], 15);

    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": url, "enabled": false})),
        )
        .await;
    let g = res.json();
    assert_eq!(
        (g["title"].as_str(), g["enabled"].as_bool()),
        (Some("Mine"), Some(false))
    );

    // A title set by hand is not replaced by the feed's own.
    c.poll(f["id"].as_str().expect("id")).await;
    assert_eq!(
        c.feed_view(f["id"].as_str().expect("id")).await["title"],
        "Mine"
    );
    let list = c.json("/api/feeds").await;
    assert_eq!(list["total"], 1);
}

#[tokio::test]
async fn invalid_feeds_are_refused() {
    let c = Ctx::new("feeds").await;
    let long = format!("https://x.example/{}", "a".repeat(2048));
    for (body, field, reason) in [
        (json!({"url": "ftp://x.example/rss"}), "url", "invalid"),
        (json!({"url": "x.example/rss"}), "url", "invalid"),
        (json!({"url": "file:///etc/passwd"}), "url", "invalid"),
        (
            json!({"url": "https://u:p@x.example/rss"}),
            "url",
            "not_allowed",
        ),
        (json!({"url": long}), "url", "too_long"),
        (
            json!({"url": "https://x.example/rss", "poll_interval_minutes": 4}),
            "poll_interval_minutes",
            "out_of_range",
        ),
        (
            json!({"url": "https://x.example/rss", "poll_interval_minutes": 1441}),
            "poll_interval_minutes",
            "out_of_range",
        ),
        (
            json!({"url": "https://x.example/rss", "title": "t".repeat(501)}),
            "title",
            "too_long",
        ),
    ] {
        let res = c.call(Method::PUT, "/api/feeds", Some(body.clone())).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
        assert_eq!(res.json()["fields"][field], reason, "{body}");
    }
}

#[tokio::test]
async fn deleting_a_feed_keeps_its_news() {
    let c = Ctx::new("feeds").await;
    let id = c.feed("/atom").await;
    assert_eq!(c.poll(&id).await["new"], 2);
    let before = c.news_titled("A1").await;
    assert_eq!(before["feed_id"], id.as_str());

    let res = c
        .call(Method::DELETE, &format!("/api/feeds/{id}"), None)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let after = c.news_titled("A1").await;
    assert!(after["feed_id"].is_null(), "{after}");
    assert_eq!(after["guid"], "urn:a1");
    assert_eq!(c.news().await.len(), 2);
    let res = c
        .call(Method::DELETE, &format!("/api/feeds/{id}"), None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn private_feeds_are_refused_without_the_flag() {
    let c = Ctx::new("feeds").await;
    let strict = c.db.app_strict();
    let res = req(Method::PUT, &c.f.host(), "/api/feeds")
        .session(&c.f.editor.session)
        .json(json!({"url": c.srv.url("/rss")}))
        .send(&strict)
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["fields"]["url"], "not_allowed");
    // Ports other than 80 / 443 / 8080 / 8443, also on a public name.
    for url in ["https://news.example:6379/rss", "http://news.example:22/"] {
        let res = req(Method::PUT, &c.f.host(), "/api/feeds")
            .session(&c.f.editor.session)
            .json(json!({"url": url}))
            .send(&strict)
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{url}");
        assert_eq!(res.json()["fields"]["url"], "not_allowed");
    }

    // A name that resolves to loopback passes the save check (names are
    // checked when they resolve), but the fetch refuses it.
    let input = FeedInput {
        url: "http://localhost/rss".into(),
        title: None,
        poll_interval_minutes: None,
        enabled: None,
        articles: None,
    };
    let (feed, _) = feeds::upsert(&c.db.conn, c.f.space.id, input, false)
        .await
        .expect("a name is accepted");
    let res = req(
        Method::POST,
        &c.f.host(),
        &format!("/api/feeds/{}/poll", feed.id),
    )
    .session(&c.f.editor.session)
    .send(&strict)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json()["error"], "address not allowed");
    assert!(c.news().await.is_empty());
}

#[tokio::test]
async fn feeds_of_another_space_are_not_found() {
    let c = Ctx::new("alpha").await;
    let b = Fixture::new(&c.db.conn, "beta").await;
    let res = req(Method::PUT, &b.host(), "/api/feeds")
        .session(&b.editor.session)
        .json(json!({"url": c.srv.url("/atom")}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    let theirs = res.json()["id"].as_str().expect("id").to_string();

    assert_eq!(c.json("/api/feeds").await["total"], 0);
    for (method, path) in [
        (Method::DELETE, format!("/api/feeds/{theirs}")),
        (Method::POST, format!("/api/feeds/{theirs}/poll")),
    ] {
        let res = c.call(method, &path, None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
    }
    // The same URL is a feed of its own in each space.
    let mine = c.feed("/atom").await;
    assert_ne!(mine, theirs);
    let res = c
        .call(Method::POST, "/api/feeds/not-a-uuid/poll", None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_space_has_at_most_200_feeds() {
    let c = Ctx::new("feeds").await;
    for i in 0..MAX_FEEDS {
        let input = FeedInput {
            url: format!("https://news.example/{i}"),
            title: None,
            poll_interval_minutes: None,
            enabled: None,
            articles: None,
        };
        feeds::upsert(&c.db.conn, c.f.space.id, input, false)
            .await
            .expect("feed");
    }
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": "https://news.example/one-more"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["code"], "too_many_feeds");
    // Changing an existing one still works.
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": "https://news.example/0", "enabled": false})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
}
