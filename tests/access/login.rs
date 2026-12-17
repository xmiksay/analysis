//! OIDC login: the happy path, the browser binding of `state`, sessions, logout.
//! ID token verification cases: `oidc.rs`.

use axum::http::{Method, StatusCode};
use chrono::{TimeDelta, Utc};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};

use crate::common::oidc::{CLIENT_ID, OidcMock, REDIRECT_URI};
use crate::common::request::req;
use crate::common::{BASE_HOST, BASE_ORIGIN, TestDb, space_host};
use crate::{callback, login, set_cookie, set_cookie_line, set_session, start_login};
use analysis::entity::{login_state, session, user};

pub const FAILED: &str = "http://analysis.test/?login=failed";

pub async fn setup() -> (TestDb, OidcMock, axum::Router) {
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
    let login_cookie = set_cookie_line_of_start(&app).await;
    for attr in [
        "Path=/api/auth/callback",
        "Max-Age=600",
        "HttpOnly",
        "SameSite=Lax",
    ] {
        assert!(login_cookie.contains(attr), "{attr} in {login_cookie}");
    }
    assert!(
        !login_cookie.contains("Domain"),
        "host-only: {login_cookie}"
    );
    let res = s.callback(&app, "c1").await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    assert_eq!(res.header("location"), "http://acme.analysis.test/members");
    assert_eq!(set_cookie(&res, "analysis_login").as_deref(), Some(""));
    let cookie = set_cookie_line(&res, "analysis_session").expect("session cookie");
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
    let res = s.callback(&app, "c2").await;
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

#[tokio::test]
async fn state_is_single_use_and_expires() {
    let (db, mock, app) = setup().await;
    // Unknown state.
    let res = callback(&app, "c", "nope", Some("nope")).await;
    assert_eq!(res.header("location"), FAILED);

    // Reused state: the second callback fails even with a fresh grant.
    let s = start_login(&app, None).await;
    mock.grant("c1", &s.challenge, mock.claims("x", &s.nonce));
    assert!(set_session(&s.callback(&app, "c1").await).is_some());
    mock.grant("c2", &s.challenge, mock.claims("x", &s.nonce));
    assert_eq!(s.callback(&app, "c2").await.header("location"), FAILED);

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
    assert_eq!(s.callback(&app, "c3").await.header("location"), FAILED);
}

/// The `Set-Cookie` line of `analysis_login` a fresh login start sets.
async fn set_cookie_line_of_start(app: &axum::Router) -> String {
    let res = req(Method::GET, BASE_HOST, "/api/auth/login")
        .send(app)
        .await;
    set_cookie_line(&res, "analysis_login")
        .expect("login cookie")
        .to_string()
}

/// Login CSRF: a callback from a browser that did not start the login (no or another
/// `analysis_login` cookie) fails like any other, and leaves the pending login intact.
#[tokio::test]
async fn callback_needs_the_browser_that_started_the_login() {
    let (db, mock, app) = setup().await;
    let s = start_login(&app, None).await;
    assert_eq!(s.cookie, s.state);
    let other = start_login(&app, None).await;
    for (name, cookie) in [
        ("no cookie", None),
        ("another login's cookie", Some(other.cookie.as_str())),
        ("empty cookie", Some("")),
        ("prefix of the state", Some(&s.state[..10])),
    ] {
        mock.grant("c", &s.challenge, mock.claims("x", &s.nonce));
        let res = callback(&app, "c", &s.state, cookie).await;
        assert_eq!(res.header("location"), FAILED, "{name}");
        assert_eq!(set_session(&res), None, "{name}");
        assert_eq!(
            set_cookie(&res, "analysis_login").as_deref(),
            Some(""),
            "{name}: cleared"
        );
        let pending = login_state::Entity::find_by_id(s.state.clone())
            .one(&db.conn)
            .await
            .expect("query");
        assert!(pending.is_some(), "{name}: the state was consumed");
    }
    // The right browser still completes it.
    mock.grant("ok", &s.challenge, mock.claims("x", &s.nonce));
    assert!(set_session(&s.callback(&app, "ok").await).is_some_and(|t| !t.is_empty()));
}

#[tokio::test]
async fn provider_error_fails_the_login() {
    let (_db, _mock, app) = setup().await;
    let s = start_login(&app, None).await;
    // Attacker-controlled text: a forged log line and a flood.
    let error = format!("denied\nFORGED line{}", "A".repeat(500));
    let error: String = url::form_urlencoded::byte_serialize(error.as_bytes()).collect();
    let uri = format!("/api/auth/callback?error={error}&state={}", s.state);
    let (logs, guard) = crate::common::logs::capture();
    let res = req(Method::GET, BASE_HOST, &uri)
        .cookie(&format!("analysis_login={}", s.cookie))
        .send(&app)
        .await;
    drop(guard);
    assert_eq!(res.header("location"), FAILED);
    let logs = logs.text();
    let line = logs
        .lines()
        .find(|l| l.contains("login failed"))
        .unwrap_or_else(|| panic!("no failure line in:\n{logs}"));
    assert!(line.contains(r"denied\nFORGED line"), "escaped: {line}");
    assert!(!logs.lines().any(|l| l.starts_with("FORGED")), "{logs}");
    assert!(
        line.contains(&"A".repeat(80)) && !line.contains(&"A".repeat(101)),
        "{line}"
    );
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
    assert!(set_cookie_line(&res, "analysis_session").is_some_and(|c| c.contains("Max-Age=0")));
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
