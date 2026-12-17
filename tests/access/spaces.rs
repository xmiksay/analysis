//! Rename, delete.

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
        json!({"slug": "acme", "name": "Acme Corp", "managed_by_idp": false})
    );
    for (bad, reason) in [(" ".to_string(), "required"), ("x".repeat(101), "too_long")] {
        let res = rename(bad).send(&app).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(res.json()["fields"]["name"], reason);
    }
    let garbage = req(Method::PUT, &f.host(), "/api/space")
        .session(&f.admin.session)
        .json(json!({"nope": 1}))
        .send(&app)
        .await;
    assert_eq!(garbage.status, StatusCode::BAD_REQUEST);
    assert_eq!(garbage.json()["code"], "bad_request");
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
