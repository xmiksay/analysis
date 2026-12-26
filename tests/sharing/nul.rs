//! A NUL byte (`%00`) or another impossible value in a path parameter of an
//! anonymous route (and of the image routes behind a login) is the uniform
//! 404 before the database: never a 500 nor an ERROR line (Postgres refuses
//! a NUL in a text bind).

use axum::http::{Method, StatusCode};
use serde_json::json;

use super::Ctx;
use crate::common::logs;
use crate::common::request::req;

#[tokio::test]
async fn impossible_path_values_are_404_without_an_error() {
    let c = Ctx::new("nul").await;
    let p = &c.p;
    c.analysis(p, "a", "Body").await;
    c.publish(p, false).await;
    let res = c
        .call(
            p,
            &p.editor,
            Method::POST,
            "/api/shares",
            Some(json!({"kind": "analysis", "key": "a"})),
        )
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let token = res.json()["share"]["token"]
        .as_str()
        .expect("token")
        .to_string();
    let id = uuid::Uuid::new_v4();
    let sha = "a".repeat(64);

    let (logs, _guard) = logs::capture();
    let space = &p.space.slug;
    let anonymous = [
        "/p/a%00b/".to_string(),
        "/p/a%00b/analyses/a".into(),
        "/p/a%00b/sitemap.xml".into(),
        format!("/p/{space}/analyses/a%00"),
        format!("/p/{space}/topics/t%00"),
        format!("/p/{space}/topics/t/overview/x%00"),
        format!("/p/{space}/digests/x%00"),
        format!("/p/{space}/analyses/a/blocks/0%00"),
        format!("/p/{space}/figures/{id}/{}%00", &sha[1..]),
        format!("/p/{space}/figures/{id}/x%00"),
        format!("/p/{space}/media/3fa9c0d1e2b4a5f%00"),
        format!("/p/{space}/media/x%00"),
        "/s/x%00".into(),
        "/s/x%00/pdf".into(),
        "/s/x%00/img/y".into(),
        format!("/s/{token}/img/{}%00", &sha[1..]),
        format!("/s/{token}/img/x%00"),
    ];
    for path in &anonymous {
        let res = c.web(path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}: {}", res.text());
    }
    // A feed token's shape is checked before the database.
    let feed = req(
        Method::GET,
        &p.host(),
        &format!("/feeds/{space}/digests.atom?token=af_%00"),
    )
    .send(&c.app)
    .await;
    assert_eq!(feed.status, StatusCode::NOT_FOUND);
    // The image routes behind a login share the checks.
    for path in [
        "/api/media/3fa9c0d1e2b4a5f%00".to_string(),
        format!("/api/attachments/{id}/figures/{}%00", &sha[1..]),
        format!("/api/shared/{space}/media/x%00"),
    ] {
        let res = c.read(p, &path).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{path}: {}", res.text());
    }
    let text = logs.text();
    assert!(!text.contains("ERROR"), "{text}");
}
