//! Source records at fetch time: selectors, the `.md` variant, headers,
//! fetching disabled.

use analysis::ingest::fetch::USER_AGENT;
use analysis::ingest::markdown::INCLUDE_MISSED;
use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::Ctx;

/// `PUT /api/sources/{domain}` → 200 / 201.
pub async fn settings(c: &Ctx, domain: &str, body: Value) -> Value {
    let res = c
        .call(Method::PUT, &format!("/api/sources/{domain}"), Some(body))
        .await;
    assert!(res.status.is_success(), "{}: {}", res.status, res.text());
    res.json()
}

/// A manual news item of `url` queued for its article; its id.
pub async fn queue(c: &Ctx, url: &str, title: &str) -> String {
    let res = c
        .call(
            Method::PUT,
            "/api/news",
            Some(json!({"url": url, "title": title})),
        )
        .await;
    assert!(res.status.is_success(), "{}", res.text());
    let id = res.json()["id"].as_str().expect("id").to_string();
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    id
}

fn markdown(n: &Value) -> &str {
    n["article_markdown"].as_str().unwrap_or_default()
}

#[tokio::test]
async fn selectors_keep_only_the_article() {
    let c = Ctx::new("sites").await;
    let body = json!({"include": ["article"], "exclude": ["nav", "footer", ".ad"]});
    settings(&c, "localhost", body).await;
    queue(&c, &format!("{}/site/page.html", c.srv.local), "Page").await;
    assert_eq!(c.fetch_articles().await, 1);
    let n = c.news_titled("Page").await;
    assert_eq!(n["article_status"], "ok");
    assert!(n["article_error"].is_null());
    assert_eq!(markdown(&n), "# Story\n\nThe story text.");

    // An include that matches nothing: the whole page, still without the
    // excluded elements, `ok` with a note.
    settings(
        &c,
        "localhost",
        json!({"include": ["main"], "exclude": ["nav"]}),
    )
    .await;
    let id = n["id"].as_str().expect("id");
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(c.fetch_articles().await, 1);
    let n = c.news_titled("Page").await;
    assert_eq!(n["article_status"], "ok");
    assert_eq!(n["article_error"], INCLUDE_MISSED);
    let md = markdown(&n);
    assert!(md.contains("Story") && md.contains("Footer text"), "{md}");
    assert!(!md.contains("Menu"), "{md}");
}

#[tokio::test]
async fn the_md_variant_is_tried_first() {
    let c = Ctx::new("sites").await;
    settings(
        &c,
        "localhost",
        json!({"try_md_variant": true, "exclude": ["nav"]}),
    )
    .await;
    let l = c.srv.local.clone();
    for (file, title) in [
        ("doc.html", "Doc"),
        ("txt.html", "Txt"),
        ("gone.html", "Gone"),
        ("htmlvar.html", "HtmlVar"),
        // No variant: a query string, a path already ending in `.md`.
        ("doc.html?page=2", "DocQuery"),
        ("doc.md", "DocMd"),
    ] {
        queue(&c, &format!("{l}/site/{file}"), title).await;
    }
    assert_eq!(c.fetch_articles().await, 6);
    let doc = c.news_titled("Doc").await;
    assert_eq!(doc["article_source"], "markdown");
    assert_eq!(markdown(&doc), "# Doc\n\nFrom the *variant*.");
    let txt = c.news_titled("Txt").await;
    assert_eq!(txt["article_source"], "markdown");
    assert_eq!(markdown(&txt), "# Txt\n\nPlain variant.");
    // A 404 or an HTML answer: the page itself (filtered as usual).
    for title in ["Gone", "HtmlVar"] {
        let n = c.news_titled(title).await;
        assert_eq!(n["article_source"], "html", "{title}");
        let md = markdown(&n);
        assert!(
            md.contains("The story text") && !md.contains("Menu"),
            "{md}"
        );
    }
    let paths = c.srv.knobs.seen.paths();
    for p in [
        "/site/doc.md",
        "/site/txt.md",
        "/site/gone.md",
        "/site/gone.html",
    ] {
        assert!(paths.contains(&p.to_string()), "{p} not in {paths:?}");
    }
    let count = |p: &str| paths.iter().filter(|q| *q == p).count();
    // The variant answered: only the query page was requested.
    assert_eq!(count("/site/doc.html"), 1, "{paths:?}");
    assert_eq!(c.news_titled("DocQuery").await["article_source"], "html");
    // `doc.md` once as Doc's variant, once as DocMd's page; no `doc.md.md`.
    assert_eq!(count("/site/doc.md"), 2, "{paths:?}");
    assert_eq!(count("/site/doc.md.md"), 0, "{paths:?}");
    assert_eq!(c.news_titled("DocMd").await["article_source"], "markdown");
}

