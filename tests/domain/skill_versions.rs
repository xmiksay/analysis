//! Skill versions: one per changed text with its author, none for an unchanged
//! write, the list and one version, the restore, the cascade on delete and the
//! roles of the writes.

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::request::req;
use crate::{Ctx, keys};

fn id(v: &Value) -> &str {
    v["version_id"].as_str().expect("version_id")
}

#[tokio::test]
async fn skill_versions_and_restore() {
    let c = Ctx::new("skill-versions").await;
    let path = "/api/skills/triage";
    let v1 = c
        .ok(
            path,
            json!({"name": "Triage", "description": "When", "body": "1. Read"}),
        )
        .await;
    assert_eq!(v1["author"]["label"], "editor");
    assert_eq!(v1["author"]["user_id"], c.f.editor.user.id.to_string());

    // An unchanged write (also one of the stored text as sent) stores no version.
    for body in [json!({}), json!({"name": "Triage", "body": "1. Read"})] {
        let same = c.ok(path, body).await;
        assert_eq!(id(&same), id(&v1));
    }

    // A changed text by an API token: a version authored by the token.
    let res = req(Method::PUT, &c.f.host(), path)
        .bearer(&c.f.editor_token)
        .json(json!({"description": "When new news"}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let v2 = res.json();
    assert_ne!(id(&v2), id(&v1));
    assert_eq!(v2["author"]["label"], "API token Editor token");
    assert_eq!(v2["author"]["user_id"], Value::Null);
    assert!(v2["author"]["token_id"].is_string());
    let v3 = c.ok(path, json!({"name": "Triage 2"})).await;

    let list = c.json(&format!("{path}/versions")).await;
    assert_eq!(list["total"], 3);
    assert_eq!(keys(&list, "id"), [id(&v3), id(&v2), id(&v1)]);
    assert_eq!(keys(&list, "name"), ["Triage 2", "Triage", "Triage"]);
    assert_eq!(list["items"][0]["current"], true);
    assert_eq!(list["items"][1]["current"], false);
    assert!(list["items"][0].get("body").is_none());
    let page = c.json(&format!("{path}/versions?limit=1&offset=2")).await;
    assert_eq!(keys(&page, "id"), [id(&v1)]);
    let old = c.json(&format!("{path}/versions/{}", id(&v1))).await;
    assert_eq!(
        (&old["description"], &old["body"], &old["current"]),
        (&json!("When"), &json!("1. Read"), &json!(false))
    );

    // Restore: the old text as a new current version by the restorer.
    let viewer = req(
        Method::POST,
        &c.f.host(),
        &format!("{path}/versions/{}/restore", id(&v1)),
    )
    .session(&c.f.viewer.session)
    .send(&c.app)
    .await;
    assert_eq!(viewer.status, StatusCode::FORBIDDEN);
    let res = req(
        Method::POST,
        &c.f.host(),
        &format!("{path}/versions/{}/restore", id(&v1)),
    )
    .bearer(&c.f.editor_token)
    .send(&c.app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let restored = res.json();
    assert_eq!(
        (&restored["name"], &restored["description"]),
        (&json!("Triage"), &json!("When"))
    );
    assert!(![id(&v1), id(&v2), id(&v3)].contains(&id(&restored)));
    assert_eq!(restored["author"]["label"], "API token Editor token");
    assert_eq!(restored["created_at"], v1["created_at"]);
    // Restoring the text that is current is a no-op.
    let again = c
        .call(
            Method::POST,
            &format!("{path}/versions/{}/restore", id(&v1)),
            None,
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(id(&again.json()), id(&restored));
    assert_eq!(c.json(&format!("{path}/versions")).await["total"], 4);

    for bad in [
        format!("{path}/versions/nope"),
        format!("{path}/versions/{}", uuid::Uuid::new_v4()),
        format!("/api/skills/gone/versions/{}", id(&v1)),
        "/api/skills/gone/versions".into(),
    ] {
        assert_eq!(c.get(&bad).await.status, StatusCode::NOT_FOUND, "{bad}");
    }
    let unknown = format!("{path}/versions/{}/restore", uuid::Uuid::new_v4());
    let res = c.call(Method::POST, &unknown, None).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // A version of another skill is not this one's.
    let other = c
        .ok(
            "/api/skills/other",
            json!({"name": "O", "description": "D", "body": "B"}),
        )
        .await;
    let foreign = format!("{path}/versions/{}", id(&other));
    assert_eq!(c.get(&foreign).await.status, StatusCode::NOT_FOUND);
    let res = c
        .call(Method::POST, &format!("{foreign}/restore"), None)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);

    // Deleting the skill deletes its versions: a new one of the slug starts over.
    assert_eq!(c.delete(path).await.status, StatusCode::NO_CONTENT);
    c.ok(path, json!({"name": "N", "description": "D", "body": "B"}))
        .await;
    assert_eq!(c.json(&format!("{path}/versions")).await["total"], 1);
}

#[tokio::test]
async fn a_viewer_cannot_write_a_skill() {
    let c = Ctx::new("skill-viewer").await;
    let res = req(Method::PUT, &c.f.host(), "/api/skills/s")
        .session(&c.f.viewer.session)
        .json(json!({"name": "N", "description": "D", "body": "B"}))
        .send(&c.app)
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
}
