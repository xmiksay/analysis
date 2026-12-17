//! Overview pages and reviews: versioning, no-op writes, staleness, work queue.

use axum::http::StatusCode;
use serde_json::json;

use crate::{Ctx, keys};

#[tokio::test]
async fn page_versions() {
    let c = Ctx::new("pages").await;
    c.topic("t", None).await;
    let path = "/api/topics/t/overview/intro";
    let res = c
        .put(
            path,
            json!({"title": "Intro", "summary": "S1", "body": "Body 1"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let v1 = res.json();
    assert_eq!(v1["kind"], "page");
    assert_eq!(v1["author"]["label"], "editor");
    assert_eq!(v1["author"]["user_id"], c.f.editor.user.id.to_string());
    assert_eq!(v1["position"], 0);
    assert_eq!(v1["stale"], false);

    // Same summary and body: no new version, the title and position still change.
    let same = c
        .ok(
            path,
            json!({"title": "Introduction", "summary": "S1", "body": "Body 1", "position": 5}),
        )
        .await;
    assert_eq!(same["version_id"], v1["version_id"]);
    assert_eq!(
        (&same["title"], &same["position"]),
        (&json!("Introduction"), &json!(5))
    );

    // A changed body by an API token: a new version authored by the token.
    let res = crate::common::request::req(axum::http::Method::PUT, &c.f.host(), path)
        .bearer(&c.f.editor_token)
        .json(json!({"title": "Introduction", "summary": "S2", "body": "Body 2"}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let v2 = res.json();
    assert_ne!(v2["version_id"], v1["version_id"]);
    assert_eq!(v2["author"]["label"], "API token Editor token");
    assert_eq!(v2["author"]["user_id"], serde_json::Value::Null);
    assert_eq!(v2["position"], 5, "kept when omitted");

    let versions = c.json(&format!("{path}/versions")).await;
    assert_eq!(versions["total"], 2);
    assert_eq!(keys(&versions, "summary"), ["S2", "S1"]);
    assert_eq!(versions["items"][0]["current"], true);
    assert!(versions["items"][0].get("body").is_none());
    let old = c
        .json(&format!(
            "{path}/versions/{}",
            v1["version_id"].as_str().expect("id")
        ))
        .await;
    assert_eq!(
        (&old["body"], &old["current"]),
        (&json!("Body 1"), &json!(false))
    );

    // A second page goes last (highest position + 1); a version id of another
    // page is not found.
    let other = c
        .ok(
            "/api/topics/t/overview/outlook",
            json!({"title": "Outlook", "body": "x"}),
        )
        .await;
    assert_eq!(other["position"], 6);
    let foreign = other["version_id"].as_str().expect("id");
    assert_eq!(
        c.get(&format!("{path}/versions/{foreign}")).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        c.get(&format!("{path}/versions/nope")).await.status,
        StatusCode::NOT_FOUND
    );

    let detail = c.json("/api/topics/t").await;
    assert_eq!(
        keys(&json!({"items": detail["pages"]}), "slug"),
        ["intro", "outlook"]
    );

    assert_eq!(c.delete(path).await.status, StatusCode::NO_CONTENT);
    assert_eq!(c.get(path).await.status, StatusCode::NOT_FOUND);
    assert_eq!(
        c.get(&format!("{path}/versions")).await.status,
        StatusCode::NOT_FOUND
    );
    let res = c
        .put(
            "/api/topics/t/overview/Bad",
            json!({"title": "x", "body": "x"}),
        )
        .await;
    assert_eq!(crate::field(&res, "slug"), "invalid_chars");
    let res = c
        .put(
            "/api/topics/nope/overview/p",
            json!({"title": "x", "body": "x"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn staleness_review_and_work_queue() {
    let c = Ctx::new("stale").await;
    c.topic("t", None).await;
    c.topic("child", Some("t")).await;
    c.topic("other", None).await;
    let page = "/api/topics/t/overview/intro";
    c.ok(page, json!({"title": "Intro", "body": "v1"})).await;
    assert_eq!(
        c.get("/api/topics/t/review").await.status,
        StatusCode::NOT_FOUND
    );
    let queue = c.json("/api/work-queue").await;
    assert_eq!(queue["stale"], json!([]));
    assert_eq!(queue["new_news"], 0);

    // An analysis of a subtopic makes the parent's page and review stale.
    c.analysis("a", &["child"], json!({})).await;
    let p = c.json(page).await;
    assert_eq!(
        (&p["stale"], &p["newer_analyses"]),
        (&json!(true), &json!(1))
    );
    let detail = c.json("/api/topics/t").await;
    assert_eq!(detail["pages"][0]["stale"], true);
    assert_eq!(
        (&detail["review"]["exists"], &detail["review"]["stale"]),
        (&json!(false), &json!(true))
    );
    let queue = c.json("/api/work-queue").await;
    let items: Vec<(String, String, String, bool)> = queue["stale"]
        .as_array()
        .expect("stale")
        .iter()
        .map(|i| {
            (
                i["topic"].as_str().unwrap_or_default().into(),
                i["kind"].as_str().unwrap_or_default().into(),
                i["page"].as_str().unwrap_or_default().into(),
                i["exists"].as_bool().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(
        items,
        [
            ("child".into(), "review".into(), String::new(), false),
            ("t".into(), "page".into(), "intro".into(), true),
            ("t".into(), "review".into(), String::new(), false),
        ]
    );

    // Rewriting the page clears it; a no-op write would not have.
    c.ok(page, json!({"title": "Intro", "body": "v2"})).await;
    assert_eq!(c.json(page).await["stale"], false);
    let res = c
        .put(
            "/api/topics/t/review",
            json!({"summary": "Trends", "body": "Up"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    let review = c.json("/api/topics/t/review").await;
    assert_eq!(
        (&review["kind"], &review["slug"], &review["stale"]),
        (&json!("review"), &serde_json::Value::Null, &json!(false))
    );
    let same = c
        .ok(
            "/api/topics/t/review",
            json!({"summary": "Trends", "body": "Up"}),
        )
        .await;
    assert_eq!(same["version_id"], review["version_id"]);
    let res = c
        .put(
            "/api/topics/t/review",
            json!({"summary": "Trends", "body": "Down"}),
        )
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let versions = c.json("/api/topics/t/review/versions").await;
    assert_eq!(versions["total"], 2);
    let first = versions["items"][1]["id"].as_str().expect("id");
    assert_eq!(
        c.json(&format!("/api/topics/t/review/versions/{first}"))
            .await["body"],
        "Up"
    );

    // A newer analysis update → stale again; superseded / retracted ones do not count.
    c.analysis("a", &["child"], json!({"title": "Updated"}))
        .await;
    assert_eq!(c.json(page).await["newer_analyses"], 1);
    c.ok(page, json!({"title": "Intro", "body": "v3"})).await;
    c.analysis("a", &["child"], json!({"status": "retracted"}))
        .await;
    assert_eq!(c.json(page).await["stale"], false);
    c.analysis("b", &["other"], json!({})).await;
    assert_eq!(c.json(page).await["stale"], false, "another branch");

    c.news("https://hn.cz/1", "News").await;
    let queue = c.json("/api/work-queue").await;
    assert_eq!(queue["new_news"], 1);
    let topics: Vec<&str> = queue["stale"]
        .as_array()
        .expect("stale")
        .iter()
        .filter_map(|i| i["topic"].as_str())
        .collect();
    assert_eq!(
        topics,
        ["other"],
        "only b is active: other's review was never written"
    );
}
