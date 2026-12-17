//! Host classification, the boot context, CSRF, isolation between spaces,
//! session sliding and the cleanup of expired rows.

use axum::http::{Method, StatusCode};
use chrono::{TimeDelta, Utc};
use sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, Set};

use crate::common::request::req;
use crate::common::seed::{self, Fixture};
use crate::common::{BASE_HOST, BASE_ORIGIN, TestDb, space_host, space_origin};
use analysis::entity::{invitation, login_state, session};
use analysis::space::invitations;
use analysis::space::role::Role;
use analysis::token;

#[tokio::test]
async fn unknown_hosts_are_404_but_probes_answer() {
    let db = TestDb::new().await;
    let app = db.app();
    for host in [
        "evil.com",
        "analysis.test:8080",
        "a.b.analysis.test",
        "www.analysis.test",
        "127.0.0.1",
    ] {
        let res = req(Method::GET, host, "/api/context").send(&app).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{host}");
        assert_eq!(res.json()["code"], "not_found");
        let live = req(Method::GET, host, "/api/live").send(&app).await;
        assert_eq!(live.status, StatusCode::OK, "{host}");
        let health = req(Method::GET, host, "/api/health").send(&app).await;
        assert_eq!(health.status, StatusCode::OK, "{host}");
    }
}

#[tokio::test]
async fn context_describes_host_user_and_membership() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;

    let anon = req(Method::GET, BASE_HOST, "/api/context")
        .send(&app)
        .await
        .json();
    assert_eq!(
        anon,
        serde_json::json!({"kind": "base", "base_url": "http://analysis.test"})
    );

    let base = req(Method::GET, BASE_HOST, "/api/context")
        .session(&f.admin.session)
        .send(&app)
        .await
        .json();
    assert_eq!(base["kind"], "base");
    assert_eq!(base["user"]["email"], "admin@acme.example");
    assert!(base.get("space").is_none());

    let space = req(Method::GET, &f.host(), "/api/context")
        .session(&f.admin.session)
        .send(&app)
        .await
        .json();
    assert_eq!(space["kind"], "space");
    assert_eq!(
        space["space"],
        serde_json::json!({"slug": "acme", "name": "Space acme"})
    );
    assert_eq!(space["role"], "admin");

    // A non-member sees the same as on a host of a space that does not exist.
    let outsider = req(Method::GET, &f.host(), "/api/context")
        .session(&f.outsider.session)
        .send(&app)
        .await
        .json();
    let nowhere = req(Method::GET, &space_host("nowhere"), "/api/context")
        .session(&f.outsider.session)
        .send(&app)
        .await
        .json();
    assert_eq!(outsider, nowhere);
    assert!(outsider.get("space").is_none() && outsider.get("role").is_none());

    let token = req(Method::GET, &f.host(), "/api/context")
        .bearer(&f.editor_token)
        .send(&app)
        .await
        .json();
    assert_eq!(token["role"], "editor");
    assert!(token.get("user").is_none());
}

#[tokio::test]
async fn non_member_and_missing_space_look_the_same() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let member_of_none = req(Method::GET, &f.host(), "/api/members")
        .session(&f.outsider.session)
        .send(&app)
        .await;
    let no_space = req(Method::GET, &space_host("nowhere"), "/api/members")
        .session(&f.outsider.session)
        .send(&app)
        .await;
    assert_eq!(member_of_none.status, StatusCode::NOT_FOUND);
    assert_eq!(no_space.status, StatusCode::NOT_FOUND);
    assert_eq!(member_of_none.body, no_space.body);
}

#[tokio::test]
async fn api_tokens_are_bound_to_their_space_host() {
    let db = TestDb::new().await;
    let app = db.app();
    let a = Fixture::new(&db.conn, "alpha").await;
    let b = Fixture::new(&db.conn, "bravo").await;

    let own = req(Method::GET, &a.host(), "/api/members")
        .bearer(&a.admin_token)
        .send(&app)
        .await;
    assert_eq!(own.status, StatusCode::OK);
    for (host, uri) in [
        (b.host(), "/api/members"),
        (b.host(), "/api/context"),
        (BASE_HOST.to_string(), "/api/spaces"),
        (BASE_HOST.to_string(), "/api/context"),
        (space_host("nowhere"), "/api/members"),
    ] {
        let res = req(Method::GET, &host, uri)
            .bearer(&a.admin_token)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{host}{uri}");
    }
    // A well-formed but unknown token, and garbage.
    let (_, unknown) = token::new_api_token().expect("token");
    for t in [unknown.as_str(), "garbage"] {
        let res = req(Method::GET, &a.host(), "/api/members")
            .bearer(t)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::UNAUTHORIZED, "{t}");
    }
}

