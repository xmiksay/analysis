//! One slug, several targets: a topic and its review are linked apart; the
//! paths as the SPA router matches them (trailing `/`, case of fixed
//! segments) and repeated links are one link.

use serde_json::{Value, json};

use crate::Ctx;

fn kinds(v: &Value, field: &str) -> Vec<String> {
    v[field]
        .as_array()
        .unwrap_or_else(|| panic!("no {field}: {v}"))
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

fn unknown(v: &Value) -> Vec<String> {
    v["warnings"]
        .as_array()
        .expect("warnings")
        .iter()
        .filter(|w| w["code"] == "link_unknown")
        .map(|w| w["value"].as_str().unwrap_or_default().to_string())
        .collect()
}

#[tokio::test]
async fn a_topic_and_its_review_are_two_targets() {
    let c = Ctx::new("links-keys").await;
    c.topic("t", None).await;
    let mut body = String::from(
        "[t](/topics/t) [r](/topics/t/review) [T](/Topics/t/) [R](/topics/t/Review/)\n",
    );
    for _ in 0..500 {
        body.push_str("[again](/topics/t) [again](/topics/t/review)\n");
    }
    let a = c.analysis("a", &["t"], json!({"body": body})).await;
    // No review yet: only its link is unknown, once.
    assert_eq!(unknown(&a), ["/topics/t/review"]);
    assert_eq!(
        kinds(&c.json("/api/topics/t").await, "backlinks"),
        ["analysis:a"]
    );

    c.ok("/api/topics/t/review", json!({"body": "Review."}))
        .await;
    assert_eq!(
        kinds(&c.json("/api/topics/t/review").await, "backlinks"),
        ["analysis:a"]
    );
    assert_eq!(
        kinds(&c.json("/api/topics/t").await, "backlinks"),
        ["analysis:a"]
    );
    let a = c.analysis("a", &["t"], json!({"title": "Renamed"})).await;
    assert!(unknown(&a).is_empty(), "{a}");
}
