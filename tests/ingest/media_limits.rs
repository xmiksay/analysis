//! The limits around article images: a feed carrying too many is refused and
//! disabled, a manual article over the cap only after the rewrite, raw HTML
//! and nested images cannot keep a third-party image, a redirect the egress
//! rule refuses, failures never cached.

use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement};
use serde_json::{Value, json};

use crate::Ctx;
use crate::common::request::req;
use crate::media_pages::MANY_ITEMS;
use crate::sites::settings;

async fn count(c: &Ctx, table: &str) -> i64 {
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                format!("SELECT count(*) AS n FROM {table}"),
            ))
            .await
            .expect("query")
            .expect("one row");
    row.try_get("", "n").expect("n")
}

async fn put_article(c: &Ctx, url: &str, md: &str) -> Value {
    let res = c
        .call(
            Method::PUT,
            "/api/news",
            Some(json!({"url": url, "title": "Manual", "article_markdown": md})),
        )
        .await;
    assert!(res.status.is_success(), "{}", res.text());
    res.json()
}

#[tokio::test]
async fn a_feed_with_too_many_images_is_refused_and_disabled() {
    let c = Ctx::new("media-many").await;
    let feed = c.feed("/img/many").await;
    let res = c.poll(&feed).await;
    assert_eq!(res["error"], "too_many_images", "{res}");
    assert_eq!(res["new"], 0);
    let f = c.feed_view(&feed).await;
    assert_eq!(f["enabled"], false, "{f}");
    assert_eq!(f["last_error"], "too_many_images");
    // Nothing of the batch is stored.
    assert_eq!(count(&c, "news").await, 0);
    assert_eq!(count(&c, "media").await, 0);
    const { assert!(MANY_ITEMS * 100 > analysis::domain::news::BATCH_IMAGES_MAX) };
}

#[tokio::test]
async fn a_manual_article_over_the_cap_after_the_rewrite_is_refused() {
    let c = Ctx::new("media-cap").await;
    let max = analysis::domain::news::ARTICLE_MAX_BYTES;
    // 100 short image URLs: each grows by its `/api/media/{key}` path.
    let images: String = (0..100)
        .map(|i| format!("![a](https://p.example/{i:02}.png)\n"))
        .collect();
    let md = format!("{}\n\n{images}", "x".repeat(max - images.len() - 100));
    assert!(md.len() <= max);
    let res = c
        .call(
            Method::PUT,
            "/api/news",
            Some(json!({"url": "https://own.example/big", "title": "Big", "article_markdown": md})),
        )
        .await;
    assert_eq!(
        res.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        res.text()
    );
    assert_eq!(
        res.json()["fields"]["article_markdown"],
        "too_long",
        "{}",
        res.text()
    );
    assert_eq!(count(&c, "media").await, 0);
}

#[tokio::test]
async fn raw_html_and_nested_images_keep_no_third_party_image() {
    let c = Ctx::new("media-html").await;
    let n = put_article(
        &c,
        "https://own.example/html",
        "<div>\n![x](https://pics.example/x.png)\n</div>\n",
    )
    .await;
    let md = n["article_markdown"].as_str().unwrap_or_default();
    assert!(md.starts_with("&lt;div>\n![x](/api/media/"), "{md}");
    assert!(!md.contains("pics.example"), "{md}");
    assert_eq!(count(&c, "media").await, 1);

    settings(&c, "linked.example", json!({"images": "link"})).await;
    let n = put_article(
        &c,
        "https://linked.example/n",
        "![o ![i](https://t.example/p.png)](https://a.example/o.png) \
         [![l](https://t.example/l.png)](https://site.example/)",
    )
    .await;
    assert_eq!(
        n["article_markdown"],
        "[o i](https://a.example/o.png) [l](https://site.example/)"
    );
    assert_eq!(count(&c, "media").await, 1);
}

#[tokio::test]
async fn a_redirect_to_a_refused_url_is_unavailable_and_not_cached() {
    let c = Ctx::new("media-redirect").await;
    let url = format!("{}/img/to-credentials.png", c.srv.local);
    let n = put_article(&c, "https://own.example/r", &format!("![r]({url})")).await;
    let md = n["article_markdown"].as_str().unwrap_or_default();
    let key = md
        .strip_prefix("![r](/api/media/")
        .and_then(|k| k.strip_suffix(')'))
        .unwrap_or_else(|| panic!("{md}"));
    let res = req(Method::GET, &c.f.host(), &format!("/api/media/{key}"))
        .session(&c.f.viewer.session)
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::BAD_GATEWAY, "{}", res.text());
    assert_eq!(res.json(), json!({"code": "media_unavailable"}));
    assert_eq!(res.header("cache-control"), "no-store");
}
