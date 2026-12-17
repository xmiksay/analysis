//! The owner's space settings: secrets are write-only, OIDC is saved only
//! after a successful discovery (and the next login uses it; a new issuer ends
//! the old issuer's sessions), SMTP with a test mail to a verified address, the
//! access policy validated.

use std::sync::Arc;

use axum::Router;
use axum::http::{Method, StatusCode};
use sea_orm::EntityTrait;
use serde_json::{Value, json};

use crate::common::mail::Captured;
use crate::common::oidc::OidcMock;
use crate::common::request::req;
use crate::common::seed::{self, Fixture};
use crate::common::{TestDb, TestResponse, key};
use crate::login;
use analysis::crypto::Field;
use analysis::entity::{space, user};
use analysis::space::role::Role;
use sea_orm::{ActiveModelTrait, Set, Unchanged};

async fn call(
    app: &Router,
    f: &Fixture,
    method: Method,
    uri: &str,
    body: Option<Value>,
) -> TestResponse {
    let mut r = req(method, &f.host(), uri).session(&f.owner.session);
    if let Some(b) = body {
        r = r.json(b);
    }
    r.send(app).await
}

async fn stored(db: &TestDb, f: &Fixture) -> space::Model {
    space::Entity::find_by_id(f.space.id)
        .one(&db.conn)
        .await
        .expect("q")
        .expect("space")
}

#[tokio::test]
async fn settings_never_return_secrets() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    seed::smtp(&db.conn, f.space.id).await;
    let res = call(&app, &f, Method::GET, "/api/space/settings", None).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json(),
        json!({
            "oidc": {"issuer": "http://127.0.0.1:1", "client_id": "unused",
                     "client_secret_set": true,
                     "redirect_uri": "http://acme.analysis.test/api/auth/callback"},
            "smtp": {"smtp_set": true, "from": "Analysis <noreply@example.com>"},
            "access": {"mode": "invite_only", "default_role": "viewer", "allowed_email_domains": []},
        })
    );
    for secret in ["unused-secret", "u:p@", "mail.example.com"] {
        assert!(!res.text().contains(secret), "{secret}");
    }
}

#[tokio::test]
async fn oidc_is_saved_only_after_discovery_and_the_next_login_uses_it() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let uri = "/api/space/settings/oidc";

    let unreachable =
        json!({"issuer": "http://127.0.0.1:1/other", "client_id": "x", "client_secret": "y"});
    let res = call(&app, &f, Method::PUT, uri, Some(unreachable)).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json(), json!({"code": "oidc_discovery_failed"}));
    for (body, field, reason) in [
        (
            json!({"issuer": "http://id.example.com", "client_id": "x"}),
            "issuer",
            "invalid",
        ),
        (
            json!({"issuer": "https://id.example.com", "client_id": " "}),
            "client_id",
            "required",
        ),
    ] {
        let res = call(&app, &f, Method::PUT, uri, Some(body)).await;
        assert_eq!(res.json()["fields"][field], reason, "{field}");
    }
    assert_eq!(stored(&db, &f).await.oidc_issuer, "http://127.0.0.1:1");

    // A working provider; the secret omitted keeps the stored one.
    let mock = OidcMock::start("acme").await;
    let before = stored(&db, &f).await.oidc_client_secret;
    let body = json!({"issuer": mock.issuer, "client_id": mock.client_id});
    let res = call(&app, &f, Method::PUT, uri, Some(body)).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.json()["oidc"]["issuer"], mock.issuer.as_str());
    assert_eq!(stored(&db, &f).await.oidc_client_secret, before);

    // The issuer changed: every session of the old issuer's users ended, the caller's too.
    for p in [&f.owner, &f.viewer, &f.outsider] {
        let res = req(Method::GET, &f.host(), "/api/me")
            .session(&p.session)
            .send(&app)
            .await;
        assert_eq!(
            res.status,
            StatusCode::UNAUTHORIZED,
            "{}",
            p.user.email.as_deref().unwrap_or_default()
        );
    }
    // An owner of the new issuer; saving the same issuer again ends no session.
    let owner = seed::person(
        &db.conn,
        f.space.id,
        "new-owner@acme.example",
        Some(Role::Owner),
    )
    .await;
    let body = json!({"issuer": mock.issuer, "client_id": mock.client_id, "client_secret": mock.client_secret});
    let res = req(Method::PUT, &f.host(), uri)
        .session(&owner.session)
        .json(body)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    let me = req(Method::GET, &f.host(), "/api/me")
        .session(&owner.session)
        .send(&app)
        .await;
    assert_eq!(me.status, StatusCode::OK);
    assert!(!res.text().contains(&mock.client_secret));
    let s = stored(&db, &f).await;
    assert_eq!(
        key()
            .decrypt(s.id, Field::OidcClientSecret, &s.oidc_client_secret)
            .expect("decrypt"),
        mock.client_secret
    );
    // The cached client of the old settings is not used any more.
    login(&app, &mock, "acme", "fresh").await;
}

