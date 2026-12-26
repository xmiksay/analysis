//! Phase 15: a publisher's triaged news, read-only for a space that follows
//! it while the owner shares them (`/api/shared/{space}/news…`) and on its
//! public pages (`/p/{space}/news`).

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::Ctx;
use crate::common::request::req;

/// Ids of the publisher's items.
struct Items {
    /// `triaged` into subtopic `u` (of `t`), published 2026-12-20, with an article.
    triaged: String,
    /// `analyzed`: linked by analysis `a` and the retracted `r`, topic `t`,
    /// published 2026-12-22.
    analyzed: String,
    /// `new` (never triaged).
    fresh: String,
    /// `ignored`.
    ignored: String,
}

async fn news(c: &Ctx, slug: &str, published: &str, summary: &str) -> String {
    let body = json!({"url": format!("https://news.example/{slug}"),
        "title": format!("Gadgets {slug}"), "summary": summary,
        "published_at": published, "article_markdown": "Secret article text"});
    let saved = c.write(&c.p, "/api/news", body).await;
    saved["id"].as_str().expect("id").to_string()
}

async fn triage(c: &Ctx, id: &str, body: Value) {
    c.write(&c.p, &format!("/api/news/{id}/topics"), body).await;
}

/// In `c.p`: topic `t` with subtopic `u`, analysis `a` (active) and `r`
/// (retracted), and the [`Items`].
async fn publisher_news(c: &Ctx) -> Items {
    let p = &c.p;
    c.analysis(p, "a", "Body").await;
    c.write(
        p,
        "/api/topics/u",
        json!({"title": "Topic U", "parent": "t"}),
    )
    .await;
    let triaged = news(
        c,
        "one",
        "2026-12-20T08:00:00Z",
        "Gadgets rose, see [a](/analyses/a).",
    )
    .await;
    triage(c, &triaged, json!({"topics": ["u"]})).await;
    let analyzed = news(c, "two", "2026-12-22T08:00:00Z", "Gizmos fell.").await;
    triage(c, &analyzed, json!({"topics": ["t"]})).await;
    for slug in ["a", "r"] {
        c.write(
            p,
            &format!("/api/analyses/{slug}"),
            json!({"title": format!("Analysis {slug}"), "summary": "Sum", "body": "B",
                   "relevance": "normal", "impact": "neutral", "confidence": "low",
                   "topics": ["t"], "news": [analyzed]}),
        )
        .await;
    }
    c.write(p, "/api/analyses/r", json!({"status": "retracted"}))
        .await;
    let fresh = news(c, "three", "2026-12-23T08:00:00Z", "Fresh gadgets.").await;
    let ignored = news(c, "four", "2026-12-24T08:00:00Z", "Ignored gadgets.").await;
    triage(c, &ignored, json!({"status": "ignored"})).await;
    Items {
        triaged,
        analyzed,
        fresh,
        ignored,
    }
}

