//! Member rules: role changes, removal, leaving, multiple owners, the last owner.

use axum::Router;
use axum::http::{Method, StatusCode};
use serde_json::json;
use uuid::Uuid;

use crate::common::request::req;
use crate::common::seed::{self, Fixture};
use crate::common::{TestDb, TestResponse};
use analysis::space::role::Role;

async fn set_role(
    app: &Router,
    f: &Fixture,
    session: &str,
    target: Uuid,
    role: &str,
) -> TestResponse {
    req(Method::PUT, &f.host(), &format!("/api/members/{target}"))
        .session(session)
        .json(json!({ "role": role }))
        .send(app)
        .await
}

async fn remove(app: &Router, f: &Fixture, session: &str, target: Uuid) -> TestResponse {
    req(Method::DELETE, &f.host(), &format!("/api/members/{target}"))
        .session(session)
        .send(app)
        .await
}

#[tokio::test]
async fn lists_members_with_roles() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let res = req(Method::GET, &f.host(), "/api/members")
        .session(&f.viewer.session)
        .send(&app)
        .await;
    let list = res.json();
    let list = list.as_array().expect("array");
    assert_eq!(list.len(), 4);
    let owner = list
        .iter()
        .find(|m| m["user_id"] == f.owner.user.id.to_string())
        .expect("owner");
    assert_eq!(owner["role"], "owner");
    assert_eq!(owner["email"], "owner@acme.example");
    assert_eq!(owner["email_verified"], true);
}

