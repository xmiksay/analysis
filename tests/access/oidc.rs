//! ID token verification: every broken token fails the login without a session.

use axum::http::StatusCode;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use chrono::Utc;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use sea_orm::EntityTrait;

use crate::common::oidc::OidcMock;
use crate::login::{FAILED, setup};
use crate::{set_session, start_login};
use analysis::entity::{session, user};

/// `(PKCE challenge, claims)` a case registers at the provider.
type Breaker = Box<dyn Fn(&OidcMock, &crate::Started) -> (String, serde_json::Value)>;

/// One claim set broken per case: `(name, claims of a valid token → broken claims)`.
fn claim_breakers() -> Vec<(&'static str, Breaker)> {
    let with = |f: fn(&mut serde_json::Value, &str)| -> Breaker {
        Box::new(move |m, s| {
            let mut c = m.claims("x", &s.nonce);
            f(&mut c, &m.client_id);
            (s.challenge.clone(), c)
        })
    };
    vec![
        (
            "pkce mismatch",
            Box::new(|m, s| ("wrong-challenge".into(), m.claims("x", &s.nonce))),
        ),
        (
            "nonce mismatch",
            Box::new(|m, s| (s.challenge.clone(), m.claims("x", "other"))),
        ),
        (
            "missing nonce",
            with(|c, _| {
                if let Some(o) = c.as_object_mut() {
                    o.remove("nonce");
                }
            }),
        ),
        (
            "wrong audience",
            with(|c, _| c["aud"] = "someone-else".into()),
        ),
        (
            "wrong issuer",
            with(|c, _| c["iss"] = "https://evil.example".into()),
        ),
        (
            "expired",
            with(|c, _| c["exp"] = (Utc::now().timestamp() - 3600).into()),
        ),
        (
            "not yet valid (nbf)",
            with(|c, _| c["nbf"] = (Utc::now().timestamp() + 3600).into()),
        ),
        (
            "several audiences, no azp",
            with(|c, id| c["aud"] = serde_json::json!([id, "other"])),
        ),
        (
            "several audiences, azp of another client",
            with(|c, id| {
                c["aud"] = serde_json::json!([id, "other"]);
                c["azp"] = "other".into();
            }),
        ),
    ]
}

/// Each case breaks one thing; the callback must redirect to the failure page without a cookie.
#[tokio::test]
async fn rejected_callbacks_set_no_session() {
    let (db, mock, app, _) = setup().await;
    for (name, case) in claim_breakers() {
        let s = start_login(&app, "acme", None).await;
        let (challenge, claims) = case(&mock, &s);
        mock.grant("c", &challenge, claims);
        let res = s.callback(&app, "c").await;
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

/// Tokens a test signs itself: `(name, token for the started login)`.
type Forger = Box<dyn Fn(&OidcMock, &crate::Started) -> String>;

#[tokio::test]
async fn forged_tokens_are_rejected() {
    let (db, mock, app, _) = setup().await;
    // A second published key: a token without `kid` matches no key unambiguously.
    mock.publish_extra_key("key-extra");
    let cases: Vec<(&str, Forger)> = vec![
        (
            "alg none",
            Box::new(|m, s| {
                let enc = |v: serde_json::Value| URL_SAFE_NO_PAD.encode(v.to_string());
                let header = serde_json::json!({"alg": "none", "typ": "JWT", "kid": "key-1"});
                format!("{}.{}.", enc(header), enc(m.claims("x", &s.nonce)))
            }),
        ),
        (
            "HS256 with the client secret",
            Box::new(|m, s| {
                let mut h = Header::new(Algorithm::HS256);
                h.kid = Some("key-1".into());
                let key = EncodingKey::from_secret(m.client_secret.as_bytes());
                jsonwebtoken::encode(&h, &m.claims("x", &s.nonce), &key).expect("sign")
            }),
        ),
        (
            "no kid, several keys",
            Box::new(|m, s| m.sign_with(&Header::new(Algorithm::ES256), &m.claims("x", &s.nonce))),
        ),
    ];
    for (name, forge) in cases {
        let s = start_login(&app, "acme", None).await;
        mock.grant_raw("c", &s.challenge, forge(&mock, &s));
        let res = s.callback(&app, "c").await;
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
    let (_db, mock, app, _) = setup().await;
    mock.sign_with_unpublished_key();
    let s = start_login(&app, "acme", None).await;
    mock.grant("c", &s.challenge, mock.claims("x", &s.nonce));
    let res = s.callback(&app, "c").await;
    assert_eq!(res.header("location"), FAILED);
    assert_eq!(set_session(&res), None);
}

/// A token with an unknown `kid` makes the app fetch the JWKS again, once.
#[tokio::test]
async fn key_rotation_refetches_the_jwks_once() {
    let (_db, mock, app, _) = setup().await;
    crate::login(&app, &mock, "acme", "x").await;
    assert_eq!(mock.jwks_fetches(), 1);
    crate::login(&app, &mock, "acme", "x").await;
    assert_eq!(mock.jwks_fetches(), 1, "cached");
    mock.rotate_key("key-2");
    crate::login(&app, &mock, "acme", "x").await;
    assert_eq!(mock.jwks_fetches(), 2, "exactly one refetch");
}

#[tokio::test]
async fn email_verified_is_stored_and_defaults_to_false() {
    let (db, mock, app, _) = setup().await;
    for (sub, verified) in [("yes", Some(true)), ("missing", None)] {
        let s = start_login(&app, "acme", None).await;
        let mut c = mock.claims(sub, &s.nonce);
        if let Some(v) = verified {
            c["email_verified"] = v.into();
        } else if let Some(o) = c.as_object_mut() {
            o.remove("email_verified");
        }
        mock.grant("c", &s.challenge, c);
        assert!(set_session(&s.callback(&app, "c").await).is_some());
    }
    let mut users = user::Entity::find().all(&db.conn).await.expect("users");
    users.sort_by(|a, b| a.subject.cmp(&b.subject));
    let got: Vec<_> = users
        .iter()
        .map(|u| (u.subject.as_str(), u.email_verified))
        .collect();
    assert_eq!(got, [("missing", false), ("yes", true)]);
}
