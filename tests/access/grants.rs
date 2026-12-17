//! What a member granted (invitations, API tokens) never outlives the role it
//! was granted under: no privilege comes back after a demotion or removal.

use axum::Router;
use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::common::request::req;
use crate::common::seed::{self, Fixture};
use crate::common::{BASE_HOST, TestDb, TestResponse};
use analysis::space::invitations;
use analysis::space::role::Role;

async fn post(
    app: &Router,
    f: &Fixture,
    session: &str,
    uri: &str,
    body: serde_json::Value,
) -> TestResponse {
    req(Method::POST, &f.host(), uri)
        .session(session)
        .json(body)
        .send(app)
        .await
}

async fn set_role(app: &Router, f: &Fixture, session: &str, user: uuid::Uuid, role: &str) {
    let res = req(Method::PUT, &f.host(), &format!("/api/members/{user}"))
        .session(session)
        .json(json!({ "role": role }))
        .send(app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
}

async fn accept(app: &Router, session: &str, token: &str) -> TestResponse {
    req(
        Method::POST,
        BASE_HOST,
        &format!("/api/invitations/{token}/accept"),
    )
    .session(session)
    .send(app)
    .await
}

fn invite_token(res: &TestResponse) -> String {
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let url = res.json()["url"].as_str().expect("url").to_string();
    url.rsplit('/').next().expect("token").to_string()
}

fn secret(res: &TestResponse) -> String {
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    res.json()["secret"].as_str().expect("secret").to_string()
}

async fn members_with(app: &Router, f: &Fixture, token: &str) -> StatusCode {
    req(Method::GET, &f.host(), "/api/members")
        .bearer(token)
        .send(app)
        .await
        .status
}

/// Scenario A: an owner invites (themself, via another account) as owner, is
/// demoted, and the invitation must not make anyone owner.
#[tokio::test]
async fn demoted_owner_invitation_cannot_restore_ownership() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let a = &f.owner;
    let b = seed::user(&db.conn, "b@acme.example").await;
    seed::member(&db.conn, f.space.id, b.id, Role::Owner).await;
    let b_session = seed::session(&db.conn, b.id).await;
    let owner_invite = invite_token(
        &post(
            &app,
            &f,
            &a.session,
            "/api/invitations",
            json!({"email": "alt@x.cz", "role": "owner"}),
        )
        .await,
    );

    set_role(&app, &f, &b_session, a.user.id, "admin").await;
    let res = accept(&app, &f.outsider.session, &owner_invite).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = accept(&app, &a.session, &owner_invite).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(
        seed::role_of(&db.conn, f.space.id, f.outsider.user.id).await,
        None
    );
    assert_eq!(
        seed::role_of(&db.conn, f.space.id, a.user.id).await,
        Some(Role::Admin)
    );
}

/// The accept-time check alone (an invitation that survived the demotion, e.g.
/// created concurrently): its creator no longer holds its role → rejected.
#[tokio::test]
async fn invitation_above_its_creators_current_role_is_rejected() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let insert = |role, by| invitations::insert(&db.conn, f.space.id, "n@x.cz".into(), role, by);
    let (_, above) = insert(Role::Owner, Some(f.admin.user.id))
        .await
        .expect("invite");
    let (_, within) = insert(Role::Admin, Some(f.admin.user.id))
        .await
        .expect("invite");
    let (_, cli) = insert(Role::Owner, None).await.expect("invite");

    assert_eq!(
        accept(&app, &f.outsider.session, &above).await.status,
        StatusCode::NOT_FOUND
    );
    // Rejected invitations stay consumed.
    assert_eq!(
        accept(&app, &f.outsider.session, &above).await.status,
        StatusCode::NOT_FOUND
    );
    let res = accept(&app, &f.outsider.session, &within).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json()["role"], "admin");
    // The CLI's invitations have no creator and stay valid.
    let res = accept(&app, &f.outsider.session, &cli).await;
    assert_eq!(res.json()["role"], "owner");
}

#[tokio::test]
async fn demotion_revokes_tokens_above_the_new_role_and_pending_invitations() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let s = &f.admin.session;
    let admin_token = secret(
        &post(
            &app,
            &f,
            s,
            "/api/tokens",
            json!({"name": "a", "role": "admin"}),
        )
        .await,
    );
    let viewer_token = secret(
        &post(
            &app,
            &f,
            s,
            "/api/tokens",
            json!({"name": "v", "role": "viewer"}),
        )
        .await,
    );
    let invite = invite_token(
        &post(
            &app,
            &f,
            s,
            "/api/invitations",
            json!({"email": "n@x.cz", "role": "viewer"}),
        )
        .await,
    );

    set_role(&app, &f, &f.owner.session, f.admin.user.id, "editor").await;
    assert_eq!(
        members_with(&app, &f, &admin_token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(members_with(&app, &f, &viewer_token).await, StatusCode::OK);
    assert_eq!(
        accept(&app, &f.outsider.session, &invite).await.status,
        StatusCode::NOT_FOUND
    );
    // Tokens of others are untouched.
    assert_eq!(members_with(&app, &f, &f.admin_token).await, StatusCode::OK);
}

/// Scenario B: a removed admin's token is revoked, and a token never manages anything.
#[tokio::test]
async fn removed_admin_token_is_revoked_and_tokens_cannot_mint() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let token = secret(
        &post(
            &app,
            &f,
            &f.admin.session,
            "/api/tokens",
            json!({"name": "a", "role": "admin"}),
        )
        .await,
    );
    for (uri, body) in [
        ("/api/tokens", json!({"name": "t", "role": "viewer"})),
        (
            "/api/invitations",
            json!({"email": "n@x.cz", "role": "viewer"}),
        ),
    ] {
        let res = req(Method::POST, &f.host(), uri)
            .bearer(&token)
            .json(body)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{uri}");
    }

    let res = req(
        Method::DELETE,
        &f.host(),
        &format!("/api/members/{}", f.admin.user.id),
    )
    .session(&f.owner.session)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(
        members_with(&app, &f, &token).await,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn leaving_drops_own_tokens_and_invitations() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let s = &f.admin.session;
    let token = secret(
        &post(
            &app,
            &f,
            s,
            "/api/tokens",
            json!({"name": "v", "role": "viewer"}),
        )
        .await,
    );
    let invite = invite_token(
        &post(
            &app,
            &f,
            s,
            "/api/invitations",
            json!({"email": "n@x.cz", "role": "viewer"}),
        )
        .await,
    );
    let res = req(
        Method::DELETE,
        &f.host(),
        &format!("/api/members/{}", f.admin.user.id),
    )
    .session(s)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(
        members_with(&app, &f, &token).await,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        accept(&app, &f.outsider.session, &invite).await.status,
        StatusCode::NOT_FOUND
    );
}