#[tokio::test]
async fn admin_manages_non_owners_up_to_admin() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let s = &f.admin.session;
    let res = set_role(&app, &f, s, f.viewer.user.id, "admin").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["role"], "admin");
    assert_eq!(
        set_role(&app, &f, s, f.viewer.user.id, "viewer")
            .await
            .status,
        StatusCode::OK
    );
    // Never owner, never touching an owner.
    assert_eq!(
        set_role(&app, &f, s, f.editor.user.id, "owner")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        set_role(&app, &f, s, f.owner.user.id, "admin").await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        remove(&app, &f, s, f.owner.user.id).await.status,
        StatusCode::FORBIDDEN
    );
    // Removing a non-owner works; then they are gone.
    assert_eq!(
        remove(&app, &f, s, f.editor.user.id).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(seed::role_of(&db.conn, f.editor.user.id).await, None);
    // Unknown member.
    assert_eq!(
        set_role(&app, &f, s, Uuid::new_v4(), "viewer").await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        remove(&app, &f, s, Uuid::new_v4()).await.status,
        StatusCode::NOT_FOUND
    );
    let bad = req(
        Method::PUT,
        &f.host(),
        &format!("/api/members/{}", f.viewer.user.id),
    )
    .session(s)
    .json(json!({"role": "god"}))
    .send(&app)
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn owners_create_and_manage_owners_but_keep_one() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let o = &f.owner.session;
    // The only owner can neither demote nor remove themself, nor leave.
    assert_eq!(
        set_role(&app, &f, o, f.owner.user.id, "admin").await.json()["code"],
        "last_owner"
    );
    let leave = remove(&app, &f, o, f.owner.user.id).await;
    assert_eq!(leave.status, StatusCode::CONFLICT);
    assert_eq!(leave.json()["code"], "last_owner");

    // A second owner, then the first may leave.
    assert_eq!(
        set_role(&app, &f, o, f.admin.user.id, "owner").await.status,
        StatusCode::OK
    );
    assert_eq!(
        remove(&app, &f, o, f.owner.user.id).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(seed::role_of(&db.conn, f.owner.user.id).await, None);

    // Owners change and remove other owners (while one remains).
    let o2 = &f.admin.session;
    assert_eq!(
        set_role(&app, &f, o2, f.editor.user.id, "owner")
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        set_role(&app, &f, o2, f.editor.user.id, "viewer")
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        set_role(&app, &f, o2, f.editor.user.id, "owner")
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        remove(&app, &f, o2, f.editor.user.id).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        set_role(&app, &f, o2, f.admin.user.id, "editor")
            .await
            .status,
        StatusCode::CONFLICT
    );
}

#[tokio::test]
async fn anyone_may_leave() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    for p in [&f.viewer, &f.editor, &f.admin] {
        assert_eq!(
            remove(&app, &f, &p.session, p.user.id).await.status,
            StatusCode::NO_CONTENT
        );
    }
    // Leaving deletes the user and so ends their sessions.
    let res = remove(&app, &f, &f.viewer.session, f.owner.user.id).await;
    assert_eq!(res.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn viewer_and_editor_cannot_remove_others() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    assert_eq!(
        remove(&app, &f, &f.viewer.session, f.editor.user.id)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        remove(&app, &f, &f.editor.session, f.viewer.user.id)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

/// Two owners demote each other at the same time: the space row lock
/// serializes them, so exactly one wins and one owner remains.
#[tokio::test]
async fn concurrent_demotions_keep_an_owner() {
    let db = TestDb::new().await;
    let app = db.app();
    for round in 0..5 {
        let f = Fixture::new(&db.conn, &format!("race{round}")).await;
        seed::set_role(&db.conn, f.outsider.user.id, Some(Role::Owner)).await;
        let (a, b) = tokio::join!(
            set_role(&app, &f, &f.owner.session, f.outsider.user.id, "admin"),
            set_role(&app, &f, &f.outsider.session, f.owner.user.id, "admin"),
        );
        let ok = [a.status, b.status]
            .iter()
            .filter(|s| **s == StatusCode::OK)
            .count();
        assert_eq!(ok, 1, "round {round}: {} / {}", a.status, b.status);
        let owners = [f.owner.user.id, f.outsider.user.id];
        let mut left = 0;
        for id in owners {
            if seed::role_of(&db.conn, id).await == Some(Role::Owner) {
                left += 1;
            }
        }
        assert_eq!(left, 1, "round {round}");
    }
}

/// The last two owners leave at the same time: under the space row's lock one
/// leaves, the other is the last owner (409 `last_owner`).
#[tokio::test]
async fn concurrent_leaves_keep_an_owner() {
    let db = TestDb::new().await;
    let app = db.app();
    for round in 0..5 {
        let f = Fixture::new(&db.conn, &format!("leave{round}")).await;
        seed::set_role(&db.conn, f.outsider.user.id, Some(Role::Owner)).await;
        let (a, b) = tokio::join!(
            remove(&app, &f, &f.owner.session, f.owner.user.id),
            remove(&app, &f, &f.outsider.session, f.outsider.user.id),
        );
        let mut codes = [a.status, b.status];
        codes.sort();
        assert_eq!(
            codes,
            [StatusCode::NO_CONTENT, StatusCode::CONFLICT],
            "round {round}"
        );
        let lost = if a.status == StatusCode::CONFLICT {
            &a
        } else {
            &b
        };
        assert_eq!(lost.json()["code"], "last_owner");
        let mut left = 0;
        for id in [f.owner.user.id, f.outsider.user.id] {
            if seed::role_of(&db.conn, id).await == Some(Role::Owner) {
                left += 1;
            }
        }
        assert_eq!(left, 1, "round {round}");
    }
}

/// Members of one space never appear in, or get changed through, another.
#[tokio::test]
async fn member_routes_stay_in_their_space() {
    let db = TestDb::new().await;
    let app = db.app();
    let a = Fixture::new(&db.conn, "alpha").await;
    let b = Fixture::new(&db.conn, "bravo").await;
    let res = set_role(&app, &a, &a.owner.session, b.viewer.user.id, "editor").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    let res = remove(&app, &a, &a.owner.session, b.viewer.user.id).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
    assert_eq!(
        seed::role_of(&db.conn, b.viewer.user.id).await,
        Some(Role::Viewer)
    );
}
