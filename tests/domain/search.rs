//! Full-text search: diacritics, ranking, snippets, filters.

use axum::http::StatusCode;
use serde_json::{Value, json};

use crate::{Ctx, field};

/// `(kind, key)` of the hits of `GET /api/search?{query}`.
async fn hits(c: &Ctx, query: &str) -> Vec<(String, String)> {
    let v = c.json(&format!("/api/search?{query}")).await;
    v["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|h| {
            (
                h["kind"].as_str().unwrap_or_default().to_string(),
                h["key"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect()
}

fn sorted(mut v: Vec<(String, String)>) -> Vec<(String, String)> {
    v.sort();
    v
}

fn hit(kind: &str, key: &str) -> (String, String) {
    (kind.to_string(), key.to_string())
}

#[tokio::test]
async fn search_ignores_diacritics_and_filters() {
    let c = Ctx::new("search").await;
    c.topic("econ", None).await;
    c.topic("cz", Some("econ")).await;
    c.topic("other", None).await;
    c.tag("ekonomika").await;
    c.analysis(
        "dluh",
        &["cz"],
        json!({"title": "Zadluženost firem roste", "tags": ["ekonomika"],
               "keywords": ["Ekonomika"], "relevance": "high",
               "body": "Podniky si půjčují víc."}),
    )
    .await;
    let news = c
        .news("https://hn.cz/dluh", "Rekordní zadluženost domácností")
        .await;
    c.ok(
        "/api/topics/econ/overview/stav",
        json!({"title": "Stav", "body": "Celková **zadluženost** státu klesá."}),
    )
    .await;
    c.ok(
        "/api/topics/econ/review",
        json!({"body": "Zadluženost v review se nehledá."}),
    )
    .await;
    c.analysis("jine", &["other"], json!({"title": "Něco jiného"}))
        .await;

    let all = c.json("/api/search?q=zadluzenost").await;
    assert_eq!(all["total"], 3);
    let kinds: Vec<(String, String)> = all["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|h| {
            (
                h["kind"].as_str().unwrap_or_default().into(),
                h["key"].as_str().unwrap_or_default().into(),
            )
        })
        .collect();
    assert_eq!(
        sorted(kinds),
        [
            hit("analysis", "dluh"),
            hit("news", &news),
            hit("overview", "econ/stav")
        ]
    );
    // A title match ranks above a body match.
    assert_ne!(all["items"][0]["kind"], "overview");
    let overview: &Value = all["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|h| h["kind"] == "overview")
        .expect("overview hit");
    assert_eq!(overview["topic"], "econ");
    assert!(
        overview["snippet"]
            .as_str()
            .unwrap_or_default()
            .contains("<b>zadluženost</b>"),
        "{overview}"
    );
    // Accented queries match too.
    assert_eq!(c.json("/api/search?q=ZADLUŽENOST").await["total"], 3);
    assert_eq!(hits(&c, "q=pujcuji").await, [hit("analysis", "dluh")]);
    let by_keyword = c.json("/api/search?q=ekonomika").await;
    assert_eq!(by_keyword["total"], 1, "keywords");
    assert_eq!(by_keyword["items"][0]["key"], "dluh");
    assert!(
        by_keyword["items"][0]["snippet"]
            .as_str()
            .unwrap_or_default()
            .contains("<b>ekonomika</b>"),
        "a keyword-only hit highlights the keyword: {by_keyword}"
    );

    assert_eq!(
        hits(&c, "q=zadluzenost&kind=news").await,
        [hit("news", &news)]
    );
    assert_eq!(
        sorted(hits(&c, "q=zadluzenost&topic=econ").await),
        [hit("analysis", "dluh"), hit("overview", "econ/stav")],
        "descendants; the news is not linked"
    );
    assert_eq!(hits(&c, "q=zadluzenost&topic=other").await, []);
    assert_eq!(
        hits(&c, "q=zadluzenost&tag=ekonomika").await,
        [hit("analysis", "dluh")]
    );
    assert_eq!(hits(&c, "q=zadluzenost&relevance=critical").await, []);
    assert_eq!(
        hits(&c, "q=zadluzenost&relevance=high").await,
        [hit("analysis", "dluh")]
    );
    assert_eq!(
        hits(&c, "q=zadluzenost&status=new").await,
        [hit("news", &news)]
    );
    assert_eq!(
        hits(&c, "q=zadluzenost&status=active").await,
        [hit("analysis", "dluh")]
    );
    assert_eq!(hits(&c, "q=zadluzenost&status=retracted").await, []);
    assert_eq!(
        hits(&c, "q=zadluzenost&since=2999-01-01T00:00:00Z").await,
        []
    );
    assert_eq!(
        c.json("/api/search?q=zadluzenost&until=2999-01-01T00:00:00Z")
            .await["total"],
        3
    );
    assert_eq!(
        hits(&c, "q=zadluzenost%20-firem").await.len(),
        2,
        "web search syntax"
    );
    let page = c.json("/api/search?q=zadluzenost&limit=1&offset=1").await;
    assert_eq!(
        (
            page["total"].as_u64(),
            page["items"].as_array().map(Vec::len)
        ),
        (Some(3), Some(1))
    );

    assert_eq!(field(&c.get("/api/search").await, "q"), "required");
    assert_eq!(field(&c.get("/api/search?q=%20").await, "q"), "required");
    assert_eq!(
        c.get("/api/search?q=x&status=bogus").await.status,
        StatusCode::BAD_REQUEST,
        "a typed enum, like `kind`"
    );
    assert_eq!(
        c.json("/api/search?q=zadluzenost&status=any").await["total"],
        3
    );
    assert_eq!(
        field(&c.get("/api/search?q=x&limit=51").await, "limit"),
        "out_of_range"
    );
    assert!(c.get("/api/search?q=x&limit=50").await.status.is_success());
    // A topic of another space is unknown here, exactly like a missing one.
    c.foreign_topic("search-other", "foreign").await;
    for path in [
        "/api/search?q=x&topic=foreign",
        "/api/news?topic=foreign",
        "/api/analyses?topic=foreign",
    ] {
        assert_eq!(field(&c.get(path).await, "topic"), "unknown", "{path}");
    }
}

#[tokio::test]
async fn a_title_match_ranks_strictly_above_a_body_match() {
    let c = Ctx::new("ranking").await;
    c.topic("t", None).await;
    c.analysis(
        "in-title",
        &["t"],
        json!({"title": "Kvantové počítače", "body": "Nic dalšího."}),
    )
    .await;
    // Written later: the newer hit would win a tie.
    c.analysis(
        "in-body",
        &["t"],
        json!({"title": "Jiné téma", "body": "Zmínka o kvantové fyzice."}),
    )
    .await;
    let v = c.json("/api/search?q=kvantove&kind=analysis").await;
    let items = v["items"].as_array().expect("items");
    let ranked: Vec<(&str, f64)> = items
        .iter()
        .map(|h| {
            (
                h["key"].as_str().unwrap_or_default(),
                h["rank"].as_f64().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        ranked.iter().map(|r| r.0).collect::<Vec<_>>(),
        ["in-title", "in-body"]
    );
    assert!(ranked[0].1 > ranked[1].1, "{ranked:?}");
}
