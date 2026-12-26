//! Invitation lifecycle: create (role caps), e-mail through the space's SMTP,
//! list, revoke, accept on the space host (login there required, single use,
//! expiry, keeps the higher role).

use std::sync::Arc;

use axum::Router;
use axum::http::{Method, StatusCode};
use chrono::{TimeDelta, Utc};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::json;

use crate::common::mail::Captured;
use crate::common::request::req;
use crate::common::seed::{self, Fixture};
use crate::common::{BASE_HOST, TestDb, TestResponse};
use analysis::entity::invitation;
use analysis::space::role::Role;

async fn invite(app: &Router, f: &Fixture, session: &str, email: &str, role: &str) -> TestResponse {
    req(Method::POST, &f.host(), "/api/invitations")
        .session(session)
        .json(json!({ "email": email, "role": role }))
        .send(app)
        .await
}

async fn accept(app: &Router, f: &Fixture, session: Option<&str>, token: &str) -> TestResponse {
    let r = req(
        Method::POST,
        &f.host(),
        &format!("/api/invitations/{token}/accept"),
    );
    match session {
        Some(s) => r.session(s),
        None => r,
    }
    .send(app)
    .await
}

fn token_of(created: &TestResponse) -> String {
    let url = created.json()["url"].as_str().expect("url").to_string();
    let token = url
        .strip_prefix("http://acme.analysis.test/invite/")
        .unwrap_or_else(|| panic!("accept URL on the space host: {url}"));
    token.to_string()
}

#[tokio::test]
async fn create_mails_the_link_and_lists_it() {
    let db = TestDb::new().await;
    let mail = Captured::new();
    let app = db.app_with_mail(mail.clone() as Arc<_>);
    let f = Fixture::new(&db.conn, "acme").await;
    seed::smtp(&db.conn, f.space.id).await;

    let res = invite(&app, &f, &f.admin.session, " new@x.cz ", "editor").await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let body = res.json();
    assert_eq!(body["invitation"]["email"], "new@x.cz");
    assert_eq!(body["invitation"]["role"], "editor");
    let token = token_of(&res);

    let sent = mail.wait_for(1).await;
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "new@x.cz");
    assert!(sent[0].subject.contains("Space acme"));
    assert!(sent[0].body.contains(&format!("/invite/{token}")));

    // Only the digest is stored.
    let rows = invitation::Entity::find()
        .all(&db.conn)
        .await
        .expect("rows");
    assert_eq!(rows.len(), 1);
    assert_ne!(rows[0].token_digest, token.as_bytes());
    assert_eq!(rows[0].created_by, Some(f.admin.user.id));
    let expires = rows[0].expires_at - Utc::now();
    assert!(expires > TimeDelta::days(7) - TimeDelta::minutes(1) && expires <= TimeDelta::days(7));

    let list = req(Method::GET, &f.host(), "/api/invitations")
        .session(&f.admin.session)
        .send(&app)
        .await;
    assert_eq!(list.json().as_array().expect("array").len(), 1);
    assert!(!list.text().contains(&token));
}

#[tokio::test]
async fn without_smtp_the_link_is_only_returned() {
    let db = TestDb::new().await;
    let mail = Captured::new();
    let app = db.app_with_mail(mail.clone() as Arc<_>);
    let f = Fixture::new(&db.conn, "acme").await;
    let res = invite(&app, &f, &f.admin.session, "a@x.cz", "viewer").await;
    assert_eq!(res.status, StatusCode::CREATED);
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(mail.sent().is_empty(), "the space has no SMTP");
    assert!(
        res.json()["url"]
            .as_str()
            .is_some_and(|u| u.contains("/invite/"))
    );
}

#[tokio::test]
async fn role_is_capped_at_the_inviters_role() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    assert_eq!(
        invite(&app, &f, &f.admin.session, "a@x.cz", "admin")
            .await
            .status,
        StatusCode::CREATED
    );
    assert_eq!(
        invite(&app, &f, &f.admin.session, "a@x.cz", "owner")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        invite(&app, &f, &f.owner.session, "a@x.cz", "owner")
            .await
            .status,
        StatusCode::CREATED
    );
    let bad = invite(&app, &f, &f.admin.session, "not-an-email", "viewer").await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.json()["fields"]["email"], "invalid");
}