#[tokio::test]
async fn cookie_mutations_need_our_origin_bearer_does_not() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let rename = |origin: &str| {
        req(Method::PUT, &f.host(), "/api/space")
            .session(&f.owner.session)
            .origin(origin)
            .json(serde_json::json!({"name": "Renamed"}))
    };
    for bad in [
        "",
        "null",
        "https://evil.com",
        "http://other.analysis.test",
        "https://acme.analysis.test",
    ] {
        let res = rename(bad).send(&app).await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "origin {bad:?}");
        assert_eq!(res.json()["code"], "forbidden");
    }
    for good in [BASE_ORIGIN.to_string(), space_origin("acme")] {
        assert_eq!(
            rename(&good).send(&app).await.status,
            StatusCode::OK,
            "{good}"
        );
    }
    // No token-callable mutation manages the space; logout is one any caller may send.
    let bearer = req(Method::POST, &f.host(), "/api/auth/logout")
        .bearer(&f.admin_token)
        .origin("https://evil.com")
        .send(&app)
        .await;
    assert_eq!(bearer.status, StatusCode::NO_CONTENT);
    // Reads need no Origin.
    let read = req(Method::GET, &f.host(), "/api/members")
        .session(&f.viewer.session)
        .origin("")
        .send(&app)
        .await;
    assert_eq!(read.status, StatusCode::OK);
}

#[tokio::test]
async fn session_slides_at_most_every_five_minutes() {
    let db = TestDb::new().await;
    let app = db.app();
    let u = seed::user(&db.conn, "slide@x.cz").await;
    let token = seed::session(&db.conn, u.id).await;

    let fresh = req(Method::GET, BASE_HOST, "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(fresh.status, StatusCode::OK);
    assert_eq!(fresh.header("set-cookie"), "", "no refresh within 5 min");

    let row = session::Entity::find()
        .filter(session::Column::TokenDigest.eq(token::digest(&token)))
        .one(&db.conn)
        .await
        .expect("query")
        .expect("session");
    let old = Utc::now() - TimeDelta::minutes(10);
    let mut active: session::ActiveModel = row.clone().into();
    active.last_seen_at = Set(old);
    active.expires_at = Set(Utc::now() + TimeDelta::days(1));
    active.update(&db.conn).await.expect("age session");

    let slid = req(Method::GET, BASE_HOST, "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert!(slid.header("set-cookie").contains("Max-Age=2592000"));
    let row = session::Entity::find_by_id(row.id)
        .one(&db.conn)
        .await
        .expect("q")
        .expect("row");
    assert!(row.last_seen_at > old);
    assert!(row.expires_at > Utc::now() + TimeDelta::days(29));

    // Expired sessions are not sessions.
    let mut active: session::ActiveModel = row.into();
    active.expires_at = Set(Utc::now() - TimeDelta::seconds(1));
    active.update(&db.conn).await.expect("expire");
    let gone = req(Method::GET, BASE_HOST, "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(gone.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn cleanup_purges_only_expired_rows() {
    let db = TestDb::new().await;
    let u = seed::user(&db.conn, "c@x.cz").await;
    let live = seed::session(&db.conn, u.id).await;
    let dead = seed::session(&db.conn, u.id).await;
    session::Entity::update_many()
        .col_expr(session::Column::ExpiresAt, Utc::now().into())
        .filter(session::Column::TokenDigest.eq(token::digest(&dead)))
        .exec(&db.conn)
        .await
        .expect("expire session");
    login_state::Entity::insert(login_state::ActiveModel {
        state: Set("old".into()),
        nonce: Set("n".into()),
        pkce_verifier: Set("v".into()),
        return_to: Set("/".into()),
        expires_at: Set(Utc::now() - TimeDelta::minutes(1)),
    })
    .exec(&db.conn)
    .await
    .expect("login state");
    let s = seed::space(&db.conn, "acme").await;
    invitations::insert(&db.conn, s.id, "a@x.cz".into(), Role::Viewer, None)
        .await
        .expect("inv");
    let (old, _) = invitations::insert(&db.conn, s.id, "b@x.cz".into(), Role::Viewer, None)
        .await
        .expect("inv");
    invitation::Entity::update_many()
        .col_expr(
            invitation::Column::ExpiresAt,
            (Utc::now() - TimeDelta::days(1)).into(),
        )
        .filter(invitation::Column::Id.eq(old.id))
        .exec(&db.conn)
        .await
        .expect("expire invitation");

    let purged = analysis::cleanup::purge(&db.conn).await.expect("purge");
    assert_eq!(
        purged,
        analysis::cleanup::Purged {
            sessions: 1,
            logins: 1,
            invitations: 1
        }
    );
    let left = session::Entity::find()
        .all(&db.conn)
        .await
        .expect("sessions");
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].token_digest, token::digest(&live));
    assert_eq!(
        invitation::Entity::find()
            .all(&db.conn)
            .await
            .expect("inv")
            .len(),
        1
    );
}
