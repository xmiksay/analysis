//! Internal links: rows replaced on every write, warnings for targets that do
//! not resolve, backlinks of every target kind, sources' deletes, targets
//! created later, the URL → news mapping, space isolation.

use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement};
use serde_json::{Value, json};

use crate::Ctx;
use crate::common::request::req;
use crate::common::seed::Fixture;

/// `(kind, key)` of `v["backlinks"]`.
fn backlinks(v: &Value) -> Vec<(String, String)> {
    v["backlinks"]
        .as_array()
        .unwrap_or_else(|| panic!("no backlinks: {v}"))
        .iter()
        .map(|b| {
            let s = |k: &str| b[k].as_str().unwrap_or_default().to_string();
            (s("kind"), s("key"))
        })
        .collect()
}

fn pair(kind: &str, key: &str) -> (String, String) {
    (kind.to_string(), key.to_string())
}

/// The `value`s of the `link_unknown` warnings of a write's answer.
fn unknown_links(v: &Value) -> Vec<String> {
    v["warnings"]
        .as_array()
        .expect("warnings")
        .iter()
        .filter(|w| w["code"] == "link_unknown")
        .map(|w| {
            format!(
                "{}:{}",
                w["field"].as_str().unwrap_or_default(),
                w["value"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

async fn link_rows(c: &Ctx) -> i64 {
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                "SELECT count(*) AS n FROM links",
            ))
            .await
            .expect("count")
            .expect("row");
    row.try_get("", "n").expect("n")
}

#[tokio::test]
async fn writes_replace_rows_and_warn_about_unknown_targets() {
    let c = Ctx::new("links-write").await;
    c.topic("t", None).await;
    let ghost = uuid::Uuid::new_v4();
    let body = format!(
        "[t](/topics/t) [t again](/topics/t#x) [m](/analyses/missing) [n](/news/{ghost}) \
         [bad](/analyses/Bad) [p](/topics/t/overview/p) [r](/topics/t/review) \
         [media](/api/media/0123456789abcdef.png) `[code](/analyses/code)`"
    );
    let a = c
        .analysis(
            "a",
            &["t"],
            json!({"body": body, "summary": "[s](/topics/nope)"}),
        )
        .await;
    assert_eq!(
        unknown_links(&a),
        [
            "summary:/topics/nope".to_string(),
            "body:/analyses/missing".into(),
            format!("body:/news/{ghost}"),
            "body:/topics/t/overview/p".into(),
            "body:/topics/t/review".into(),
            "body:/analyses/Bad".into(),
        ]
    );
    // Malformed paths are not stored; the rest is, the unknown targets too.
    assert_eq!(link_rows(&c).await, 6);
    let t = c.json("/api/topics/t").await;
    assert_eq!(backlinks(&t), [pair("analysis", "a")]);
    assert_eq!(t["backlinks"][0]["title"], "Analysis a");
    assert_eq!(t["backlinks_total"], 1);

    // A write without the body keeps the links (and warns again).
    let kept = c.ok("/api/analyses/a", json!({"title": "Renamed"})).await;
    assert_eq!(unknown_links(&kept).len(), 6);
    assert_eq!(
        c.json("/api/topics/t").await["backlinks"][0]["title"],
        "Renamed"
    );
    // A new body replaces them.
    let a = c
        .ok(
            "/api/analyses/a",
            json!({"body": "[t](/topics/t/overview/p)", "summary": null}),
        )
        .await;
    assert_eq!(unknown_links(&a), ["body:/topics/t/overview/p"]);
    assert_eq!(link_rows(&c).await, 1);
    assert_eq!(backlinks(&c.json("/api/topics/t").await), []);
}

/// t with page p and a review, analyses a and b, news n; a links to every
/// target kind, the others to b.
async fn web(c: &Ctx) -> String {
    c.topic("t", None).await;
    let n = c.news("https://example.com/n", "News N").await;
    c.analysis("b", &["t"], json!({"body": "[me](/analyses/b)"}))
        .await;
    c.ok(
        "/api/topics/t/overview/p",
        json!({"title": "Page P", "body": "[b](/analyses/b)"}),
    )
    .await;
    c.ok(
        "/api/topics/t/review",
        json!({"body": "[b](/analyses/b) [t](/topics/t)"}),
    )
    .await;
    c.ok(
        "/api/news",
        json!({"url": "https://example.com/n", "article_markdown": "[b](/analyses/b)"}),
    )
    .await;
    let body = format!(
        "[b](/analyses/b) [n](/news/{n}) [p](/topics/t/overview/p) [r](/topics/t/review) [t](/topics/t)"
    );
    let a = c.analysis("a", &["t"], json!({"body": body})).await;
    assert_eq!(
        unknown_links(&a),
        Vec::<String>::new(),
        "every target exists"
    );
    n
}

#[tokio::test]
async fn backlinks_of_every_target_kind() {
    let c = Ctx::new("links-back").await;
    let n = web(&c).await;
    let b = c.json("/api/analyses/b").await;
    // By kind, then title; b's own link to itself is not listed.
    assert_eq!(
        backlinks(&b),
        [
            pair("analysis", "a"),
            pair("news", &n),
            pair("overview_page", "t/p"),
            pair("review", "t"),
        ]
    );
    let titles: Vec<&str> = b["backlinks"]
        .as_array()
        .expect("list")
        .iter()
        .map(|x| x["title"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(titles, ["Analysis a", "News N", "Page P", "T"]);
    assert_eq!(b["backlinks_total"], 4);
    assert_eq!(
        backlinks(&c.json(&format!("/api/news/{n}")).await),
        [pair("analysis", "a")]
    );
    assert_eq!(
        backlinks(&c.json("/api/topics/t/overview/p").await),
        [pair("analysis", "a")]
    );
    assert_eq!(
        backlinks(&c.json("/api/topics/t/review").await),
        [pair("analysis", "a")]
    );
    // The topic: links to `/topics/t` only, not to its page or review.
    assert_eq!(
        backlinks(&c.json("/api/topics/t").await),
        [pair("analysis", "a"), pair("review", "t")]
    );
}

#[tokio::test]
async fn deleting_a_source_removes_its_backlinks() {
    let c = Ctx::new("links-del").await;
    let n = web(&c).await;
    assert_eq!(
        c.delete("/api/topics/t/overview/p").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        c.delete(&format!("/api/news/{n}")).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        backlinks(&c.json("/api/analyses/b").await),
        [pair("analysis", "a"), pair("review", "t")]
    );
    assert_eq!(
        c.delete("/api/analyses/a").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        backlinks(&c.json("/api/analyses/b").await),
        [pair("review", "t")]
    );
    // A topic delete takes its review (and pages) with their links; b's links stay.
    let res = c.call(Method::DELETE, "/api/topics/t", None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.text());
    assert_eq!(backlinks(&c.json("/api/analyses/b").await), []);
    assert_eq!(link_rows(&c).await, 1, "b → b");
}

#[tokio::test]
async fn a_target_created_later_resolves() {
    let c = Ctx::new("links-later").await;
    c.topic("t", None).await;
    let a = c
        .analysis(
            "a",
            &["t"],
            json!({"body": "[l](/analyses/later) [x](/topics/x)"}),
        )
        .await;
    assert_eq!(
        unknown_links(&a),
        ["body:/analyses/later", "body:/topics/x"]
    );
    let later = c.analysis("later", &["t"], json!({})).await;
    assert_eq!(
        backlinks(&later),
        [pair("analysis", "a")],
        "the upsert's answer too"
    );
    c.topic("x", None).await;
    assert_eq!(
        backlinks(&c.json("/api/topics/x").await),
        [pair("analysis", "a")]
    );
    // Now everything resolves.
    let again = c.ok("/api/analyses/a", json!({})).await;
    assert_eq!(unknown_links(&again), Vec::<String>::new());
}

#[tokio::test]
async fn external_urls_map_to_news_by_canonical_url() {
    let c = Ctx::new("links-news").await;
    c.topic("t", None).await;
    let n1 = c
        .news("https://www.example.com/a?utm_source=x", "First")
        .await;
    let body = "[a](https://example.com/a#part) [again](https://EXAMPLE.com/a?fbclid=1) \
        [same](https://example.com/a#part) [other](https://unknown.example/x) \
        ![img](https://example.com/a) <https://www.example.com/a>";
    let a = c.analysis("a", &["t"], json!({"body": body})).await;
    let linked = |v: &Value| -> Vec<(String, String)> {
        v["linked_news"]
            .as_array()
            .unwrap_or_else(|| panic!("no linked_news: {v}"))
            .iter()
            .map(|l| {
                (
                    l["url"].as_str().unwrap_or_default().into(),
                    l["id"].as_str().unwrap_or_default().into(),
                )
            })
            .collect()
    };
    let want = |urls: &[&str], id: &str| -> Vec<(String, String)> {
        urls.iter()
            .map(|u| ((*u).to_string(), id.to_string()))
            .collect()
    };
    assert_eq!(
        linked(&a),
        want(
            &[
                "https://example.com/a#part",
                "https://EXAMPLE.com/a?fbclid=1",
                "https://www.example.com/a"
            ],
            &n1
        )
    );
    assert_eq!(a["linked_news"][0]["title"], "First");
    assert_eq!(linked(&c.json("/api/analyses/a").await), linked(&a));
    // A news item: its summary and article, never itself.
    let n2 = c
        .ok(
            "/api/news",
            json!({"url": "https://example.com/b", "title": "Second",
                   "summary": "[self](https://example.com/b)",
                   "article_markdown": "[first](https://example.com/a)"}),
        )
        .await;
    assert_eq!(linked(&n2), want(&["https://example.com/a"], &n1));
    let page = c
        .ok(
            "/api/topics/t/overview/p",
            json!({"title": "P", "body": "[b](https://www.example.com/b)"}),
        )
        .await;
    let id2 = n2["id"].as_str().expect("id");
    assert_eq!(linked(&page), want(&["https://www.example.com/b"], id2));
    let review = c
        .ok(
            "/api/topics/t/review",
            json!({"body": "[a](https://example.com/a)"}),
        )
        .await;
    assert_eq!(linked(&review), want(&["https://example.com/a"], &n1));
}

#[tokio::test]
async fn links_stay_in_their_space() {
    let c = Ctx::new("links-iso").await;
    c.topic("t", None).await;
    c.news("https://example.com/mine", "Mine").await;
    let other = Fixture::new(&c.db.conn, "links-iso-b").await;
    for (path, body) in [
        ("/api/topics/t", json!({"title": "Theirs"})),
        ("/api/topics/x", json!({"title": "Only theirs"})),
        (
            "/api/news",
            json!({"url": "https://example.com/theirs", "title": "Theirs"}),
        ),
        (
            "/api/analyses/a",
            json!({"title": "A", "body": "[t](/topics/t) [a](/analyses/a) [m](https://example.com/mine)",
                   "relevance": "normal", "impact": "neutral", "confidence": "low",
                   "topics": ["t"]}),
        ),
    ] {
        let res = req(Method::PUT, &other.host(), path)
            .session(&other.editor.session)
            .json(body)
            .send(&c.app)
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{path}: {}", res.text());
    }
    let mine = c.json("/api/topics/t").await;
    assert_eq!(backlinks(&mine), [], "their analysis links their topic");
    let a = c
        .analysis(
            "a",
            &["t"],
            json!({"body": "[x](/topics/x) [n](https://example.com/theirs)"}),
        )
        .await;
    assert_eq!(
        unknown_links(&a),
        ["body:/topics/x"],
        "their topic is unknown here"
    );
    assert_eq!(a["linked_news"], json!([]), "their news is not mapped");
    assert_eq!(backlinks(&a), []);
}
