//! A fetched article replaces the links of the text it replaces.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::Ctx;

fn backlinks(v: &Value) -> usize {
    v["backlinks"].as_array().map_or(0, Vec::len)
}

#[tokio::test]
async fn a_fetched_article_drops_the_links_of_the_written_one() {
    let c = Ctx::new("article-links").await;
    let res = c
        .call(Method::PUT, "/api/topics/t", Some(json!({"title": "T"})))
        .await;
    assert!(res.status.is_success(), "{}", res.text());
    let url = format!("{}/img/article", c.srv.local);
    let body = json!({"url": url, "title": "Pics", "article_markdown": "See [t](/topics/t)."});
    let res = c.call(Method::PUT, "/api/news", Some(body)).await;
    assert!(res.status.is_success(), "{}", res.text());
    let id = res.json()["id"].as_str().expect("id").to_string();
    assert_eq!(backlinks(&c.json("/api/topics/t").await), 1);

    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(c.fetch_articles().await, 1);
    let n = c.json(&format!("/api/news/{id}")).await;
    assert_eq!(n["article_source"], "html", "{n}");
    assert_eq!(backlinks(&c.json("/api/topics/t").await), 0);
}
