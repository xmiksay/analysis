//! Full-text search: diacritics, ranking, snippets, filters.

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
    c.analysis(
        "dluh",
        &["cz"],
        json!({"title": "Zadluženost firem roste", "tags": ["Ekonomika"], "relevance": "high",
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
    assert_eq!(
        hits(&c, "q=ekonomika").await,
        [hit("analysis", "dluh")],
        "tags"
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
        field(&c.get("/api/search?q=x&status=bogus").await, "status"),
        "invalid"
    );
}
