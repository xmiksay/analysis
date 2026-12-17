//! OIDC login: the happy path, every rejected callback, sessions, logout.

use axum::http::{Method, StatusCode};
use chrono::{TimeDelta, Utc};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};

use crate::common::oidc::{CLIENT_ID, OidcMock, REDIRECT_URI};
use crate::common::request::req;
use crate::common::{BASE_HOST, BASE_ORIGIN, TestDb, space_host};
use crate::{callback, login, set_session, start_login};
use analysis::entity::{login_state, session, user};

const FAILED: &str = "http://analysis.test/?login=failed";

async fn setup() -> (TestDb, OidcMock, axum::Router) {
    let db = TestDb::new().await;
    let mock = OidcMock::start().await;
    let app = db.app_with(mock.config(), None);
    (db, mock, app)
}

#[tokio::test]
async fn login_creates_user_and_session_and_returns() {
    let (db, mock, app) = setup().await;
    let s = start_login(&app, Some("http://acme.analysis.test/members")).await;
    let pairs: Vec<(String, String)> = s.location.query_pairs().into_owned().collect();
    let get = |k: &str| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(s.location.path(), "/authorize");
    assert_eq!(get("client_id"), Some(CLIENT_ID));
    assert_eq!(get("redirect_uri"), Some(REDIRECT_URI));
    assert_eq!(get("response_type"), Some("code"));
    assert_eq!(get("code_challenge_method"), Some("S256"));
    assert_eq!(get("scope"), Some("openid email profile"));

    mock.grant("c1", &s.challenge, mock.claims("alice", &s.nonce));
    let res = callback(&app, "c1", &s.state).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert_eq!(res.header("location"), "http://acme.analysis.test/members");
    let cookie = res.header("set-cookie");
    for attr in [
        "Domain=analysis.test",
        "Path=/",
        "HttpOnly",
        "SameSite=Lax",
        "Max-Age=2592000",
    ] {
        assert!(cookie.contains(attr), "{attr} in {cookie}");
    }
    assert!(!cookie.contains("Secure"), "http PUBLIC_URL: {cookie}");
    let token = set_session(&res).expect("cookie");

    let users = user::Entity::find().all(&db.conn).await.expect("users");
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].issuer, mock.issuer);
    assert_eq!(users[0].email.as_deref(), Some("alice@example.com"));
    // Only the digest is stored.
    let s = session::Entity::find()
        .all(&db.conn)
        .await
        .expect("sessions");
    assert_eq!(s.len(), 1);
    assert_ne!(s[0].token_digest, token.as_bytes());

    // The same cookie works on the base host and on any space host.
    for host in [BASE_HOST.to_string(), space_host("acme")] {
        let me = req(Method::GET, &host, "/api/me")
            .session(&token)
            .send(&app)
            .await;
        assert_eq!(me.status, StatusCode::OK, "{host}");
        assert_eq!(me.json()["email"], "alice@example.com");
    }
}

#[tokio::test]
async fn second_login_updates_the_same_user() {
    let (db, mock, app) = setup().await;
    login(&app, &mock, "bob").await;
    let s = start_login(&app, None).await;
    let mut claims = mock.claims("bob", &s.nonce);
    claims["email"] = "bob@new.example".into();
    mock.grant("c2", &s.challenge, claims);
    let res = callback(&app, "c2", &s.state).await;
    assert_eq!(res.header("location"), "http://analysis.test/");
    let users = user::Entity::find().all(&db.conn).await.expect("users");
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].email.as_deref(), Some("bob@new.example"));
}

#[tokio::test]
async fn https_public_url_sets_secure_cookie() {
    let db = TestDb::new().await;
    let mock = OidcMock::start().await;
    let state = crate::common::state(
        db.conn.clone(),
        "https://analysis.test",
        mock.config(),
        None,
    );
    let token = analysis::auth::session::create(
        &db.conn,
        crate::common::seed::user(&db.conn, "s@x.cz").await.id,
    )
    .await
    .expect("session");
    let cookie = analysis::auth::session::set_cookie(&state.hosts, &token);
    assert!(cookie.to_str().expect("ascii").ends_with("; Secure"));
}

/// `(PKCE challenge, claims)` a case registers at the provider.
type Breaker = Box<dyn Fn(&OidcMock, &crate::Started) -> (String, serde_json::Value)>;

