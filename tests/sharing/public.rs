//! The public pages `/p/{space}/…` on the base host.

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::Ctx;
use crate::common::request::req;

#[tokio::test]
async fn only_public_spaces_have_pages() {
    let c = Ctx::new("wp").await;
    let p = &c.p;
    c.analysis(p, "a", "Body").await;
    for path in [
        "/p/wp-p/",
        "/p/wp-p/analyses/a",
        "/p/nope/",
        "/p/",
        "/p/wp-p/x/y",
    ] {
        let res = c.web(path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}");
        assert!(
            res.header("content-type").starts_with("text/html"),
            "{path}"
        );
        assert_eq!(res.header("x-robots-tag"), "noindex, nofollow");
    }
    c.publish(p, false).await;
    let res = c.web("/p/wp-p/").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    // Its labels follow the language: a shared cache must key on it.
    assert_eq!(res.header("vary"), "accept-language");
    assert_eq!(res.header("cache-control"), "public, max-age=60");
    // Never on a space host, never the SPA.
    let on_space = req(Method::GET, &p.host(), "/p/wp-p/").send(&c.app).await;
    assert_eq!(on_space.status, StatusCode::NOT_FOUND);
    assert_eq!(on_space.json()["code"], "not_found");
    let slash = c.web("/p/wp-p").await;
    assert_eq!(slash.status, StatusCode::PERMANENT_REDIRECT);
    assert_eq!(slash.header("location"), "/p/wp-p/");
    // Private again: gone at once.
    let res = c
        .owner(
            p,
            Method::PUT,
            "/api/sharing",
            Some(json!({"visibility": "private"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(c.web("/p/wp-p/").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn pages_show_shared_records_with_public_links() {
    let c = Ctx::new("wr").await;
    let p = &c.p;
    let news = c
        .write(
            p,
            "/api/news",
            json!({"url": "https://news.example/1", "title": "N"}),
        )
        .await;
    let id = news["id"].as_str().expect("id");
    let body = format!(
        "Read [the news](/news/{id}), [the topic](/topics/t), [a file](/attachments/{id}) \
         and <script>alert(1)</script>.\n\n```chart\nseries: nope\n```\n"
    );
    c.analysis(p, "a", &body).await;
    c.write(
        p,
        "/api/analyses/a",
        json!({"sources": [{"url": "https://src.example/s", "title": "Src"}]}),
    )
    .await;
    c.write(
        p,
        "/api/topics/t/overview/pg",
        json!({"title": "Pg", "body": "[a](/analyses/a)"}),
    )
    .await;
    c.publish(p, false).await;

    let res = c.web("/p/wr-p/analyses/a").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let html = res.text();
    assert!(
        html.contains(
            "<a href=\"https://news.example/1\" rel=\"nofollow noopener noreferrer\">the news</a>"
        ),
        "{html}"
    );
    assert!(
        html.contains("<a href=\"/p/wr-p/topics/t\">the topic</a>"),
        "{html}"
    );
    assert!(
        html.contains("a file") && !html.contains("/attachments/"),
        "{html}"
    );
    assert!(html.contains("&lt;script&gt;"), "{html}");
    assert!(
        html.contains("<img src=\"/p/wr-p/analyses/a/blocks/0\" alt=\"Chart\""),
        "{html}"
    );
    // A chart is also drawn narrow; the page's CSS shows one by the viewport.
    assert!(
        html.contains("<img src=\"/p/wr-p/analyses/a/blocks/0?layout=narrow\" alt=\"Chart\""),
        "{html}"
    );
    assert!(
        html.contains("href=\"https://src.example/s\""),
        "sources keep their URLs: {html}"
    );
    assert!(html.contains("noindex, nofollow"));
    assert!(
        res.header("content-security-policy")
            .contains("default-src 'none'")
    );
    let block = c.web("/p/wr-p/analyses/a/blocks/0").await;
    assert_eq!(block.status, StatusCode::OK);
    assert_eq!(block.header("content-type"), "image/svg+xml");
    assert!(block.text().contains("unknown series"), "{}", block.text());
    let narrow = c.web("/p/wr-p/analyses/a/blocks/0?layout=narrow").await;
    assert_eq!(narrow.status, StatusCode::OK);
    assert!(
        narrow.text().contains("unknown series"),
        "{}",
        narrow.text()
    );
    assert_eq!(
        c.web("/p/wr-p/analyses/a/blocks/1").await.status,
        StatusCode::NOT_FOUND
    );

    let index = c.web("/p/wr-p/").await.text();
    assert!(
        index.contains("<a href=\"/p/wr-p/topics/t\">Topic T</a>"),
        "{index}"
    );
    assert!(
        index.contains("<a href=\"/p/wr-p/analyses/a\">Analysis a</a>"),
        "{index}"
    );
    let topic = c.web("/p/wr-p/topics/t").await.text();
    assert!(
        topic.contains("<a href=\"/p/wr-p/topics/t/overview/pg\">Pg</a>"),
        "{topic}"
    );
    let page = c.web("/p/wr-p/topics/t/overview/pg").await.text();
    assert!(
        page.contains("<a href=\"/p/wr-p/analyses/a\">a</a>"),
        "{page}"
    );

    // Superseded: shown with a banner; retracted: not shown.
    c.analysis(p, "b", "Newer").await;
    c.write(p, "/api/analyses/b", json!({"supersedes": "a"}))
        .await;
    let html = c.web("/p/wr-p/analyses/a").await.text();
    assert!(html.contains("class=\"banner\""), "{html}");
    assert!(
        html.contains("<a href=\"/p/wr-p/analyses/b\">b</a>"),
        "{html}"
    );
    c.write(p, "/api/analyses/b", json!({"status": "retracted"}))
        .await;
    assert_eq!(
        c.web("/p/wr-p/analyses/b").await.status,
        StatusCode::NOT_FOUND
    );
    assert!(!c.web("/p/wr-p/").await.text().contains("/analyses/b"));
}

#[tokio::test]
async fn indexable_spaces_have_canonical_urls_and_a_sitemap() {
    let c = Ctx::new("wi").await;
    let p = &c.p;
    c.analysis(p, "a", "Body").await;
    c.publish(p, false).await;
    assert_eq!(
        c.web("/p/wi-p/sitemap.xml").await.status,
        StatusCode::NOT_FOUND
    );
    assert!(
        !c.web("/p/wi-p/analyses/a")
            .await
            .text()
            .contains("canonical")
    );
    c.publish(p, true).await;
    let res = c.web("/p/wi-p/analyses/a").await;
    assert_eq!(res.header("x-robots-tag"), "index, follow");
    assert!(
        res.text()
            .contains("<link rel=\"canonical\" href=\"http://analysis.test/p/wi-p/analyses/a\">")
    );
    let map = c.web("/p/wi-p/sitemap.xml").await;
    assert_eq!(map.status, StatusCode::OK);
    assert!(map.header("content-type").starts_with("application/xml"));
    let xml = map.text();
    for url in ["/p/wi-p/", "/p/wi-p/topics/t", "/p/wi-p/analyses/a"] {
        assert!(
            xml.contains(&format!("<loc>http://analysis.test{url}</loc>")),
            "{url}: {xml}"
        );
    }
}

#[tokio::test]
async fn a_removed_link_never_joins_its_neighbours_into_one() {
    let c = Ctx::new("wj").await;
    let p = &c.p;
    let id = "6f9619ff-8b86-d011-b42d-00c04fc964ff";
    let body = format!(
        "[alt][](/attachments/{id})(/p/wj-p/../api/spaces) \
         ![a][](/attachments/{id})(/p/wj-p/../api/media/k.png)"
    );
    c.analysis(p, "a", &body).await;
    c.publish(p, false).await;

    let html = c.web("/p/wj-p/analyses/a").await.text();
    assert!(!html.contains("/p/wj-p/.."), "{html}");
    assert!(html.contains("<p>alt a</p>"), "{html}");
}
