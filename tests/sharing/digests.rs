//! Phase 14 A: a publisher's digests, read-only for a space that follows it
//! (`/api/shared/{space}/digests…`, search, charts) and on its public pages.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use super::Ctx;
use crate::common::request::req;

const RUN: &str = "2026-12-25T06:00:00Z";

/// In `c.p`: topic `t` with page `p` and a review, analyses `a` (active) and
/// `r` (retracted), a pinned series `v` with points, and the digest of [`RUN`]
/// linking all of them, its body a chart and record links.
async fn publisher_digest(c: &Ctx) -> Value {
    let p = &c.p;
    c.analysis(p, "a", "Body").await;
    c.analysis(p, "r", "Body").await;
    c.write(p, "/api/analyses/r", json!({"status": "retracted"}))
        .await;
    c.write(
        p,
        "/api/topics/t/overview/p",
        json!({"title": "Page P", "body": "B"}),
    )
    .await;
    c.write(p, "/api/topics/t/review", json!({"body": "Review"}))
        .await;
    c.write(
        p,
        "/api/series/v",
        json!({"name": "V", "unit": "%", "pinned": true}),
    )
    .await;
    let res = c
        .call(
            p,
            &p.editor,
            Method::POST,
            "/api/series/v/points",
            Some(json!({"points": [{"ts": "2026-01-01", "value": 1.0}, {"ts": "2026-02-01", "value": 2.0}]})),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let body = "Widgets moved: [a](/analyses/a), [review](/topics/t/review).\n\n\
                ```chart\nseries: v\nfrom: 2025-12-01\n```\n";
    c.write(
        p,
        &format!("/api/digests/{RUN}"),
        json!({"title": "Widget run", "summary": "See [a](/analyses/a)", "body": body,
               "pages": [{"topic": "t", "page": "p"}, {"topic": "t"}],
               "analyses": ["a", "r"], "series": ["v"]}),
    )
    .await
}

#[tokio::test]
async fn a_follower_reads_the_digests_with_shared_links_only() {
    let c = Ctx::new("dg").await;
    let r = &c.r;
    publisher_digest(&c).await;
    let list = "/api/shared/dg-p/digests";
    let one = format!("/api/shared/dg-p/digests/{RUN}");
    for path in [list, one.as_str()] {
        assert_eq!(
            c.read(r, path).await.status,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }
    let hits = c.json(r, "/api/search?q=widgets&spaces=*").await;
    assert_eq!(hits["total"], 0, "not followed: {hits}");

    c.trust().await;
    let items = c.json(r, list).await;
    assert_eq!(items["total"], 1);
    assert_eq!(items["items"][0]["run"], RUN);
    assert_eq!(items["items"][0]["summary"], "See [a](</@dg-p/analyses/a>)");
    assert!(items["items"][0].get("body").is_none());

    let d = c.json(r, &one).await;
    assert_eq!(d["space"]["slug"], "dg-p");
    assert!(
        d["body"]
            .as_str()
            .unwrap_or_default()
            .contains("[a](</@dg-p/analyses/a>)"),
        "{d}"
    );
    assert!(
        !d["body"].as_str().unwrap_or_default().contains("/review"),
        "a review is text: {d}"
    );
    let pages: Vec<&Value> = d["pages"].as_array().expect("pages").iter().collect();
    assert_eq!(pages.len(), 1, "reviews are not shared: {d}");
    assert_eq!(pages[0]["title"], "Page P");
    assert_eq!(
        d["analyses"],
        json!([{"slug": "a", "title": "Analysis a", "status": "active"}])
    );
    assert!(d.get("series").is_none(), "series are not shared");
    assert_eq!(
        d["markets"]["rows"][0]["series"], "v",
        "the frozen table is"
    );
    assert_eq!(
        c.read(r, "/api/shared/dg-p/digests/2026-01-01T00:00:00Z")
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let hits = c.json(r, "/api/search?q=widgets&spaces=*").await;
    let digest = hits["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|h| h["kind"] == "digest")
        .cloned()
        .unwrap_or_default();
    assert_eq!(
        (&digest["space"], &digest["key"]),
        (&json!("dg-p"), &json!(RUN)),
        "{hits}"
    );

    // Its chart draws with the publisher's series (a block of a shared text).
    let res = req(Method::POST, &r.host(), "/api/render?space=dg-p")
        .session(&r.viewer.session)
        .json(json!({"kind": "chart", "source": "series: v\nfrom: 2025-12-01\n"}))
        .send(&c.app)
        .await;
    assert_eq!(res.header("x-render-status"), "ok", "{}", res.text());
}

#[tokio::test]
async fn a_public_space_shows_its_digests() {
    let c = Ctx::new("dw").await;
    publisher_digest(&c).await;
    let page = format!("/p/dw-p/digests/{RUN}");
    for path in ["/p/dw-p/digests", page.as_str()] {
        assert_eq!(
            c.web(path).await.status,
            StatusCode::NOT_FOUND,
            "private: {path}"
        );
    }
    c.publish(&c.p, true).await;
    let index = c.web("/p/dw-p/").await;
    assert!(
        index.text().contains("href=\"/p/dw-p/digests\""),
        "{}",
        index.text()
    );
    let list = c.web("/p/dw-p/digests").await;
    assert_eq!(list.status, StatusCode::OK, "{}", list.text());
    assert!(
        list.text()
            .contains(&format!("href=\"/p/dw-p/digests/{RUN}\"")),
        "{}",
        list.text()
    );

    let res = c.web(&page).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let html = res.text();
    assert!(html.contains("<h1>Widget run</h1>"), "{html}");
    assert!(html.contains("href=\"/p/dw-p/analyses/a\""), "{html}");
    assert!(
        html.contains("href=\"/p/dw-p/topics/t/overview/p\""),
        "{html}"
    );
    assert!(!html.contains("/analyses/r"), "retracted: {html}");
    assert!(
        html.contains(&format!("<img src=\"/p/dw-p/digests/{RUN}/blocks/0\"")),
        "{html}"
    );
    assert!(html.contains("<td>V</td>"), "the markets table: {html}");
    let block = c.web(&format!("/p/dw-p/digests/{RUN}/blocks/0")).await;
    assert_eq!(block.status, StatusCode::OK);
    assert!(block.text().contains("<svg"));
    let map = c.web("/p/dw-p/sitemap.xml").await;
    assert!(
        map.text().contains(&format!("/p/dw-p/digests/{RUN}</loc>")),
        "{}",
        map.text()
    );
    assert_eq!(
        c.web("/p/dw-p/digests/2026-01-01T00:00:00Z").await.status,
        StatusCode::NOT_FOUND
    );
}
