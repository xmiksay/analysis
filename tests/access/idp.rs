//! `idp` mode: the role is the ID token's `roles` claim, re-synced at every
//! login (a demotion revokes grants, no role ends sessions and tokens); members
//! and invitations are read-only in the app; sessions end 24 h after login;
//! a CLI owner grant still works once (break-glass).

use axum::Router;
use axum::http::{Method, StatusCode};
use chrono::{TimeDelta, Utc};
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use serde_json::{Value, json};

use crate::common::oidc::OidcMock;
use crate::common::request::req;
use crate::common::seed;
use crate::common::{TestDb, TestResponse, space_host};
use crate::{login_with, set_cookie_line, space_with_mock, start_login};
use analysis::entity::{invitation, session, space, user};
use analysis::space::access::AccessMode;
use analysis::space::cli;
use analysis::space::role::Role;
use analysis::space::service::invitations;

async fn setup() -> (TestDb, OidcMock, Router, space::Model) {
    let db = TestDb::new().await;
    let (s, mock) = space_with_mock(&db.conn, "acme").await;
    seed::access(&db.conn, s.id, AccessMode::Idp, Role::Viewer, &[]).await;
    let app = db.app();
    (db, mock, app, s)
}

/// Logs `sub` in with `roles` (`Value::Null`: no claim); returns the session.
async fn idp_login(app: &Router, mock: &OidcMock, sub: &str, roles: Value) -> String {
    login_with(app, mock, "acme", |n| {
        let mut c = mock.claims(sub, n);
        if !roles.is_null() {
            c["roles"] = roles;
        }
        c
    })
    .await
}

async fn role(db: &DatabaseConnection, sub: &str) -> Option<Role> {
    user::Entity::find()
        .filter(user::Column::Subject.eq(sub))
        .one(db)
        .await
        .expect("q")
        .expect("user")
        .role
}

async fn get(app: &Router, uri: &str, session: Option<&str>, bearer: Option<&str>) -> TestResponse {
    let mut r = req(Method::GET, &space_host("acme"), uri);
    if let Some(s) = session {
        r = r.session(s);
    }
    if let Some(t) = bearer {
        r = r.bearer(t);
    }
    r.send(app).await
}

#[tokio::test]
async fn the_claim_sets_the_role_highest_wins() {
    let (db, mock, app, _) = setup().await;
    idp_login(&app, &mock, "a", json!(["viewer", "admin", "Owner", "x"])).await;
    assert_eq!(role(&db.conn, "a").await, Some(Role::Admin));
    idp_login(&app, &mock, "b", json!("editor")).await;
    assert_eq!(role(&db.conn, "b").await, Some(Role::Editor));
    let token = idp_login(&app, &mock, "c", json!(["guest", "superuser"])).await;
    assert_eq!(role(&db.conn, "c").await, None);
    let ctx = get(&app, "/api/context", Some(&token), None).await.json();
    assert!(ctx.get("role").is_none(), "no access: {ctx}");
    assert_eq!(ctx["user"]["email"], "c@example.com");
}

