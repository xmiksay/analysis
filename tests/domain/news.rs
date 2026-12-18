//! News: upsert by canonical URL, the ignore rule, triage, status changes, filters.

use axum::http::{Method, StatusCode};
use sea_orm::ConnectionTrait;
use serde_json::json;

use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::{Ctx, code, field, keys};

#[tokio::test]
async fn upsert_dedups_by_canonical_url() {
    let c = Ctx::new("news").await;
    let res = c
        .put(
            "/api/news",
            json!({"url": "https://WWW.hn.cz/a?utm_source=x&id=1#top", "title": "První",
                   "summary": "Shrnutí", "published_at": "2026-12-01T10:00:00Z"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let first = res.json();
    assert_eq!(first["canonical_url"], "https://hn.cz/a?id=1", "no `www.`");
    assert_eq!(first["domain"], "hn.cz");
    assert_eq!(first["status"], "new");
    assert_eq!(first["article_status"], "none");
    assert_eq!(first["feed_id"], serde_json::Value::Null);

    let res = c
        .put(
            "/api/news",
            json!({"url": "https://www.hn.cz/a?id=1&fbclid=abc", "title": "Second",
                   "article_markdown": "# Article"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let second = res.json();
    assert_eq!(second["id"], first["id"]);
    assert_eq!(second["title"], "Second");
    assert_eq!(second["article_status"], "ok");
    assert_eq!(second["article_markdown"], "# Article");
    assert_eq!(
        second["published_at"], first["published_at"],
        "kept when omitted"
    );
    let bare = c
        .ok(
            "/api/news",
            json!({"url": "https://hn.cz/a?id=1", "title": "Bare"}),
        )
        .await;
    assert_eq!(
        bare["id"], first["id"],
        "`www.x.cz/a` and `x.cz/a` are one item"
    );

    for (body, name, reason) in [
        (
            json!({"url": "ftp://x.cz/a", "title": "T"}),
            "url",
            "invalid",
        ),
        (
            json!({"url": "https://10.0.0.1/a", "title": "T"}),
            "url",
            "invalid",
        ),
        (
            json!({"url": "https://x.cz/a", "title": ""}),
            "title",
            "required",
        ),
        (
            json!({"url": format!("https://x.cz/{}", "a".repeat(2048)), "title": "T"}),
            "url",
            "too_long",
        ),
        (
            json!({"url": "https://x.cz/g", "title": "T", "guid": "g".repeat(1025)}),
            "guid",
            "too_long",
        ),
        (
            json!({"url": "https://x.cz/t", "title": "t".repeat(501)}),
            "title",
            "too_long",
        ),
    ] {
        assert_eq!(field(&c.put("/api/news", body).await, name), reason);
    }
    let id = first["id"].as_str().expect("id");
    assert_eq!(
        c.delete(&format!("/api/news/{id}")).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.get(&format!("/api/news/{id}")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.get("/api/news/not-a-uuid").await.status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn ignore_rule_triage_and_restore() {
    let c = Ctx::new("triage").await;
    c.topic("markets", None).await;
    c.topic("nvidia", Some("markets")).await;
    c.ok("/api/sources/spam.cz", json!({"relevance": "ignore"}))
        .await;

    let spam = c
        .ok(
            "/api/news",
            json!({"url": "https://www.spam.cz/1", "title": "Spam"}),
        )
        .await;
    assert_eq!(spam["status"], "ignored");
    let spam_id = spam["id"].as_str().expect("id");
    // Exact domain only: a subdomain of an ignored source is not ignored.
    let sub = c.news("https://x.spam.cz/1", "Sub").await;
    assert_eq!(c.json(&format!("/api/news/{sub}")).await["status"], "new");
    let hn = c.news("https://hn.cz/gpu", "GPU").await;
    assert_eq!(c.json(&format!("/api/news/{hn}")).await["status"], "new");

    let restored = c
        .ok(
            &format!("/api/news/{spam_id}/status"),
            json!({"status": "new"}),
        )
        .await;
    assert_eq!(restored["status"], "new");
    // Restored, but its source is still ignored: never fetched.
    let res = c
        .call(Method::POST, &format!("/api/news/{spam_id}/refetch"), None)
        .await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "fetch_disabled");
    let res = c
        .put(
            &format!("/api/news/{spam_id}/status"),
            json!({"status": "new"}),
        )
        .await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "news_not_ignored");
    let res = c
        .put(
            &format!("/api/news/{spam_id}/status"),
            json!({"status": "analyzed"}),
        )
        .await;
    assert_eq!(field(&res, "status"), "invalid");

    let triaged = c
        .ok(
            &format!("/api/news/{hn}/topics"),
            json!({"topics": ["nvidia", "nvidia"]}),
        )
        .await;
    assert_eq!(triaged["status"], "triaged");
    assert_eq!(triaged["topics"], json!(["nvidia"]));
    let res = c
        .put(
            &format!("/api/news/{hn}/topics"),
            json!({"topics": ["nope"]}),
        )
        .await;
    assert_eq!(field(&res, "topics"), "unknown");
    // A topic of another space is unknown here, exactly like a missing one.
    c.foreign_topic("triage-other", "foreign").await;
    let res = c
        .put(
            &format!("/api/news/{hn}/topics"),
            json!({"topics": ["foreign"]}),
        )
        .await;
    assert_eq!(field(&res, "topics"), "unknown");
    let many: Vec<String> = (0..101).map(|i| format!("t{i}")).collect();
    let res = c
        .put(&format!("/api/news/{hn}/topics"), json!({"topics": many}))
        .await;
    assert_eq!(field(&res, "topics"), "too_many");

    // Ignoring a triaged item and restoring it lands on `triaged` (it has topics).
    c.ok(
        &format!("/api/news/{hn}/status"),
        json!({"status": "ignored"}),
    )
    .await;
    let back = c
        .ok(&format!("/api/news/{hn}/status"), json!({"status": "new"}))
        .await;
    assert_eq!(back["status"], "triaged");

    // Linked to an analysis → analyzed, which cannot be ignored.
    c.analysis("gpu", &["nvidia"], json!({"news": [hn]})).await;
    let res = c
        .put(
            &format!("/api/news/{hn}/status"),
            json!({"status": "ignored"}),
        )
        .await;
    assert_eq!(code(&res, StatusCode::CONFLICT), "news_analyzed");
}

#[tokio::test]
async fn list_filters() {
    let c = Ctx::new("newslist").await;
    c.topic("markets", None).await;
    c.topic("nvidia", Some("markets")).await;
    let old = c
        .ok(
            "/api/news",
            json!({"url": "https://a.cz/old", "title": "Stará zpráva o čipech",
                   "published_at": "2026-01-01T00:00:00Z"}),
        )
        .await;
    let new = c
        .ok(
            "/api/news",
            json!({"url": "https://b.cz/new", "title": "Nová zpráva",
                   "summary": "Grafické karty", "published_at": "2026-12-01T00:00:00Z"}),
        )
        .await;
    let (old_id, new_id) = (
        old["id"].as_str().expect("id"),
        new["id"].as_str().expect("id"),
    );
    c.ok(
        &format!("/api/news/{old_id}/topics"),
        json!({"topics": ["nvidia"]}),
    )
    .await;

    let all = c.json("/api/news").await;
    assert_eq!(keys(&all, "id"), [new_id, old_id], "newest first");
    assert!(all["items"][0].get("article_markdown").is_none());
    assert_eq!(
        keys(&c.json("/api/news?status=triaged").await, "id"),
        [old_id]
    );
    assert_eq!(
        keys(&c.json("/api/news?topic=markets").await, "id"),
        [old_id],
        "descendants"
    );
    assert_eq!(
        c.json("/api/news?topic=markets").await["items"][0]["topics"],
        json!(["nvidia"])
    );
    assert_eq!(
        keys(&c.json("/api/news?since=2026-06-01T00:00:00Z").await, "id"),
        [new_id]
    );
    assert_eq!(
        keys(&c.json("/api/news?until=2026-06-01T00:00:00Z").await, "id"),
        [old_id]
    );
    assert_eq!(keys(&c.json("/api/news?q=cipech").await, "id"), [old_id]);
    assert_eq!(keys(&c.json("/api/news?q=graficke").await, "id"), [new_id]);
    let page = c.json("/api/news?limit=1&offset=1").await;
    assert_eq!(
        (page["total"].as_u64(), keys(&page, "id")),
        (Some(2), vec![old_id.to_string()])
    );
    assert_eq!(
        field(&c.get("/api/news?topic=nope").await, "topic"),
        "unknown"
    );
    assert_eq!(
        c.get("/api/news?status=bogus").await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn list_filters_by_feed_and_domain() {
    let c = Ctx::new("newsfeed").await;
    let res = c
        .put("/api/feeds", json!({"url": "https://feeds.example/rss"}))
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let feed = res.json()["id"].as_str().expect("feed id").to_string();
    let a = c.news("https://www.a.cz/one", "One").await;
    let b = c.news("https://a.cz/two", "Two").await;
    let sub = c.news("https://zpravy.a.cz/three", "Three").await;
    c.db.conn
        .execute_unprepared(&format!(
            "UPDATE news SET feed_id = '{feed}' WHERE id IN ('{a}', '{sub}')"
        ))
        .await
        .expect("link the feed");

    let mut by_domain = keys(&c.json("/api/news?domain=WWW.A.cz.").await, "id");
    by_domain.sort();
    let mut want = vec![a.clone(), b.clone()];
    want.sort();
    assert_eq!(by_domain, want, "exact domain, normalized; no subdomains");
    let mut by_feed = keys(&c.json(&format!("/api/news?feed={feed}")).await, "id");
    by_feed.sort();
    let mut want = vec![a.clone(), sub.clone()];
    want.sort();
    assert_eq!(by_feed, want);
    assert_eq!(
        keys(
            &c.json(&format!("/api/news?feed={feed}&domain=a.cz")).await,
            "id"
        ),
        std::slice::from_ref(&a),
        "filters combine"
    );

    assert_eq!(
        field(
            &c.get(&format!("/api/news?feed={}", uuid::Uuid::new_v4()))
                .await,
            "feed"
        ),
        "unknown"
    );
    // Another space's feed is unknown here.
    let other = Fixture::new(&c.db.conn, "newsfeed-other").await;
    let res = req(Method::PUT, &other.host(), "/api/feeds")
        .session(&other.editor.session)
        .json(json!({"url": "https://feeds.example/other"}))
        .send(&c.app)
        .await;
    let foreign = res.json()["id"].as_str().expect("feed id").to_string();
    assert_eq!(
        field(&c.get(&format!("/api/news?feed={foreign}")).await, "feed"),
        "unknown"
    );
    assert_eq!(
        field(&c.get("/api/news?domain=a%20b").await, "domain"),
        "invalid"
    );
    assert_eq!(
        c.get("/api/news?feed=nope").await.status,
        StatusCode::BAD_REQUEST
    );
}
