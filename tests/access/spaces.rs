//! Rename and the MCP switch (`PUT /api/space`, merge semantics), delete.

use axum::http::{Method, StatusCode};
use sea_orm::EntityTrait;
use serde_json::json;

use crate::common::TestDb;
use crate::common::request::req;
use crate::common::seed::Fixture;
use analysis::entity::{api_token, space, user};

#[tokio::test]
async fn rename_validates_the_name() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let rename = |name: String| {
        req(Method::PUT, &f.host(), "/api/space")
            .session(&f.admin.session)
            .json(json!({ "name": name }))
    };
    let ok = rename("  Acme Corp ".into()).send(&app).await;
    assert_eq!(
        ok.json(),
        json!({"slug": "acme", "name": "Acme Corp", "managed_by_idp": false,
               "mcp_remove_tools": false, "mcp_output_schemas": false,
                    "visibility": "private", "indexable": false, "description": "", "share_news": false})
    );
    for (bad, reason) in [(" ".to_string(), "required"), ("x".repeat(101), "too_long")] {
        let res = rename(bad).send(&app).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(res.json()["fields"]["name"], reason);
    }
    let null = req(Method::PUT, &f.host(), "/api/space")
        .session(&f.admin.session)
        .json(json!({"name": null}))
        .send(&app)
        .await;
    assert_eq!(null.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(null.json()["fields"]["name"], "required");
    let garbage = req(Method::PUT, &f.host(), "/api/space")
        .session(&f.admin.session)
        .json(json!({"name": 1}))
        .send(&app)
        .await;
    assert_eq!(garbage.status, StatusCode::BAD_REQUEST);
    assert_eq!(garbage.json()["code"], "bad_request");
}

#[tokio::test]
async fn mcp_switches_are_off_by_default_and_merged() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let put = |body: serde_json::Value| {
        req(Method::PUT, &f.host(), "/api/space")
            .session(&f.admin.session)
            .json(body)
    };
    let context = || req(Method::GET, &f.host(), "/api/context").session(&f.viewer.session);
    for (switch, other) in [
        ("mcp_remove_tools", "mcp_output_schemas"),
        ("mcp_output_schemas", "mcp_remove_tools"),
    ] {
        let ctx = context().send(&app).await.json();
        assert_eq!(ctx["space"][switch], false, "{switch}: default off");

        let on = put(json!({switch: true})).send(&app).await;
        assert_eq!(on.status, StatusCode::OK);
        assert_eq!(on.json()[switch], true);
        assert_eq!(on.json()[other], false, "{switch}: the other switch kept");
        assert_eq!(on.json()["name"], "Space acme", "an omitted name is kept");
        let ctx = context().send(&app).await.json();
        assert_eq!(ctx["space"][switch], true, "viewers read it");

        let renamed = put(json!({"name": "Acme"})).send(&app).await.json();
        assert_eq!(renamed[switch], true, "an omitted switch is kept");
        let reset = put(json!({switch: null, "name": "Space acme"}))
            .send(&app)
            .await
            .json();
        assert_eq!(reset[switch], false, "{switch}: null is the default");

        // An editor and any API token (even an admin's) cannot switch it.
        let editor = req(Method::PUT, &f.host(), "/api/space")
            .session(&f.editor.session)
            .json(json!({switch: true}))
            .send(&app)
            .await;
        assert_eq!(editor.status, StatusCode::FORBIDDEN, "{switch}");
        let token = req(Method::PUT, &f.host(), "/api/space")
            .bearer(&f.admin_token)
            .json(json!({switch: true}))
            .send(&app)
            .await;
        assert_eq!(token.status, StatusCode::FORBIDDEN, "{switch}");
    }
    let empty = put(json!({})).send(&app).await;
    assert_eq!(empty.status, StatusCode::OK, "nothing to change");
    let unknown = put(json!({"nope": 1})).send(&app).await;
    assert_eq!(unknown.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        unknown.json(),
        json!({"code": "validation", "fields": {"nope": "unknown"}})
    );
}

#[tokio::test]
async fn owner_deletes_the_space_with_everything_in_it() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let keep = Fixture::new(&db.conn, "keep").await;
    let wrong = req(Method::DELETE, &f.host(), "/api/space")
        .session(&f.owner.session)
        .json(json!({"slug": "keep"}))
        .send(&app)
        .await;
    assert_eq!(wrong.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(wrong.json()["fields"]["slug"], "mismatch");

    let res = req(Method::DELETE, &f.host(), "/api/space")
        .session(&f.owner.session)
        .json(json!({"slug": "acme"}))
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let spaces = space::Entity::find().all(&db.conn).await.expect("spaces");
    assert_eq!(spaces.len(), 1);
    assert_eq!(spaces[0].id, keep.space.id);
    assert_eq!(
        user::Entity::find().all(&db.conn).await.expect("u").len(),
        5
    );
    assert_eq!(
        api_token::Entity::find()
            .all(&db.conn)
            .await
            .expect("t")
            .len(),
        3
    );

    let gone = req(Method::GET, &f.host(), "/api/members")
        .bearer(&f.admin_token)
        .send(&app)
        .await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);
    // Its users and their sessions went with it.
    let gone = req(Method::GET, &f.host(), "/api/members")
        .session(&f.owner.session)
        .send(&app)
        .await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);
}