/// The reader's list and `one` item answer 404.
async fn hidden(c: &Ctx, one: &str, why: &str) {
    for path in ["/api/shared/sn-p/news", one] {
        let res = c.read(&c.r, path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{why}: {path}");
    }
}

/// The owner of `c.p` switches its news sharing → the space info.
async fn share_news(c: &Ctx, on: bool) -> Value {
    let res = c
        .owner(
            &c.p,
            Method::PUT,
            "/api/sharing",
            Some(json!({"share_news": on})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    res.json()
}

#[tokio::test]
async fn a_follower_reads_the_triaged_news_while_shared() {
    let c = Ctx::new("sn").await;
    let r = &c.r;
    let items = publisher_news(&c).await;
    let list = "/api/shared/sn-p/news";
    let one = format!("/api/shared/sn-p/news/{}", items.analyzed);
    hidden(&c, &one, "not followed").await;
    assert_eq!(share_news(&c, true).await["share_news"], true);
    hidden(&c, &one, "shared, not followed").await;
    share_news(&c, false).await;
    c.trust().await;
    hidden(&c, &one, "followed, not shared").await;

    share_news(&c, true).await;
    let got = c.json(r, list).await;
    assert_eq!(got["total"], 2, "triaged + analyzed only: {got}");
    let ids: Vec<&str> = got["items"]
        .as_array()
        .expect("items")
        .iter()
        .filter_map(|i| i["id"].as_str())
        .collect();
    assert_eq!(ids, [items.analyzed.as_str(), items.triaged.as_str()]);
    let first = &got["items"][1];
    assert_eq!(first["url"], "https://news.example/one");
    assert_eq!(first["domain"], "news.example");
    assert_eq!(first["status"], "triaged");
    assert_eq!(
        first["summary"],
        "Gadgets rose, see [a](</@sn-p/analyses/a>)."
    );
    assert_eq!(first["topics"], json!([{"slug": "u", "title": "Topic U"}]));
    for item in got["items"].as_array().expect("items") {
        for field in [
            "article_markdown",
            "article_status",
            "article_attachment",
            "feed_id",
            "tags",
            "guid",
        ] {
            assert!(item.get(field).is_none(), "{field} shared: {item}");
        }
        assert!(!item.to_string().contains("Secret article"), "{item}");
    }

    let d = c.json(r, &one).await;
    assert_eq!(d["space"]["slug"], "sn-p");
    assert_eq!(d["status"], "analyzed");
    assert_eq!(d["topics"], json!([{"slug": "t", "title": "Topic T"}]));
    assert_eq!(
        d["analyses"],
        json!([{"slug": "a", "title": "Analysis a"}]),
        "a retracted analysis is not shared: {d}"
    );
    assert!(d.get("article_markdown").is_none(), "{d}");
    for (id, why) in [
        (items.fresh.as_str(), "new"),
        (items.ignored.as_str(), "ignored"),
        ("6f9619ff-8b86-d011-b42d-00c04fc964ff", "unknown"),
        ("not-an-id", "malformed"),
    ] {
        let res = c.read(r, &format!("{list}/{id}")).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{why}");
    }

    // The filters: topic with its descendants, text, dates.
    for (query, want) in [
        ("topic=t", 2),
        ("topic=u", 1),
        ("q=gizmos", 1),
        ("q=fresh", 0),
        ("since=2026-12-21T00:00:00Z", 1),
        ("until=2026-12-21T00:00:00Z", 1),
        ("limit=1", 2),
    ] {
        let got = c.json(r, &format!("{list}?{query}")).await;
        assert_eq!(got["total"], want, "{query}: {got}");
    }
    let unknown = c.read(r, &format!("{list}?topic=nope")).await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(unknown.json()["fields"]["topic"], "unknown");
    // The own space's filters are refused (REST: a bad query; MCP names the field).
    for own in [
        "status=new",
        "tag=x",
        "feed=6f9619ff-8b86-d011-b42d-00c04fc964ff",
    ] {
        let res = c.read(r, &format!("{list}?{own}")).await;
        assert_eq!(res.status, StatusCode::BAD_REQUEST, "{own}");
    }

    // Turning it off hides them at once.
    assert_eq!(share_news(&c, false).await["share_news"], false);
    hidden(&c, &one, "turned off").await;
}

#[tokio::test]
async fn only_the_owner_in_person_shares_news() {
    let c = Ctx::new("so").await;
    let p = &c.p;
    for who in [&p.admin, &p.editor, &p.viewer] {
        let res = c
            .call(
                p,
                who,
                Method::PUT,
                "/api/sharing",
                Some(json!({"share_news": true})),
            )
            .await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{}", res.text());
    }
    let res = req(Method::PUT, &p.host(), "/api/sharing")
        .bearer(&p.admin_token)
        .json(json!({"share_news": true}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN, "a token: {}", res.text());
    let ctx = c.json(p, "/api/context").await;
    assert_eq!(ctx["space"]["share_news"], false, "{ctx}");
    // `null` turns it off like `false`.
    share_news(&c, true).await;
    let ctx = c.json(p, "/api/context").await;
    assert_eq!(ctx["space"]["share_news"], true, "{ctx}");
    let res = c
        .owner(
            p,
            Method::PUT,
            "/api/sharing",
            Some(json!({"share_news": null})),
        )
        .await;
    assert_eq!(res.json()["share_news"], false);
}

#[tokio::test]
async fn a_public_space_lists_its_news_while_shared() {
    let c = Ctx::new("sw").await;
    publisher_news(&c).await;
    c.publish(&c.p, true).await;
    assert_eq!(c.web("/p/sw-p/news").await.status, StatusCode::NOT_FOUND);
    let index = c.web("/p/sw-p/").await.text();
    assert!(!index.contains("/p/sw-p/news"), "not shared: {index}");

    share_news(&c, true).await;
    let index = c.web("/p/sw-p/").await.text();
    assert!(index.contains("href=\"/p/sw-p/news\""), "{index}");
    let res = c.web("/p/sw-p/news").await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let html = res.text();
    assert!(
        html.contains("<a href=\"https://news.example/one\" rel=\"nofollow noopener noreferrer\">Gadgets one</a>"),
        "{html}"
    );
    assert!(html.contains("news.example · 2026-12-22"), "{html}");
    assert!(html.contains("href=\"/p/sw-p/topics/u\""), "{html}");
    assert!(html.contains("Gadgets rose, see a."), "{html}");
    for hidden in ["Gadgets three", "Gadgets four", "Secret article"] {
        assert!(!html.contains(hidden), "{hidden}: {html}");
    }
    let map = c.web("/p/sw-p/sitemap.xml").await.text();
    assert!(!map.contains("/news"), "not in the sitemap: {map}");

    share_news(&c, false).await;
    assert_eq!(c.web("/p/sw-p/news").await.status, StatusCode::NOT_FOUND);
}
