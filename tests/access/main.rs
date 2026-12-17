//! Phase 2 — auth and spaces, as one test binary (one link step).

#[path = "../common/mod.rs"]
mod common;

mod cli;
mod hosts;
mod invitations;
mod login;
mod members;
mod roles;
mod spaces;
mod tokens;

use axum::Router;
use axum::http::{Method, StatusCode};
use common::oidc::OidcMock;
use common::request::req;
use common::{BASE_HOST, TestResponse};

/// The parameters of the provider redirect of a started login.
pub struct Started {
    pub state: String,
    pub nonce: String,
    pub challenge: String,
    pub location: url::Url,
}

pub async fn start_login(app: &Router, return_to: Option<&str>) -> Started {
    let uri = match return_to {
        Some(r) => format!(
            "/api/auth/login?return_to={}",
            url::form_urlencoded::byte_serialize(r.as_bytes()).collect::<String>()
        ),
        None => "/api/auth/login".into(),
    };
    let res = req(Method::GET, BASE_HOST, &uri).send(app).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER, "{}", res.text());
    let location = url::Url::parse(res.header("location")).expect("provider URL");
    let param = |k: &str| {
        location
            .query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
            .unwrap_or_else(|| panic!("no {k} in {location}"))
    };
    Started {
        state: param("state"),
        nonce: param("nonce"),
        challenge: param("code_challenge"),
        location: location.clone(),
    }
}

pub async fn callback(app: &Router, code: &str, state: &str) -> TestResponse {
    req(
        Method::GET,
        BASE_HOST,
        &format!("/api/auth/callback?code={code}&state={state}"),
    )
    .send(app)
    .await
}

/// The `analysis_session` value a response sets (`Some("")` when it clears it).
pub fn set_session(res: &TestResponse) -> Option<String> {
    let c = res.header("set-cookie");
    c.strip_prefix("analysis_session=")
        .map(|rest| rest.split(';').next().unwrap_or_default().to_string())
}

/// A full login of `sub` through the mock provider; returns the session token.
pub async fn login(app: &Router, mock: &OidcMock, sub: &str) -> String {
    let s = start_login(app, None).await;
    mock.grant("code-ok", &s.challenge, mock.claims(sub, &s.nonce));
    let res = callback(app, "code-ok", &s.state).await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    set_session(&res)
        .filter(|t| !t.is_empty())
        .expect("session cookie")
}
