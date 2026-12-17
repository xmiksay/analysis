//! The access policy at login: `invite_only` gives nothing (an invitation
//! does), `open` the default role, limited by the e-mail domain list.

use axum::Router;
use axum::http::{Method, StatusCode};
use sea_orm::EntityTrait as _;
use serde_json::Value;

use crate::common::oidc::OidcMock;
use crate::common::request::req;
use crate::common::seed;
use crate::common::{TestDb, space_host};
use crate::{login, login_with, space_with_mock};
use analysis::space::access::AccessMode;
use analysis::space::role::Role;
use analysis::space::service::invitations;

async fn context(app: &Router, token: &str) -> Value {
    req(Method::GET, &space_host("acme"), "/api/context")
        .session(token)
        .send(app)
        .await
        .json()
}

/// Logs in `sub` with `email` (verified or not); returns the role in the context.
async fn role_after_login(
    app: &Router,
    mock: &OidcMock,
    sub: &str,
    email: &str,
    verified: bool,
) -> Value {
    let token = login_with(app, mock, "acme", |n| {
        let mut c = mock.claims(sub, n);
        c["email"] = email.into();
        c["email_verified"] = verified.into();
        c
    })
    .await;
    context(app, &token).await["role"].clone()
}

#[tokio::test]
async fn invite_only_gives_no_access_until_an_invitation_is_accepted() {
    let db = TestDb::new().await;
    let (space, mock) = space_with_mock(&db.conn, "acme").await;
    let app = db.app();
    let token = login(&app, &mock, "acme", "newbie").await;
    let ctx = context(&app, &token).await;
    assert!(
        ctx.get("role").is_none() && ctx.get("space").is_none(),
        "{ctx}"
    );
    let members = req(Method::GET, &space_host("acme"), "/api/members")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(members.status, StatusCode::NOT_FOUND);

    let (_, invite) = invitations::insert(&db.conn, space.id, "n@x.cz".into(), Role::Editor, None)
        .await
        .expect("invitation");
    let res = req(
        Method::POST,
        &space_host("acme"),
        &format!("/api/invitations/{invite}/accept"),
    )
    .session(&token)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(context(&app, &token).await["role"], "editor");
}

#[tokio::test]
async fn open_gives_the_default_role_and_never_lowers_one() {
    let db = TestDb::new().await;
    let (space, mock) = space_with_mock(&db.conn, "acme").await;
    seed::access(&db.conn, space.id, AccessMode::Open, Role::Editor, &[]).await;
    let app = db.app();
    // Any e-mail, verified or not.
    assert_eq!(
        role_after_login(&app, &mock, "a", "a@anywhere.org", false).await,
        "editor"
    );
    // A higher role stays at the next login.
    let token = login(&app, &mock, "acme", "b").await;
    let b = analysis::entity::user::Entity::find()
        .all(&db.conn)
        .await
        .expect("users")
        .into_iter()
        .find(|u| u.subject == "b")
        .expect("b");
    seed::set_role(&db.conn, b.id, Some(Role::Admin)).await;
    login(&app, &mock, "acme", "b").await;
    assert_eq!(context(&app, &token).await["role"], "admin");
}

#[tokio::test]
async fn open_with_domains_needs_a_verified_email_of_one_of_them() {
    let db = TestDb::new().await;
    let (space, mock) = space_with_mock(&db.conn, "acme").await;
    seed::access(
        &db.conn,
        space.id,
        AccessMode::Open,
        Role::Viewer,
        &["acme.cz"],
    )
    .await;
    let app = db.app();
    assert_eq!(
        role_after_login(&app, &mock, "in", "x@ACME.cz", true).await,
        "viewer"
    );
    for (sub, email, verified) in [
        ("unverified", "y@acme.cz", false),
        ("other", "z@other.cz", true),
        ("sub", "w@sub.acme.cz", true),
    ] {
        assert_eq!(
            role_after_login(&app, &mock, sub, email, verified).await,
            Value::Null,
            "{sub}"
        );
    }
}
