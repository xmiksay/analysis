//! Tag filters on every kind (lists and search), keywords in full-text search,
//! and tags across spaces.

use serde_json::json;

use crate::{Ctx, field, keys, tag_slugs};

/// `(kind, key)` of the hits of `GET /api/search?{query}`, sorted.
async fn hits(c: &Ctx, query: &str) -> Vec<(String, String)> {
    let v = c.json(&format!("/api/search?{query}")).await;
    let mut out: Vec<(String, String)> = v["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|h| {
            (
                h["kind"].as_str().unwrap_or_default().to_string(),
                h["key"].as_str().unwrap_or_default().to_string(),
            )
        })
        .collect();
    out.sort();
    out
}

fn hit(kind: &str, key: &str) -> (String, String) {
    (kind.to_string(), key.to_string())
}

#[tokio::test]
async fn tag_filters_per_kind() {
    let c = Ctx::new("tagfilter").await;
    c.tag("zeleznice").await;
    c.tag("other").await;
    c.ok(
        "/api/topics/t",
        json!({"title": "T", "tags": ["zeleznice"]}),
    )
    .await;
    let tagged = json!(["zeleznice"]);
    c.analysis("a", &["t"], json!({"title": "Vlaky jezdí", "tags": tagged}))
        .await;
    c.analysis(
        "b",
        &["t"],
        json!({"title": "Vlaky stojí", "tags": ["other"]}),
    )
    .await;
    let n1 = c
        .ok(
            "/api/news",
            json!({"url": "https://x.cz/1", "title": "Vlaky A", "tags": tagged}),
        )
        .await["id"]
        .as_str()
        .expect("id")
        .to_string();
    c.news("https://x.cz/2", "Vlaky B").await;
    c.ok(
        "/api/topics/t/overview/p1",
        json!({"title": "Vlaky", "body": "B", "tags": tagged}),
    )
    .await;
    c.ok(
        "/api/topics/t/overview/p2",
        json!({"title": "Vlaky", "body": "B"}),
    )
    .await;

    assert_eq!(
        keys(&c.json("/api/analyses?tag=zeleznice").await, "slug"),
        ["a"]
    );
    assert_eq!(
        keys(&c.json("/api/analyses?tag=%20Zeleznice").await, "slug"),
        ["a"],
        "normalized"
    );
    assert_eq!(
        keys(&c.json("/api/news?tag=zeleznice").await, "id"),
        [n1.as_str()]
    );
    assert_eq!(c.json("/api/news").await["total"], 2);
    assert_eq!(
        hits(&c, "q=vlaky&tag=zeleznice").await,
        [
            hit("analysis", "a"),
            hit("news", &n1),
            hit("overview", "t/p1")
        ],
        "every kind"
    );
    assert_eq!(hits(&c, "q=vlaky").await.len(), 6);
    assert_eq!(
        hits(&c, "q=vlaky&tag=zeleznice&kind=overview").await,
        [hit("overview", "t/p1")]
    );
    // Tags are filters, not indexed text.
    assert_eq!(hits(&c, "q=zeleznice").await, []);
    for path in [
        "/api/analyses?tag=nope",
        "/api/news?tag=nope",
        "/api/search?q=vlaky&tag=nope",
    ] {
        assert_eq!(field(&c.get(path).await, "tag"), "unknown", "{path}");
    }
}

#[tokio::test]
async fn keywords_are_searchable() {
    let c = Ctx::new("keywords").await;
    c.topic("t", None).await;
    let a = c
        .analysis(
            "dluh",
            &["t"],
            json!({"title": "Firmy", "body": "Text.", "keywords": [" Zadluženost státu ", "ČNB"]}),
        )
        .await;
    assert_eq!(a["keywords"], json!(["zadluženost státu", "čnb"]));
    c.analysis("jine", &["t"], json!({"title": "Jiné"})).await;
    assert_eq!(hits(&c, "q=zadluzenost").await, [hit("analysis", "dluh")]);
    assert_eq!(hits(&c, "q=CNB").await, [hit("analysis", "dluh")]);
    assert_eq!(
        keys(&c.json("/api/analyses?q=statu").await, "slug"),
        ["dluh"]
    );
    let list = c.json("/api/analyses?q=zadluzenost").await;
    assert_eq!(
        list["items"][0]["keywords"],
        json!(["zadluženost státu", "čnb"])
    );
    // A keyword (weight B) ranks above a body match (weight C).
    c.analysis(
        "v-textu",
        &["t"],
        json!({"title": "Jiné téma", "body": "Zadluženost se zmiňuje."}),
    )
    .await;
    let v = c.json("/api/search?q=zadluzenost").await;
    assert_eq!(keys(&v, "key"), ["dluh", "v-textu"]);
}

#[tokio::test]
async fn a_tag_of_another_space_is_unknown() {
    let c = Ctx::new("tagspace").await;
    c.foreign_put("tagspace-other", "/api/tags/foreign", json!({"name": "F"}))
        .await;
    c.topic("t", None).await;
    let a = c.analysis("a", &["t"], json!({"tags": ["foreign"]})).await;
    assert_eq!(tag_slugs(&a), Vec::<String>::new());
    assert_eq!(a["warnings"][0]["value"], "foreign");
    assert_eq!(c.json("/api/tags").await["total"], 0);
    for path in [
        "/api/analyses?tag=foreign",
        "/api/news?tag=foreign",
        "/api/search?q=x&tag=foreign",
    ] {
        assert_eq!(field(&c.get(path).await, "tag"), "unknown", "{path}");
    }
    // Deleting it here is a 404; the other space keeps it.
    assert_eq!(
        c.delete("/api/tags/foreign").await.status,
        axum::http::StatusCode::NOT_FOUND
    );
}