#[tokio::test]
async fn accept_needs_login_binds_the_acceptor_and_is_single_use() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let token = token_of(&invite(&app, &f, &f.admin.session, "someone@else.cz", "editor").await);

    assert_eq!(
        accept(&app, &f, None, &token).await.status,
        StatusCode::UNAUTHORIZED
    );
    // Not on the base host.
    let on_base = req(
        Method::POST,
        BASE_HOST,
        &format!("/api/invitations/{token}/accept"),
    )
    .session(&f.outsider.session)
    .send(&app)
    .await;
    assert_eq!(on_base.status, StatusCode::NOT_FOUND);
    // Not with a session of another space (which is no session here).
    let other = Fixture::new(&db.conn, "other").await;
    assert_eq!(
        accept(&app, &f, Some(&other.outsider.session), &token)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    // Nor on another space's host.
    assert_eq!(
        accept(&app, &other, Some(&other.outsider.session), &token)
            .await
            .status,
        StatusCode::NOT_FOUND
    );

    let res = accept(&app, &f, Some(&f.outsider.session), &token).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(
        res.json(),
        json!({"space": {"slug": "acme", "name": "Space acme", "managed_by_idp": false,
                    "mcp_remove_tools": false, "mcp_output_schemas": false,
                    "visibility": "private", "indexable": false, "description": "", "share_news": false},
               "role": "editor", "url": "http://acme.analysis.test"})
    );
    assert_eq!(
        seed::role_of(&db.conn, f.outsider.user.id).await,
        Some(Role::Editor)
    );

    let late = seed::person(&db.conn, f.space.id, "late@x.cz", None).await;
    assert_eq!(
        accept(&app, &f, Some(&late.session), &token).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        accept(&app, &f, Some(&late.session), "garbage")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn existing_member_keeps_the_higher_role() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let low = token_of(&invite(&app, &f, &f.owner.session, "x@x.cz", "viewer").await);
    let res = accept(&app, &f, Some(&f.admin.session), &low).await;
    assert_eq!(res.json()["role"], "admin");
    assert_eq!(
        seed::role_of(&db.conn, f.admin.user.id).await,
        Some(Role::Admin)
    );

    let high = token_of(&invite(&app, &f, &f.owner.session, "x@x.cz", "owner").await);
    let res = accept(&app, &f, Some(&f.viewer.session), &high).await;
    assert_eq!(res.json()["role"], "owner");
    assert_eq!(
        seed::role_of(&db.conn, f.viewer.user.id).await,
        Some(Role::Owner)
    );
}

#[tokio::test]
async fn expired_and_revoked_invitations_cannot_be_accepted() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;

    let expired = token_of(&invite(&app, &f, &f.admin.session, "e@x.cz", "viewer").await);
    invitation::Entity::update_many()
        .col_expr(
            invitation::Column::ExpiresAt,
            (Utc::now() - TimeDelta::seconds(1)).into(),
        )
        .exec(&db.conn)
        .await
        .expect("expire");
    assert_eq!(
        accept(&app, &f, Some(&f.outsider.session), &expired)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let list = req(Method::GET, &f.host(), "/api/invitations")
        .session(&f.admin.session)
        .send(&app)
        .await;
    assert_eq!(list.json(), json!([]), "expired ones are not pending");

    let created = invite(&app, &f, &f.admin.session, "r@x.cz", "viewer").await;
    let id = created.json()["invitation"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let revoked = token_of(&created);
    let del = req(Method::DELETE, &f.host(), &format!("/api/invitations/{id}"))
        .session(&f.admin.session)
        .send(&app)
        .await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    assert_eq!(
        accept(&app, &f, Some(&f.outsider.session), &revoked)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let again = req(Method::DELETE, &f.host(), &format!("/api/invitations/{id}"))
        .session(&f.admin.session)
        .send(&app)
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn invitations_of_another_space_cannot_be_revoked() {
    let db = TestDb::new().await;
    let app = db.app();
    let a = Fixture::new(&db.conn, "alpha").await;
    let b = Fixture::new(&db.conn, "bravo").await;
    let created = invite(&app, &b, &b.admin.session, "b@x.cz", "viewer").await;
    let id = created.json()["invitation"]["id"]
        .as_str()
        .expect("id")
        .to_string();
    let res = req(Method::DELETE, &a.host(), &format!("/api/invitations/{id}"))
        .session(&a.owner.session)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let left = invitation::Entity::find()
        .filter(invitation::Column::SpaceId.eq(b.space.id))
        .all(&db.conn)
        .await
        .expect("rows");
    assert_eq!(left.len(), 1);
}
