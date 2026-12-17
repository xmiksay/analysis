//! API token lifecycle: create (secret once, role caps), use, list, revoke.

use axum::http::{Method, StatusCode};
use sea_orm::EntityTrait;
use serde_json::json;

use crate::common::TestDb;
use crate::common::request::req;
use crate::common::seed::Fixture;
use analysis::entity::api_token;

#[tokio::test]
async fn token_lifecycle() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let res = req(Method::POST, &f.host(), "/api/tokens")
        .session(&f.admin.session)
        .json(json!({"name": " Claude ", "role": "editor"}))
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let body = res.json();
    let secret = body["secret"].as_str().expect("secret").to_string();
    let prefix = body["token"]["prefix"]
        .as_str()
        .expect("prefix")
        .to_string();
    let id = body["token"]["id"].as_str().expect("id").to_string();
    assert!(secret.starts_with(&format!("an_{prefix}_")), "{secret}");
    assert_eq!(body["token"]["name"], "Claude");
    assert_eq!(body["token"]["last_used_at"], serde_json::Value::Null);

    // The secret is never listed again; only its digest is stored.
    let list = req(Method::GET, &f.host(), "/api/tokens")
        .session(&f.admin.session)
        .send(&app)
        .await;
    assert!(!list.text().contains(&secret));
    let stored = api_token::Entity::find().all(&db.conn).await.expect("rows");
    assert!(stored.iter().all(|t| t.token_digest != secret.as_bytes()));

    // It works as Bearer with its role, and its use is recorded.
    let use_it = req(Method::GET, &f.host(), "/api/members")
        .bearer(&secret)
        .send(&app)
        .await;
    assert_eq!(use_it.status, StatusCode::OK);
    let ctx = req(Method::GET, &f.host(), "/api/context")
        .bearer(&secret)
        .send(&app)
        .await;
    assert_eq!(ctx.json()["role"], "editor");
    let admin_only = req(Method::GET, &f.host(), "/api/tokens")
        .bearer(&secret)
        .send(&app)
        .await;
    assert_eq!(admin_only.status, StatusCode::FORBIDDEN);
    let list = req(Method::GET, &f.host(), "/api/tokens")
        .session(&f.admin.session)
        .send(&app)
        .await;
    let mine = list.json();
    let mine = mine
        .as_array()
        .expect("array")
        .iter()
        .find(|t| t["id"] == id.as_str())
        .cloned()
        .expect("listed");
    assert!(mine["last_used_at"].is_string());

    // Revoked → 401.
    let del = req(Method::DELETE, &f.host(), &format!("/api/tokens/{id}"))
        .session(&f.admin.session)
        .send(&app)
        .await;
    assert_eq!(del.status, StatusCode::NO_CONTENT);
    let after = req(Method::GET, &f.host(), "/api/members")
        .bearer(&secret)
        .send(&app)
        .await;
    assert_eq!(after.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn token_role_is_capped() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let create = |session: String, role: &'static str| {
        req(Method::POST, &f.host(), "/api/tokens")
            .session(&session)
            .json(json!({"name": "t", "role": role}))
    };
    let owner = create(f.owner.session.clone(), "owner").send(&app).await;
    assert_eq!(owner.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(owner.json()["fields"]["role"], "owner_not_allowed");
    assert_eq!(
        create(f.owner.session.clone(), "admin")
            .send(&app)
            .await
            .status,
        StatusCode::CREATED
    );
    assert_eq!(
        create(f.admin.session.clone(), "admin")
            .send(&app)
            .await
            .status,
        StatusCode::CREATED
    );
    let empty = req(Method::POST, &f.host(), "/api/tokens")
        .session(&f.admin.session)
        .json(json!({"name": "  ", "role": "viewer"}))
        .send(&app)
        .await;
    assert_eq!(empty.json()["fields"]["name"], "required");
    // Tokens are for content access: even an admin token cannot mint tokens.
    let by_token = req(Method::POST, &f.host(), "/api/tokens")
        .bearer(&f.admin_token)
        .json(json!({"name": "t", "role": "viewer"}))
        .send(&app)
        .await;
    assert_eq!(by_token.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn tokens_of_another_space_cannot_be_revoked() {
    let db = TestDb::new().await;
    let app = db.app();
    let a = Fixture::new(&db.conn, "alpha").await;
    let b = Fixture::new(&db.conn, "bravo").await;
    let list = req(Method::GET, &b.host(), "/api/tokens")
        .session(&b.admin.session)
        .send(&app)
        .await;
    let id = list.json()[0]["id"].as_str().expect("id").to_string();
    let res = req(Method::DELETE, &a.host(), &format!("/api/tokens/{id}"))
        .session(&a.owner.session)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let still = req(Method::GET, &b.host(), "/api/members")
        .bearer(&b.viewer_token)
        .send(&app)
        .await;
    assert_eq!(still.status, StatusCode::OK);
}
