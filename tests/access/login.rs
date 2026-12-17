//! OIDC login on a space host: the happy path, the browser binding of `state`,
//! sessions, logout. ID token verification cases: `oidc.rs`; isolation
//! between spaces: `isolation.rs`.

use axum::http::{Method, StatusCode};
use chrono::{TimeDelta, Utc};
use sea_orm::{ActiveModelTrait, EntityTrait, Set};

use crate::common::oidc::OidcMock;
use crate::common::request::req;
use crate::common::{BASE_HOST, TestDb, space_host, space_origin};
use crate::{
    callback, login, set_cookie, set_cookie_line, set_session, space_with_mock, start_login,
};
use analysis::entity::{login_state, session, space, user};

pub const FAILED: &str = "http://acme.analysis.test/?login=failed";

/// The space `acme` with its own mock provider.
pub async fn setup() -> (TestDb, OidcMock, axum::Router, space::Model) {
    let db = TestDb::new().await;
    let (space, mock) = space_with_mock(&db.conn, "acme").await;
    let app = db.app();
    (db, mock, app, space)
}

#[tokio::test]
async fn login_creates_user_and_session_and_returns() {
    let (db, mock, app, acme) = setup().await;
    let s = start_login(&app, "acme", Some("/members")).await;
    let pairs: Vec<(String, String)> = s.location.query_pairs().into_owned().collect();
    let get = |k: &str| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
    assert_eq!(s.location.path(), "/authorize");
    assert_eq!(s.location.origin().ascii_serialization(), mock.issuer);
    assert_eq!(get("client_id"), Some(mock.client_id.as_str()));
    assert_eq!(
        get("redirect_uri"),
        Some("http://acme.analysis.test/api/auth/callback")
    );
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
    assert!(!cookie.contains("Domain"), "host-only: {cookie}");
    for attr in [
        "Path=/",
        "HttpOnly",
        "SameSite=Lax",
        "Max-Age=259", // 30 days, give or take the second it took
    ] {
        assert!(cookie.contains(attr), "{attr} in {cookie}");
    }
    assert!(!cookie.contains("Secure"), "http PUBLIC_URL: {cookie}");
    let token = set_session(&res).expect("cookie");

    let users = user::Entity::find().all(&db.conn).await.expect("users");
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].space_id, acme.id);
    assert_eq!(users[0].issuer, mock.issuer);
    assert_eq!(users[0].email.as_deref(), Some("alice@example.com"));
    // Invite only: logged in, but no access.
    assert_eq!(users[0].role, None);
    // Only the digest is stored.
    let s = session::Entity::find()
        .all(&db.conn)
        .await
        .expect("sessions");
    assert_eq!(s.len(), 1);
    assert_ne!(s[0].token_digest, token.as_bytes());

    let me = req(Method::GET, &space_host("acme"), "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(me.status, StatusCode::OK);
    assert_eq!(me.json()["email"], "alice@example.com");
    let ctx = req(Method::GET, &space_host("acme"), "/api/context")
        .session(&token)
        .send(&app)
        .await
        .json();
    assert_eq!(ctx["user"]["email"], "alice@example.com");
    assert!(ctx.get("space").is_none(), "no access: {ctx}");
}

#[tokio::test]
async fn second_login_updates_the_same_user() {
    let (db, mock, app, _) = setup().await;
    login(&app, &mock, "acme", "bob").await;
    let s = start_login(&app, "acme", None).await;
    let mut claims = mock.claims("bob", &s.nonce);
    claims["email"] = "bob@new.example".into();
    mock.grant("c2", &s.challenge, claims);
    let res = s.callback(&app, "c2").await;
    assert_eq!(res.header("location"), "http://acme.analysis.test/");
    let users = user::Entity::find().all(&db.conn).await.expect("users");
    assert_eq!(users.len(), 1);
    assert_eq!(users[0].email.as_deref(), Some("bob@new.example"));
}

#[tokio::test]
async fn https_public_url_sets_secure_cookie() {
    let db = TestDb::new().await;
    let state = crate::common::state(db.conn.clone(), "https://analysis.test", None);
    let in_a_day = chrono::Utc::now() + TimeDelta::days(1);
    let cookie = analysis::auth::session::set_cookie(&state.hosts, "tok", in_a_day);
    assert!(cookie.to_str().expect("ascii").ends_with("; Secure"));
}

