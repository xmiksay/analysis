//! "My spaces", rename, delete.

use axum::http::{Method, StatusCode};
use sea_orm::EntityTrait;
use serde_json::json;

use crate::common::request::req;
use crate::common::seed::{self, Fixture};
use crate::common::{BASE_HOST, TestDb};
use analysis::entity::{api_token, member, space};
use analysis::space::role::Role;

#[tokio::test]
async fn my_spaces_lists_memberships_with_role_and_url() {
    let db = TestDb::new().await;
    let app = db.app();
    let a = Fixture::new(&db.conn, "alpha").await;
    let b = Fixture::new(&db.conn, "bravo").await;
    seed::member(&db.conn, b.space.id, a.viewer.user.id, Role::Admin).await;
    let res = req(Method::GET, BASE_HOST, "/api/spaces")
        .session(&a.viewer.session)
        .send(&app)
        .await;
    assert_eq!(
        res.json(),
        json!([
            {"slug": "alpha", "name": "Space alpha", "role": "viewer", "url": "http://alpha.analysis.test"},
            {"slug": "bravo", "name": "Space bravo", "role": "admin", "url": "http://bravo.analysis.test"},
        ])
    );
    let none = req(Method::GET, BASE_HOST, "/api/spaces")
        .session(&a.outsider.session)
        .send(&app)
        .await;
    assert_eq!(none.json(), json!([]));
}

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
    assert_eq!(ok.json(), json!({"slug": "acme", "name": "Acme Corp"}));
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
        member::Entity::find().all(&db.conn).await.expect("m").len(),
        4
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
    let gone = req(Method::GET, &f.host(), "/api/members")
        .session(&f.owner.session)
        .send(&app)
        .await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}
