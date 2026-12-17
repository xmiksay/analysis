//! Two spaces with two providers: nothing of space A — session cookie, pending
//! login, ID token of A's provider — works on space B.

use axum::http::{Method, StatusCode};
use jsonwebtoken::{Algorithm, Header};

use crate::common::request::req;
use crate::common::{BASE_HOST, TestDb, space_host};
use crate::login::FAILED;
use crate::{callback, login, set_session, space_with_mock, start_login};

const B_FAILED: &str = "http://bravo.analysis.test/?login=failed";

#[tokio::test]
async fn a_session_of_one_space_is_no_session_on_another() {
    let db = TestDb::new().await;
    let (_, mock_a) = space_with_mock(&db.conn, "acme").await;
    space_with_mock(&db.conn, "bravo").await;
    let app = db.app();
    let token = login(&app, &mock_a, "acme", "alice").await;

    let own = req(Method::GET, &space_host("acme"), "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(own.status, StatusCode::OK);
    let other = req(Method::GET, &space_host("bravo"), "/api/me")
        .session(&token)
        .send(&app)
        .await;
    assert_eq!(other.status, StatusCode::UNAUTHORIZED);
    let ctx = req(Method::GET, &space_host("bravo"), "/api/context")
        .session(&token)
        .send(&app)
        .await
        .json();
    assert_eq!(ctx, serde_json::json!({"kind": "space"}));
    let base = req(Method::GET, BASE_HOST, "/api/context")
        .session(&token)
        .send(&app)
        .await
        .json();
    assert_eq!(base, serde_json::json!({"kind": "base"}));
}

#[tokio::test]
async fn an_id_token_of_one_provider_cannot_log_into_another_space() {
    let db = TestDb::new().await;
    let (_, mock_a) = space_with_mock(&db.conn, "acme").await;
    let (_, mock_b) = space_with_mock(&db.conn, "bravo").await;
    let app = db.app();
    let mut header = Header::new(Algorithm::ES256);
    header.kid = Some("key-1".into());

    // A's token as A issued it, and one claiming to be B's: both signed by A's key
    // (same `kid` as B's), so B's JWKS cannot verify them.
    for name in ["A's claims", "B's claims"] {
        let s = start_login(&app, "bravo", None).await;
        let claims = match name {
            "A's claims" => mock_a.claims("alice", &s.nonce),
            _ => mock_b.claims("alice", &s.nonce),
        };
        mock_b.grant_raw("c", &s.challenge, mock_a.sign_with(&header, &claims));
        let res = s.callback(&app, "c").await;
        assert_eq!(res.header("location"), B_FAILED, "{name}");
        assert_eq!(set_session(&res), None, "{name}");
    }
    // B's provider answering with B's audience but A's issuer.
    let s = start_login(&app, "bravo", None).await;
    let mut claims = mock_b.claims("alice", &s.nonce);
    claims["iss"] = mock_a.issuer.clone().into();
    mock_b.grant("c", &s.challenge, claims);
    assert_eq!(s.callback(&app, "c").await.header("location"), B_FAILED);
}

#[tokio::test]
async fn a_login_started_on_one_space_cannot_finish_on_another() {
    let db = TestDb::new().await;
    let (_, mock_a) = space_with_mock(&db.conn, "acme").await;
    space_with_mock(&db.conn, "bravo").await;
    let app = db.app();
    let s = start_login(&app, "acme", None).await;
    mock_a.grant("c", &s.challenge, mock_a.claims("alice", &s.nonce));
    let res = callback(&app, "bravo", "c", &s.state, Some(&s.cookie)).await;
    assert_eq!(res.header("location"), B_FAILED);
    assert_eq!(set_session(&res), None);
    // Not consumed by the foreign callback: the right host still finishes it.
    let res = s.callback(&app, "c").await;
    assert_ne!(res.header("location"), FAILED);
    assert!(set_session(&res).is_some_and(|t| !t.is_empty()));
}
