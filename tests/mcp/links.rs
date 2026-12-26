//! The link fields over MCP: the same DTOs as REST (checked against the
//! output schemas by `Client::ok`), warnings for unknown targets.

use serde_json::{Value, json};

use crate::Ctx;

fn keys(v: &Value) -> Vec<String> {
    v["backlinks"]
        .as_array()
        .unwrap_or_else(|| panic!("no backlinks: {v}"))
        .iter()
        .map(|b| {
            format!(
                "{}:{}",
                b["kind"].as_str().unwrap_or_default(),
                b["key"].as_str().unwrap_or_default()
            )
        })
        .collect()
}

#[tokio::test]
async fn get_tools_show_backlinks() {
    let c = Ctx::new("mcp-links").await;
    let e = c.editor();
    e.ok("upsert_topic", json!({"slug": "t", "title": "T"}))
        .await;
    let news = e
        .ok(
            "upsert_news",
            json!({"url": "https://example.com/n", "title": "N"}),
        )
        .await;
    let id = news["id"].as_str().expect("id").to_string();
    e.ok(
        "upsert_overview_page",
        json!({"topic": "t", "slug": "p", "title": "P", "body": "[a](/analyses/a)"}),
    )
    .await;
    let body = format!(
        "[t](/topics/t) [p](/topics/t/overview/p) [n](/news/{id}) [r](/topics/t/review) \
         [news](https://www.example.com/n)"
    );
    let a = e
        .ok(
            "upsert_analysis",
            json!({"slug": "a", "title": "A", "body": body, "relevance": "high",
                   "impact": "positive", "confidence": "medium", "topics": ["t"]}),
        )
        .await;
    assert_eq!(a["warnings"][0]["code"], "link_unknown", "{a}");
    assert_eq!(a["warnings"][0]["value"], "/topics/t/review");
    assert_eq!(keys(&a), ["overview_page:t/p"]);
    assert_eq!(a["linked_news"][0]["id"], id.as_str());
    let review = e
        .ok(
            "upsert_review",
            json!({"topic": "t", "body": "[a](/analyses/a)"}),
        )
        .await;
    assert_eq!(keys(&review), ["analysis:a"]);

    let got = e.ok("get_analysis", json!({"slug": "a"})).await;
    assert_eq!(got, c.json("/api/analyses/a").await, "= REST");
    assert_eq!(keys(&got), ["overview_page:t/p", "review:t"]);
    assert_eq!(
        keys(&e.ok("get_topic", json!({"slug": "t"})).await),
        ["analysis:a"]
    );
    assert_eq!(
        keys(
            &e.ok("get_overview_page", json!({"topic": "t", "slug": "p"}))
                .await
        ),
        ["analysis:a"]
    );
    assert_eq!(
        keys(&e.ok("get_news", json!({"id": id})).await),
        ["analysis:a"]
    );
}