/// Each case breaks one thing; the callback must redirect to the failure page without a cookie.
#[tokio::test]
async fn rejected_callbacks_set_no_session() {
    let (db, mock, app) = setup().await;
    let cases: Vec<(&str, Breaker)> = vec![
        (
            "pkce mismatch",
            Box::new(|m, s| ("wrong-challenge".into(), m.claims("x", &s.nonce))),
        ),
        (
            "nonce mismatch",
            Box::new(|m, s| (s.challenge.clone(), m.claims("x", "other"))),
        ),
        (
            "wrong audience",
            Box::new(|m, s| {
                let mut c = m.claims("x", &s.nonce);
                c["aud"] = "someone-else".into();
                (s.challenge.clone(), c)
            }),
        ),
        (
            "wrong issuer",
            Box::new(|m, s| {
                let mut c = m.claims("x", &s.nonce);
                c["iss"] = "https://evil.example".into();
                (s.challenge.clone(), c)
            }),
        ),
        (
            "expired",
            Box::new(|m, s| {
                let mut c = m.claims("x", &s.nonce);
                c["exp"] = (Utc::now().timestamp() - 3600).into();
                (s.challenge.clone(), c)
            }),
        ),
    ];
    for (name, case) in cases {
        let s = start_login(&app, None).await;
        let (challenge, claims) = case(&mock, &s);
        mock.grant("c", &challenge, claims);
        let res = callback(&app, "c", &s.state).await;
        assert_eq!(res.status, StatusCode::SEE_OTHER, "{name}");
        assert_eq!(res.header("location"), FAILED, "{name}");
        assert_eq!(set_session(&res), None, "{name}");
    }
    assert!(
        session::Entity::find()
            .all(&db.conn)
            .await
            .expect("sessions")
            .is_empty()
    );
}

#[tokio::test]
async fn token_signed_by_unpublished_key_is_rejected() {
    let (_db, mock, app) = setup().await;
    mock.sign_with_unpublished_key();
    let s = start_login(&app, None).await;
    mock.grant("c", &s.challenge, mock.claims("x", &s.nonce));
    let res = callback(&app, "c", &s.state).await;
    assert_eq!(res.header("location"), FAILED);
    assert_eq!(set_session(&res), None);
}

#[tokio::test]
async fn state_is_single_use_and_expires() {
    let (db, mock, app) = setup().await;
    // Unknown state.
    let res = callback(&app, "c", "nope").await;
    assert_eq!(res.header("location"), FAILED);

    // Reused state: the second callback fails even with a fresh grant.
    let s = start_login(&app, None).await;
    mock.grant("c1", &s.challenge, mock.claims("x", &s.nonce));
    assert!(set_session(&callback(&app, "c1", &s.state).await).is_some());
    mock.grant("c2", &s.challenge, mock.claims("x", &s.nonce));
    assert_eq!(
        callback(&app, "c2", &s.state).await.header("location"),
        FAILED
    );

    // Expired state.
    let s = start_login(&app, None).await;
    let row = login_state::Entity::find_by_id(s.state.clone())
        .one(&db.conn)
        .await
        .expect("query")
        .expect("pending login");
    let mut active: login_state::ActiveModel = row.into();
    active.expires_at = Set(Utc::now() - TimeDelta::seconds(1));
    active.update(&db.conn).await.expect("expire");
    mock.grant("c3", &s.challenge, mock.claims("x", &s.nonce));
    assert_eq!(
        callback(&app, "c3", &s.state).await.header("location"),
        FAILED
    );
}

#[tokio::test]
async fn provider_error_fails_the_login() {
    let (_db, _mock, app) = setup().await;
    let s = start_login(&app, None).await;
    let uri = format!("/api/auth/callback?error=access_denied&state={}", s.state);
    let res = req(Method::GET, BASE_HOST, &uri).send(&app).await;
    assert_eq!(res.header("location"), FAILED);
}

#[tokio::test]
async fn return_to_must_be_our_host() {
    let (_db, _mock, app) = setup().await;
    for bad in [
        "https://evil.com/",
        "//evil.com",
        "http://analysis.test.evil.com/",
        "http://x.y.analysis.test/",
    ] {
        let uri = format!(
            "/api/auth/login?return_to={}",
            url::form_urlencoded::byte_serialize(bad.as_bytes()).collect::<String>()
        );
        let res = req(Method::GET, BASE_HOST, &uri).send(&app).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(res.json()["fields"]["return_to"], "invalid");
    }
}

#[tokio::test]
async fn login_routes_live_on_the_base_host_only() {
    let (_db, _mock, app) = setup().await;
    for uri in ["/api/auth/login", "/api/auth/callback?state=x&code=y"] {
        let res = req(Method::GET, &space_host("acme"), uri).send(&app).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{uri}");
    }
}

#[tokio::test]
async fn logout_ends_the_session() {
    let (_db, mock, app) = setup().await;
    let token = login(&app, &mock, "carol").await;
    let res = req(Method::POST, BASE_HOST, "/api/auth/logout")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert!(res.header("set-cookie").contains("Max-Age=0"));
    assert_eq!(set_session(&res).as_deref(), Some(""));
    let me = req(Method::GET, BASE_HOST, "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
    assert_eq!(me.json()["code"], "unauthenticated");
}

#[tokio::test]
async fn logout_needs_our_origin() {
    let (_db, mock, app) = setup().await;
    let token = login(&app, &mock, "dave").await;
    let res = req(Method::POST, BASE_HOST, "/api/auth/logout")
        .session(&token)
        .origin("https://evil.com")
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::FORBIDDEN);
    let me = req(Method::GET, BASE_HOST, "/api/me")
        .session(&token)
        .origin(BASE_ORIGIN)
        .send(&app)
        .await;
    assert_eq!(me.status, StatusCode::OK);
}
