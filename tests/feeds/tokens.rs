//! Feed token lifecycle: create (secret and URLs once), list (own / an
//! admin's all), use, revoke (own / an admin's any), the cap, and a token
//! dying with its member's membership.

use axum::http::{Method, StatusCode};
use sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use serde_json::{Value, json};

use crate::common::TestDb;
use crate::common::request::req;
use crate::common::seed::{self, Fixture};
use crate::{create, widget};
use analysis::entity::feed_token;

async fn list(app: &axum::Router, f: &Fixture, session: &str) -> Vec<Value> {
    let res = req(Method::GET, &f.host(), "/api/feed-tokens")
        .session(session)
        .send(app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    res.json().as_array().expect("array").clone()
}

fn names(items: &[Value]) -> Vec<&str> {
    items
        .iter()
        .map(|t| t["name"].as_str().unwrap_or_default())
        .collect()
}

#[tokio::test]
async fn feed_token_lifecycle() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "ftok").await;
    let mine = create(&app, &f, &f.viewer, " Reader ").await;
    let prefix = mine.body["token"]["prefix"].as_str().expect("prefix");
    assert!(
        mine.secret.starts_with(&format!("af_{prefix}_")),
        "{}",
        mine.secret
    );
    assert_eq!(mine.body["token"]["name"], "Reader");
    assert_eq!(mine.body["token"]["mine"], true);
    assert_eq!(mine.body["token"]["last_used_at"], Value::Null);
    assert_eq!(
        mine.body["token"]["member"]["id"],
        json!(f.viewer.user.id.to_string())
    );
    let origin = f.origin();
    assert_eq!(
        mine.body["urls"],
        json!({
            "atom": format!("{origin}/feeds/ftok/digests.atom?token={}", mine.secret),
            "widget": format!("{origin}/feeds/ftok/widget.json?token={}", mine.secret),
        })
    );
    let editors = create(&app, &f, &f.editor, "Editor's").await;

    // Only the digest is stored; the secret is never listed again.
    let stored = feed_token::Entity::find()
        .all(&db.conn)
        .await
        .expect("rows");
    assert_eq!(stored.len(), 2);
    assert!(
        stored
            .iter()
            .all(|t| t.token_digest != mine.secret.as_bytes())
    );
    let viewer_list = list(&app, &f, &f.viewer.session).await;
    assert_eq!(names(&viewer_list), ["Reader"], "a member sees their own");
    let admin_list = list(&app, &f, &f.admin.session).await;
    assert_eq!(names(&admin_list), ["Editor's", "Reader"], "an admin all");
    assert!(admin_list.iter().all(|t| t["mine"] == false));
    let raw = serde_json::to_string(&admin_list).expect("json");
    assert!(!raw.contains(&mine.secret) && !raw.contains(&editors.secret));

    // Used: its last use is recorded.
    assert_eq!(widget(&app, &f, &mine.secret).await.status, StatusCode::OK);
    let viewer_list = list(&app, &f, &f.viewer.session).await;
    assert!(viewer_list[0]["last_used_at"].is_string());

    // A member revokes only their own (another's is 404, like an unknown one).
    let path = |id: &str| format!("/api/feed-tokens/{id}");
    let del = |id: String, session: String| {
        let app = app.clone();
        let host = f.host();
        async move {
            req(Method::DELETE, &host, &path(&id))
                .session(&session)
                .send(&app)
                .await
                .status
        }
    };
    let viewer = f.viewer.session.clone();
    assert_eq!(
        del(editors.id.clone(), viewer.clone()).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        del(mine.id.clone(), viewer.clone()).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        del(mine.id.clone(), viewer.clone()).await,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        widget(&app, &f, &mine.secret).await.status,
        StatusCode::NOT_FOUND
    );
    // An admin revokes anyone's.
    let admin = f.admin.session.clone();
    assert_eq!(
        del(editors.id.clone(), admin.clone()).await,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        widget(&app, &f, &editors.secret).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(del("nope".into(), admin).await, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn people_manage_feed_tokens_api_tokens_never() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "ftok-roles").await;
    for p in [&f.viewer, &f.editor, &f.admin, &f.owner] {
        create(&app, &f, p, "mine").await;
    }
    for token in [&f.viewer_token, &f.admin_token] {
        let res = req(Method::GET, &f.host(), "/api/feed-tokens")
            .bearer(token)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::FORBIDDEN);
        let res = req(Method::POST, &f.host(), "/api/feed-tokens")
            .bearer(token)
            .json(json!({"name": "x"}))
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::FORBIDDEN);
    }
    // No role in the space: the space does not exist for them.
    let res = req(Method::POST, &f.host(), "/api/feed-tokens")
        .session(&f.outsider.session)
        .origin(&f.origin())
        .json(json!({"name": "x"}))
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    for (body, field) in [
        (json!({"name": "  "}), "required"),
        (json!({"name": "x".repeat(101)}), "too_long"),
    ] {
        let res = req(Method::POST, &f.host(), "/api/feed-tokens")
            .session(&f.viewer.session)
            .json(body)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(res.json()["fields"]["name"], field);
    }
    // 20 per member.
    for i in 1..20 {
        create(&app, &f, &f.viewer, &format!("t{i}")).await;
    }
    let res = req(Method::POST, &f.host(), "/api/feed-tokens")
        .session(&f.viewer.session)
        .json(json!({"name": "one too many"}))
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["code"], "too_many_feed_tokens");
    create(&app, &f, &f.editor, "another member's own cap").await;
}

#[tokio::test]
async fn a_feed_token_dies_with_its_membership() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "ftok-members").await;
    let removed = create(&app, &f, &f.viewer, "removed").await;
    let left = create(&app, &f, &f.editor, "left").await;
    let kept = create(&app, &f, &f.admin, "kept").await;
    let demoted = create(&app, &f, &f.owner, "role lost").await;

    // Removed by an admin.
    let res = req(
        Method::DELETE,
        &f.host(),
        &format!("/api/members/{}", f.viewer.user.id),
    )
    .session(&f.admin.session)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.text());
    // Left the space.
    let res = req(
        Method::DELETE,
        &f.host(),
        &format!("/api/members/{}", f.editor.user.id),
    )
    .session(&f.editor.session)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT, "{}", res.text());
    // A user row without a role (no member, e.g. an `idp` login without one).
    seed::set_role(&db.conn, f.owner.user.id, None).await;

    for gone in [&removed, &left, &demoted] {
        assert_eq!(
            widget(&app, &f, &gone.secret).await.status,
            StatusCode::NOT_FOUND,
            "{}",
            gone.secret
        );
    }
    assert_eq!(widget(&app, &f, &kept.secret).await.status, StatusCode::OK);
    let rows = feed_token::Entity::find()
        .filter(feed_token::Column::SpaceId.eq(f.space.id))
        .all(&db.conn)
        .await
        .expect("rows");
    let mut names: Vec<&str> = rows.iter().map(|t| t.name.as_str()).collect();
    names.sort();
    assert_eq!(names, ["kept", "role lost"], "a removal deletes them");
}