#[tokio::test]
async fn custom_headers_go_with_feed_and_article_fetches() {
    let c = Ctx::new("sites").await;
    let body = json!({"user_agent": "Reader/2.0", "accept_language": "cs, en;q=0.5"});
    settings(&c, "localhost", body).await;
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": format!("{}/site/feed", c.srv.local), "articles": "fetch"})),
        )
        .await;
    let feed = res.json()["id"].as_str().expect("id").to_string();
    assert_eq!(c.poll(&feed).await["new"], 2);
    assert_eq!(c.fetch_articles().await, 2);
    let seen = c.srv.knobs.seen.all();
    assert!(seen.iter().any(|(p, _, _)| p == "/site/feed"), "{seen:?}");
    for (path, ua, lang) in seen {
        assert_eq!(ua.as_deref(), Some("Reader/2.0"), "{path}");
        assert_eq!(lang.as_deref(), Some("cs, en;q=0.5"), "{path}");
    }
    // Without settings: the default User-Agent, no Accept-Language.
    let res = c.call(Method::DELETE, "/api/sources/localhost", None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    c.poll(&feed).await;
    let last = c.srv.knobs.seen.all().pop().expect("a request");
    assert_eq!(last.0, "/site/feed");
    assert_eq!((last.1.as_deref(), last.2), (Some(USER_AGENT), None));
    queue(&c, &format!("{}/site/other.html", c.srv.local), "Other").await;
    c.fetch_articles().await;
    let last = c.srv.knobs.seen.all().pop().expect("a request");
    assert_eq!((last.1.as_deref(), last.2), (Some(USER_AGENT), None));
}

#[tokio::test]
async fn disabled_fetching_leaves_no_article() {
    let c = Ctx::new("sites").await;
    // Queued before the setting: the worker applies the settings of now.
    let early = queue(&c, &format!("{}/site/early.html", c.srv.local), "Early").await;
    settings(&c, "localhost", json!({"fetch_articles": false})).await;
    let res = c
        .call(
            Method::PUT,
            "/api/feeds",
            Some(json!({"url": format!("{}/site/feed", c.srv.local), "articles": "fetch"})),
        )
        .await;
    let feed = res.json()["id"].as_str().expect("id").to_string();
    assert_eq!(c.poll(&feed).await["new"], 2);
    for title in ["Page", "Doc"] {
        assert_eq!(
            c.news_titled(title).await["article_status"],
            "none",
            "{title}"
        );
    }
    assert_eq!(c.fetch_articles().await, 1);
    let n = c.news_titled("Early").await;
    assert_eq!(n["article_status"], "none");
    assert!(n["article_error"].is_null() && n["article_markdown"].is_null());
    assert!(c.srv.knobs.seen.paths().iter().all(|p| p == "/site/feed"));

    let res = c
        .call(Method::POST, &format!("/api/news/{early}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json()["code"], "fetch_disabled", "{}", res.text());
    let res = c
        .call(Method::POST, "/api/sources/localhost/refetch", None)
        .await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json()["code"], "fetch_disabled");
}

#[tokio::test]
async fn an_ignored_source_is_not_fetched() {
    let c = Ctx::new("sites").await;
    // Queued before: the worker applies the record of now.
    queue(&c, &format!("{}/site/page.html", c.srv.local), "Page").await;
    settings(&c, "localhost", json!({"relevance": "ignore"})).await;
    assert_eq!(c.fetch_articles().await, 1);
    let n = c.news_titled("Page").await;
    assert_eq!(n["article_status"], "none");
    assert!(n["article_markdown"].is_null());
    assert!(c.srv.knobs.seen.paths().is_empty());
}