#[tokio::test]
async fn state_is_single_use_and_expires() {
    let (db, mock, app, _) = setup().await;
    // Unknown state.
    let res = callback(&app, "acme", "c", "nope", Some("nope")).await;
    assert_eq!(res.header("location"), FAILED);

    // Reused state: the second callback fails even with a fresh grant.
    let s = start_login(&app, "acme", None).await;
    mock.grant("c1", &s.challenge, mock.claims("x", &s.nonce));
    assert!(set_session(&s.callback(&app, "c1").await).is_some());
    mock.grant("c2", &s.challenge, mock.claims("x", &s.nonce));
    assert_eq!(s.callback(&app, "c2").await.header("location"), FAILED);

    // Expired state.
    let s = start_login(&app, "acme", None).await;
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
    let res = req(Method::GET, &space_host("acme"), "/api/auth/login")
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
    let (db, mock, app, _) = setup().await;
    let s = start_login(&app, "acme", None).await;
    assert_eq!(s.cookie, s.state);
    let other = start_login(&app, "acme", None).await;
    for (name, cookie) in [
        ("no cookie", None),
        ("another login's cookie", Some(other.cookie.as_str())),
        ("empty cookie", Some("")),
        ("prefix of the state", Some(&s.state[..10])),
    ] {
        mock.grant("c", &s.challenge, mock.claims("x", &s.nonce));
        let res = callback(&app, "acme", "c", &s.state, cookie).await;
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
    let (_db, _mock, app, _) = setup().await;
    let s = start_login(&app, "acme", None).await;
    // Attacker-controlled text: a forged log line and a flood.
    let error = format!("denied\nFORGED line{}", "A".repeat(500));
    let error: String = url::form_urlencoded::byte_serialize(error.as_bytes()).collect();
    let uri = format!("/api/auth/callback?error={error}&state={}", s.state);
    let (logs, guard) = crate::common::logs::capture();
    let res = req(Method::GET, &space_host("acme"), &uri)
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
async fn return_to_must_be_a_path() {
    let (_db, _mock, app, _) = setup().await;
    for bad in [
        "https://evil.com/",
        "//evil.com",
        "http://acme.analysis.test/members",
        "http://analysis.test/",
        "members",
    ] {
        let uri = format!(
            "/api/auth/login?return_to={}",
            url::form_urlencoded::byte_serialize(bad.as_bytes()).collect::<String>()
        );
        let res = req(Method::GET, &space_host("acme"), &uri).send(&app).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{bad}");
        assert_eq!(res.json()["fields"]["return_to"], "invalid");
    }
}

#[tokio::test]
async fn login_routes_live_on_existing_space_hosts_only() {
    let (_db, _mock, app, _) = setup().await;
    for uri in [
        "/api/auth/login",
        "/api/auth/callback?state=x&code=y",
        "/api/me",
    ] {
        let res = req(Method::GET, BASE_HOST, uri).send(&app).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{uri}");
    }
    let logout = req(Method::POST, BASE_HOST, "/api/auth/logout")
        .send(&app)
        .await;
    assert_eq!(logout.status, StatusCode::NOT_FOUND);
    let nowhere = req(Method::GET, &space_host("nowhere"), "/api/auth/login")
        .send(&app)
        .await;
    assert_eq!(nowhere.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn logout_ends_the_session() {
    let (_db, mock, app, _) = setup().await;
    let token = login(&app, &mock, "acme", "carol").await;
    let res = req(Method::POST, &space_host("acme"), "/api/auth/logout")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert!(set_cookie_line(&res, "analysis_session").is_some_and(|c| c.contains("Max-Age=0")));
    assert_eq!(set_session(&res).as_deref(), Some(""));
    let me = req(Method::GET, &space_host("acme"), "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(me.status, StatusCode::UNAUTHORIZED);
    assert_eq!(me.json()["code"], "unauthenticated");
}

#[tokio::test]
async fn logout_needs_the_own_space_origin() {
    let (_db, mock, app, _) = setup().await;
    let token = login(&app, &mock, "acme", "dave").await;
    for bad in [
        "https://evil.com",
        "http://analysis.test",
        &space_origin("other"),
    ] {
        let res = req(Method::POST, &space_host("acme"), "/api/auth/logout")
            .session(&token)
            .origin(bad)
            .send(&app)
            .await;
        assert_eq!(res.status, StatusCode::FORBIDDEN, "{bad}");
    }
    let me = req(Method::GET, &space_host("acme"), "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(me.status, StatusCode::OK);
}
