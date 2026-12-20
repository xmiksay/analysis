//! The summaries of a followed space's lists (analyses, a topic's overview
//! pages) are made readable like its other texts, each with its own cross
//! links; for the reader (`/@{space}/…`) and the public web (`/p/{space}/…`).

use analysis::sharing::read::{self, Style};
use analysis::sharing::scope;
use analysis::sharing::views::SharedAnalysesQuery;
use serde_json::{Value, json};

use super::Ctx;

fn cross(v: &Value) -> Vec<(String, bool)> {
    v["cross_links"]
        .as_array()
        .expect("cross_links")
        .iter()
        .map(|l| {
            (
                l["path"].as_str().unwrap_or_default().into(),
                l["available"] == true,
            )
        })
        .collect()
}

#[tokio::test]
async fn list_summaries_are_rewritten_for_the_reader_and_the_web() {
    let c = Ctx::new("sm").await;
    let (r, p) = (&c.r, &c.p);
    let news = c
        .write(
            p,
            "/api/news",
            json!({"url": "https://news.example/1", "title": "N"}),
        )
        .await;
    let id = news["id"].as_str().expect("id").to_string();
    c.analysis(p, "b", "Other.").await;
    c.analysis(p, "a", "Body.").await;
    let summary = format!(
        "See [b](/analyses/b), [n](/news/{id}), [mine](/@sm-r/analyses/own) \
         and [z](/@nope/analyses/z)."
    );
    c.write(p, "/api/analyses/a", json!({"summary": summary}))
        .await;
    c.write(
        p,
        "/api/topics/t/overview/pg",
        json!({"title": "Page", "summary": "[a](/analyses/a)", "body": "B"}),
    )
    .await;
    c.analysis(r, "own", "Mine.").await;
    c.trust().await;

    let list = c.json(r, "/api/shared/sm-p/analyses").await;
    let items = list["items"].as_array().expect("items");
    let a = items.iter().find(|i| i["slug"] == "a").expect("a");
    assert_eq!(
        a["summary"],
        "See [b](</@sm-p/analyses/b>), [n](<https://news.example/1>), \
         [mine](</analyses/own>) and [z](/@nope/analyses/z)."
    );
    assert_eq!(
        cross(a),
        [
            ("/@sm-r/analyses/own".into(), true),
            ("/@nope/analyses/z".into(), false)
        ]
    );
    let b = items.iter().find(|i| i["slug"] == "b").expect("b");
    assert!(cross(b).is_empty(), "each item has its own cross links");

    let topic = c.json(r, "/api/shared/sm-p/topics/t").await;
    assert_eq!(topic["pages"][0]["summary"], "[a](</@sm-p/analyses/a>)");
    assert_eq!(topic["pages"][0]["cross_links"], json!([]));

    // The public web: `/p/{space}/…`, a cross link it may not open as text.
    c.publish(p, false).await;
    let publisher = scope::public(&c.db.conn, "sm-p").await.expect("public");
    let web = read::analyses(
        &c.db.conn,
        &publisher,
        &Style::Web,
        &SharedAnalysesQuery::default(),
    )
    .await
    .expect("web list");
    let a = web.items.iter().find(|i| i.slug == "a").expect("a");
    assert_eq!(
        a.summary,
        "See [b](</p/sm-p/analyses/b>), [n](<https://news.example/1>), mine and z."
    );
    let topic = read::topic(&c.db.conn, &publisher, &Style::Web, "t")
        .await
        .expect("web topic");
    assert_eq!(topic.pages[0].summary, "[a](</p/sm-p/analyses/a>)");
    // The page lists them as plain text: no publisher-relative path leaks.
    let html = c.web("/p/sm-p/").await.text();
    assert!(html.contains("See b, n, mine and z."), "{html}");
    assert!(!html.contains("/news/") && !html.contains("/@"), "{html}");
}