#[tokio::test]
async fn a_lower_claim_demotes_and_revokes_grants_above_it() {
    let (db, mock, app, s) = setup().await;
    // The sole owner: the IdP may demote it, the last-owner rule does not apply.
    let session = idp_login(&app, &mock, "boss", json!(["owner"])).await;
    let boss = user::Entity::find()
        .filter(user::Column::Subject.eq("boss"))
        .one(&db.conn)
        .await
        .expect("q")
        .expect("boss");
    let admin_token = seed::api_token(&db.conn, s.id, Role::Admin).await;
    let viewer_token = seed::api_token(&db.conn, s.id, Role::Viewer).await;
    for t in [&admin_token, &viewer_token] {
        analysis::entity::api_token::Entity::update_many()
            .col_expr(
                analysis::entity::api_token::Column::CreatedBy,
                Some(boss.id).into(),
            )
            .filter(analysis::entity::api_token::Column::TokenDigest.eq(analysis::token::digest(t)))
            .exec(&db.conn)
            .await
            .expect("own the token");
    }
    invitations::insert(&db.conn, s.id, "n@x.cz".into(), Role::Viewer, Some(boss.id))
        .await
        .expect("invitation");
    let feed_token = req(Method::POST, &space_host("acme"), "/api/feed-tokens")
        .session(&session)
        .json(json!({"name": "reader"}))
        .send(&app)
        .await
        .json()["secret"]
        .as_str()
        .expect("feed token")
        .to_string();
    let widget = format!("/feeds/acme/widget.json?token={feed_token}");

    idp_login(&app, &mock, "boss", json!(["editor"])).await;
    // A feed token needs only membership.
    assert_eq!(get(&app, &widget, None, None).await.status, StatusCode::OK);
    assert_eq!(role(&db.conn, "boss").await, Some(Role::Editor));
    assert_eq!(
        get(&app, "/api/members", None, Some(&admin_token))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(&app, "/api/members", None, Some(&viewer_token))
            .await
            .status,
        StatusCode::OK
    );
    assert!(
        invitation::Entity::find()
            .all(&db.conn)
            .await
            .expect("q")
            .is_empty()
    );
    // The old session stays (it is the same person), with the new role.
    let ctx = get(&app, "/api/context", Some(&session), None).await.json();
    assert_eq!(ctx["role"], "editor");

    // No mapped role: no access, every session and token gone.
    let last = idp_login(&app, &mock, "boss", Value::Null).await;
    assert_eq!(role(&db.conn, "boss").await, None);
    assert_eq!(
        get(&app, "/api/me", Some(&session), None).await.status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(&app, "/api/members", None, Some(&viewer_token))
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        get(&app, &widget, None, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert!(
        analysis::entity::feed_token::Entity::find()
            .all(&db.conn)
            .await
            .expect("q")
            .is_empty(),
        "deleted with the membership"
    );
    // The row stays; the session of this login shows "no access".
    let ctx = get(&app, "/api/context", Some(&last), None).await.json();
    assert!(
        ctx.get("role").is_none() && ctx["user"].is_object(),
        "{ctx}"
    );
}

#[tokio::test]
async fn members_and_invitations_are_read_only() {
    let (db, mock, app, s) = setup().await;
    let owner = idp_login(&app, &mock, "o", json!(["owner"])).await;
    idp_login(&app, &mock, "v", json!(["viewer"])).await;
    let v = user::Entity::find()
        .filter(user::Column::Subject.eq("v"))
        .one(&db.conn)
        .await
        .expect("q")
        .expect("v");
    let (_, pending) = invitations::insert(&db.conn, s.id, "p@x.cz".into(), Role::Viewer, None)
        .await
        .expect("invitation");
    let outsider = idp_login(&app, &mock, "x", Value::Null).await;
    let host = space_host("acme");
    let cases = [
        (req(Method::PUT, &host, &format!("/api/members/{}", v.id))
            .session(&owner)
            .json(json!({"role": "admin"}))),
        (req(Method::DELETE, &host, &format!("/api/members/{}", v.id)).session(&owner)),
        (req(Method::POST, &host, "/api/invitations")
            .session(&owner)
            .json(json!({"email": "n@x.cz", "role": "viewer"}))),
        (req(
            Method::POST,
            &host,
            &format!("/api/invitations/{pending}/accept"),
        )
        .session(&outsider)),
    ];
    for r in cases {
        let res = r.send(&app).await;
        assert_eq!(res.status, StatusCode::CONFLICT, "{}", res.text());
        assert_eq!(res.json()["code"], "managed_by_idp");
    }
    assert_eq!(role(&db.conn, "v").await, Some(Role::Viewer));
    // The pending invitation stays; listing and revoking still work.
    let list = req(Method::GET, &host, "/api/invitations")
        .session(&owner)
        .send(&app)
        .await;
    assert_eq!(list.json().as_array().map(Vec::len), Some(1));
    let ctx = get(&app, "/api/context", Some(&owner), None).await.json();
    assert_eq!(ctx["space"]["managed_by_idp"], true);
}

#[tokio::test]
async fn sessions_end_24_hours_after_login() {
    let (db, mock, app, s) = setup().await;
    let st = start_login(&app, "acme", None).await;
    let mut c = mock.claims("a", &st.nonce);
    c["roles"] = json!(["viewer"]);
    mock.grant("c", &st.challenge, c);
    let res = st.callback(&app, "c").await;
    let line = set_cookie_line(&res, "analysis_session").expect("cookie");
    assert!(
        line.contains("Max-Age=8639") || line.contains("Max-Age=86400"),
        "{line}"
    );
    let token = crate::set_session(&res).expect("session");
    assert_eq!(
        get(&app, "/api/me", Some(&token), None).await.status,
        StatusCode::OK
    );

    // Used recently, but logged in 25 h ago: over (no sliding beyond 24 h).
    // Also a session from before the switch to `idp`, with a 30-day expiry.
    let older = seed::user(&db.conn, s.id, "old@x.cz", Some(Role::Viewer)).await;
    let old = seed::session(&db.conn, older.id).await;
    session::Entity::update_many()
        .col_expr(
            session::Column::CreatedAt,
            (Utc::now() - TimeDelta::hours(25)).into(),
        )
        .col_expr(session::Column::LastSeenAt, Utc::now().into())
        .exec(&db.conn)
        .await
        .expect("age sessions");
    for t in [&token, &old] {
        assert_eq!(
            get(&app, "/api/me", Some(t), None).await.status,
            StatusCode::UNAUTHORIZED
        );
    }
}

#[tokio::test]
async fn a_cli_owner_grant_is_break_glass_until_the_next_login() {
    let (db, mock, app, _) = setup().await;
    cli::add_owner(&db.conn, "acme", "rescue@example.com")
        .await
        .expect("grant");
    login_with(&app, &mock, "acme", |n| {
        let mut c = mock.claims("r", n);
        c["email"] = "rescue@example.com".into();
        c
    })
    .await;
    assert_eq!(role(&db.conn, "r").await, Some(Role::Owner));
    idp_login(&app, &mock, "r", json!(["viewer"])).await;
    assert_eq!(role(&db.conn, "r").await, Some(Role::Viewer));
}