#[tokio::test]
async fn smtp_is_write_only_testable_and_removable() {
    let db = TestDb::new().await;
    let mail = Captured::new();
    let app = db.app_with_mail(mail.clone() as Arc<_>);
    let f = Fixture::new(&db.conn, "acme").await;
    let uri = "/api/space/settings/smtp";
    let test = "/api/space/settings/smtp/test";

    let res = call(&app, &f, Method::POST, test, None).await;
    assert_eq!(res.json(), json!({"code": "smtp_not_configured"}));
    for (body, field, reason) in [
        (json!({"from": "a@x.cz"}), "url", "required"),
        (
            json!({"url": "imap://h", "from": "a@x.cz"}),
            "url",
            "invalid",
        ),
        (
            json!({"url": "smtp://h", "from": "nope"}),
            "from",
            "invalid",
        ),
    ] {
        let res = call(&app, &f, Method::PUT, uri, Some(body)).await;
        assert_eq!(res.json()["fields"][field], reason, "{field}");
    }
    let body = json!({"url": "smtps://user:pw@mail.example.com:465", "from": "A <a@x.cz>"});
    let res = call(&app, &f, Method::PUT, uri, Some(body)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json()["smtp"],
        json!({"smtp_set": true, "from": "A <a@x.cz>"})
    );
    assert!(!res.text().contains("pw@"));
    // Only the sender: the URL stays.
    let sealed = stored(&db, &f).await.smtp_url;
    let res = call(
        &app,
        &f,
        Method::PUT,
        uri,
        Some(json!({"from": "B <b@x.cz>"})),
    )
    .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(stored(&db, &f).await.smtp_url, sealed);

    let res = call(&app, &f, Method::POST, test, None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let sent = mail.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, "owner@acme.example");

    // An address the provider did not verify gets no mail.
    user::ActiveModel {
        id: Unchanged(f.owner.user.id),
        email_verified: Set(false),
        ..Default::default()
    }
    .update(&db.conn)
    .await
    .expect("unverify");
    let res = call(&app, &f, Method::POST, test, None).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json(), json!({"code": "no_email"}));
    assert_eq!(mail.sent().len(), 1);

    let res = call(&app, &f, Method::DELETE, uri, None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    let s = stored(&db, &f).await;
    assert!(s.smtp_url.is_none() && s.smtp_from.is_none());
}

#[tokio::test]
async fn access_policy_is_validated_and_normalized() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let uri = "/api/space/settings/access";
    for (body, field) in [
        (
            json!({"mode": "open", "default_role": "admin", "allowed_email_domains": []}),
            "default_role",
        ),
        (
            json!({"mode": "open", "default_role": "viewer", "allowed_email_domains": ["*.x.cz"]}),
            "allowed_email_domains",
        ),
    ] {
        let res = call(&app, &f, Method::PUT, uri, Some(body)).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{field}");
        assert_eq!(res.json()["fields"][field], "invalid");
    }
    let bad_mode = call(
        &app,
        &f,
        Method::PUT,
        uri,
        Some(json!({"mode": "public", "default_role": "viewer", "allowed_email_domains": []})),
    )
    .await;
    assert_eq!(bad_mode.status, StatusCode::BAD_REQUEST);
    let body = json!({"mode": "open", "default_role": "editor", "allowed_email_domains": [" X.cz ", "x.cz"]});
    let res = call(&app, &f, Method::PUT, uri, Some(body)).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.json()["access"],
        json!({"mode": "open", "default_role": "editor", "allowed_email_domains": ["x.cz"]})
    );
}
