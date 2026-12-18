//! Article images: registered at store time by the source's `images`
//! setting, served by `GET /api/media/{key}` with the signature check and the
//! egress rule; only registered keys of the caller's space.

use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement};
use serde_json::{Value, json};

use crate::Ctx;
use crate::common::TestResponse;
use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::media_pages::PNG;
use crate::sites::{queue, settings};

/// The key of each `![alt](/api/media/{key})` of `md`, by alt text.
fn keys(md: &str) -> Vec<(String, String)> {
    md.split("![")
        .skip(1)
        .filter_map(|s| {
            let (alt, rest) = s.split_once("](/api/media/")?;
            let key = rest.split_once(')')?.0;
            Some((alt.to_string(), key.to_string()))
        })
        .collect()
}

fn key_of(md: &str, alt: &str) -> String {
    keys(md)
        .into_iter()
        .find(|(a, _)| a == alt)
        .unwrap_or_else(|| panic!("no image {alt}: {md}"))
        .1
}

async fn media_rows(c: &Ctx) -> i64 {
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                "SELECT count(*) AS n FROM media",
            ))
            .await
            .expect("query")
            .expect("one row");
    row.try_get("", "n").expect("n")
}

async fn article(c: &Ctx, id: &str) -> String {
    let n: Value = c.json(&format!("/api/news/{id}")).await;
    n["article_markdown"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

/// `GET /api/media/{key}` as the space's viewer.
async fn media(c: &Ctx, key: &str) -> TestResponse {
    req(Method::GET, &c.f.host(), &format!("/api/media/{key}"))
        .session(&c.f.viewer.session)
        .send(&c.app)
        .await
}

fn unavailable(res: &TestResponse) {
    assert_eq!(res.status, StatusCode::BAD_GATEWAY, "{}", res.text());
    assert_eq!(res.json(), json!({"code": "media_unavailable"}));
    assert_eq!(res.header("cache-control"), "no-store");
}

#[tokio::test]
async fn fetched_article_images_are_registered_and_served() {
    let c = Ctx::new("media").await;
    let id = queue(&c, &format!("{}/img/article", c.srv.local), "Pics").await;
    assert_eq!(c.fetch_articles().await, 1);
    let md = article(&c, &id).await;
    // Six web images; the `data:` one never was an image to the converter.
    assert_eq!(keys(&md).len(), 6, "{md}");
    assert!(!md.contains("data:"), "{md}");
    assert_eq!(media_rows(&c).await, 6);
    let dot = key_of(&md, "Dot");
    assert!(dot.ends_with(".png") && dot.len() == 20, "{dot}");

    let res = media(&c, &dot).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.body, PNG);
    for (name, want) in [
        ("content-type", "image/png"),
        ("x-content-type-options", "nosniff"),
        (
            "content-security-policy",
            "sandbox; default-src 'none'; frame-ancestors 'none'",
        ),
        ("cache-control", "private, max-age=86400"),
        ("content-disposition", "inline"),
    ] {
        assert_eq!(res.header(name), want, "{name}");
    }
    // The bytes decide, not the upstream type; redirects are followed.
    for alt in ["Plain", "Moved"] {
        let res = media(&c, &key_of(&md, alt)).await;
        assert_eq!(res.status, StatusCode::OK, "{alt}: {}", res.text());
        assert_eq!(res.header("content-type"), "image/png");
    }
    // SVG, HTML labelled as PNG, a body over 5 MiB.
    for alt in ["Svg", "Page", "Big"] {
        unavailable(&media(&c, &key_of(&md, alt)).await);
    }

    // A refetch registers nothing new: one row per URL.
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    c.fetch_articles().await;
    assert_eq!(key_of(&article(&c, &id).await, "Dot"), dot);
    assert_eq!(media_rows(&c).await, 6);

    // API tokens may read; unknown keys, outsiders and anonymous callers not.
    let res = req(Method::GET, &c.f.host(), &format!("/api/media/{dot}"))
        .bearer(&c.f.viewer_token)
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    for key in ["0123456789abcdef.png", "nope", &"a".repeat(64)] {
        assert_eq!(media(&c, key).await.status, StatusCode::NOT_FOUND, "{key}");
    }
    let res = req(Method::GET, &c.f.host(), &format!("/api/media/{dot}"))
        .session(&c.f.outsider.session)
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = req(Method::GET, &c.f.host(), &format!("/api/media/{dot}"))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
    // Another space does not know the key.
    let other = Fixture::new(&c.db.conn, "media-other").await;
    let res = req(Method::GET, &other.host(), &format!("/api/media/{dot}"))
        .session(&other.viewer.session)
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // In production the registered loopback URL is refused by the egress rule.
    let strict = c.db.app_strict();
    let res = req(Method::GET, &c.f.host(), &format!("/api/media/{dot}"))
        .session(&c.f.viewer.session)
        .send(&strict)
        .await;
    unavailable(&res);
}

#[tokio::test]
async fn a_link_source_keeps_links_until_switched_to_proxy() {
    let c = Ctx::new("media-link").await;
    let v = settings(&c, "localhost", json!({"images": "link"})).await;
    assert_eq!(v["images"], "link");
    let id = queue(&c, &format!("{}/img/article", c.srv.local), "Pics").await;
    c.fetch_articles().await;
    let md = article(&c, &id).await;
    let dot = format!("[Dot]({}/img/dot.png)", c.srv.local);
    assert!(md.contains(&dot) && !md.contains("!["), "{md}");
    assert_eq!(media_rows(&c).await, 0);

    let v = settings(&c, "localhost", json!({"images": null})).await;
    assert_eq!(v["images"], "proxy", "null: the default");
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    c.fetch_articles().await;
    let md = article(&c, &id).await;
    assert_eq!(keys(&md).len(), 6, "{md}");
    assert_eq!(media_rows(&c).await, 6);
}

#[tokio::test]
async fn feed_content_and_manual_articles_are_registered() {
    let c = Ctx::new("media-feed").await;
    let feed = c.feed("/img/feed").await;
    c.poll(&feed).await;
    let fed = c.news_titled("Fed").await;
    assert_eq!(fed["article_source"], "feed");
    let md = fed["article_markdown"].as_str().unwrap_or_default();
    let res = media(&c, &key_of(md, "Dot")).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());

    let manual = |url: &str| {
        json!({"url": url, "title": "Manual", "article_markdown":
            "Text ![Shot](https://pics.example/a.webp \"t\") ![rel](/x.png)"})
    };
    let res = c
        .call(
            Method::PUT,
            "/api/news",
            Some(manual("https://own.example/n")),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let md = res.json()["article_markdown"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    let shot = key_of(&md, "Shot");
    assert!(shot.ends_with(".webp"), "{shot}");
    assert!(md.ends_with("![rel](/x.png)"), "relative kept: {md}");
    // Sending the stored text back registers nothing new.
    let rows = media_rows(&c).await;
    let mut again = manual("https://own.example/n");
    again["article_markdown"] = json!(md);
    let res = c.call(Method::PUT, "/api/news", Some(again)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json()["article_markdown"], json!(md));
    assert_eq!(media_rows(&c).await, rows);

    // The news item's domain decides for a manual article too.
    settings(&c, "linked.example", json!({"images": "link"})).await;
    let res = c
        .call(
            Method::PUT,
            "/api/news",
            Some(manual("https://linked.example/n")),
        )
        .await;
    assert_eq!(
        res.json()["article_markdown"],
        "Text [Shot](https://pics.example/a.webp \"t\") ![rel](/x.png)"
    );
    assert_eq!(media_rows(&c).await, rows);
}
