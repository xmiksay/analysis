//! `idp` mode: an API token lives only while its creator exists, holds a role
//! ≥ the token's and has logged in within 30 days; logins record
//! `last_login_at`; the token list names the creator.

use axum::Router;
use axum::http::{Method, StatusCode};
use chrono::{TimeDelta, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set, Unchanged};

use crate::common::request::req;
use crate::common::seed;
use crate::common::{TestDb, space_host};
use crate::{login, space_with_mock};
use analysis::entity::user;
use analysis::space::access::AccessMode;
use analysis::space::role::Role;

async fn status(app: &Router, token: &str) -> StatusCode {
    req(Method::GET, &space_host("acme"), "/api/members")
        .bearer(token)
        .send(app)
        .await
        .status
}

async fn set_last_login(db: &TestDb, user_id: uuid::Uuid, days_ago: i64) {
    user::ActiveModel {
        id: Unchanged(user_id),
        last_login_at: Set(Some(Utc::now() - TimeDelta::days(days_ago))),
        ..Default::default()
    }
    .update(&db.conn)
    .await
    .expect("last login");
}

#[tokio::test]
async fn idp_tokens_follow_their_creator() {
    let db = TestDb::new().await;
    let app = db.app();
    let s = seed::space(&db.conn, "acme").await;
    seed::access(&db.conn, s.id, AccessMode::Idp, Role::Viewer, &[]).await;
    let admin = seed::member(&db.conn, s.id, "admin@x.cz", Role::Admin).await;
    let token = seed::api_token_by(&db.conn, s.id, Role::Editor, Some(admin.id)).await;
    let orphan = seed::api_token(&db.conn, s.id, Role::Viewer).await;
    assert_eq!(status(&app, &token).await, StatusCode::OK);
    assert_eq!(
        status(&app, &orphan).await,
        StatusCode::UNAUTHORIZED,
        "no creator"
    );

    // The creator's role drops below the token's (an IdP-synced login would do this).
    seed::set_role(&db.conn, admin.id, Some(Role::Viewer)).await;
    assert_eq!(status(&app, &token).await, StatusCode::UNAUTHORIZED);
    seed::set_role(&db.conn, admin.id, Some(Role::Editor)).await;
    assert_eq!(status(&app, &token).await, StatusCode::OK);

    // No login for 30 days: the app no longer knows the IdP's view of them.
    set_last_login(&db, admin.id, 30).await;
    assert_eq!(status(&app, &token).await, StatusCode::UNAUTHORIZED);
    set_last_login(&db, admin.id, 29).await;
    assert_eq!(status(&app, &token).await, StatusCode::OK);

    // Outside `idp` mode none of this applies.
    seed::access(&db.conn, s.id, AccessMode::InviteOnly, Role::Viewer, &[]).await;
    set_last_login(&db, admin.id, 400).await;
    assert_eq!(status(&app, &token).await, StatusCode::OK);
    assert_eq!(status(&app, &orphan).await, StatusCode::OK);

    // A deleted creator leaves `created_by` NULL: refused again in `idp` mode.
    seed::access(&db.conn, s.id, AccessMode::Idp, Role::Viewer, &[]).await;
    user::Entity::delete_by_id(admin.id)
        .exec(&db.conn)
        .await
        .expect("delete creator");
    assert_eq!(status(&app, &token).await, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn login_records_last_login_and_the_token_list_names_the_creator() {
    let db = TestDb::new().await;
    let app = db.app();
    let (s, mock) = space_with_mock(&db.conn, "acme").await;
    let before = Utc::now();
    login(&app, &mock, "acme", "boss").await;
    let boss = user::Entity::find()
        .filter(user::Column::Subject.eq("boss"))
        .one(&db.conn)
        .await
        .expect("q")
        .expect("user");
    assert!(
        boss.last_login_at.is_some_and(|at| at >= before),
        "{boss:?}"
    );

    let admin = seed::person(&db.conn, s.id, "admin@x.cz", Some(Role::Admin)).await;
    let res = req(Method::POST, &space_host("acme"), "/api/tokens")
        .session(&admin.session)
        .json(serde_json::json!({"name": "agent", "role": "viewer"}))
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED);
    assert_eq!(res.json()["token"]["created_by"]["email"], "admin@x.cz");
    seed::api_token(&db.conn, s.id, Role::Viewer).await;

    let list = req(Method::GET, &space_host("acme"), "/api/tokens")
        .session(&admin.session)
        .send(&app)
        .await
        .json();
    let rows = list.as_array().expect("list");
    let by = |name: &str| {
        rows.iter()
            .find(|t| t["name"] == name)
            .map(|t| t["created_by"].clone())
            .expect("token")
    };
    let creator = by("agent");
    assert_eq!(creator["id"], admin.user.id.to_string());
    assert_eq!(creator["name"], "admin");
    assert_eq!(creator["email"], "admin@x.cz");
    assert!(creator["last_login_at"].is_string(), "{creator}");
    assert!(by("Viewer token").is_null());
}
