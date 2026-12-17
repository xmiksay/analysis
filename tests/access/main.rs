//! Phase 2 — auth and spaces, as one test binary (one link step).

#[path = "../common/mod.rs"]
mod common;

mod cli;
mod grants;
mod hosts;
mod invitations;
mod login;
mod members;
mod oidc;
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
    /// The `analysis_login` cookie the login set (the browser binding of `state`).
    pub cookie: String,
}

impl Started {
    /// The provider's redirect back, from the browser that started the login.
    pub async fn callback(&self, app: &Router, code: &str) -> TestResponse {
        callback(app, code, &self.state, Some(&self.cookie)).await
    }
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
    let cookie = set_cookie(&res, "analysis_login").expect("login cookie");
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
        cookie,
    }
}

/// The callback with `login_cookie` as the `analysis_login` cookie (`None`: no cookie).
pub async fn callback(
    app: &Router,
    code: &str,
    state: &str,
    login_cookie: Option<&str>,
) -> TestResponse {
    let mut r = req(
        Method::GET,
        BASE_HOST,
        &format!("/api/auth/callback?code={code}&state={state}"),
    );
    if let Some(c) = login_cookie {
        r = r.cookie(&format!("analysis_login={c}"));
    }
    r.send(app).await
}

/// The whole `Set-Cookie` line of cookie `name` a response sets.
pub fn set_cookie_line<'a>(res: &'a TestResponse, name: &str) -> Option<&'a str> {
    res.headers
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|c| c.starts_with(&format!("{name}=")))
}

/// The value of cookie `name` a response sets (`Some("")` when it clears it).
pub fn set_cookie(res: &TestResponse, name: &str) -> Option<String> {
    set_cookie_line(res, name).map(|c| {
        c[name.len() + 1..]
            .split(';')
            .next()
            .unwrap_or_default()
            .to_string()
    })
}

/// The `analysis_session` value a response sets (`Some("")` when it clears it).
pub fn set_session(res: &TestResponse) -> Option<String> {
    set_cookie(res, "analysis_session")
}

/// A full login of `sub` through the mock provider; returns the session token.
pub async fn login(app: &Router, mock: &OidcMock, sub: &str) -> String {
    let s = start_login(app, None).await;
    mock.grant("code-ok", &s.challenge, mock.claims(sub, &s.nonce));
    let res = s.callback(app, "code-ok").await;
    assert_eq!(res.status, StatusCode::SEE_OTHER);
    set_session(&res)
        .filter(|t| !t.is_empty())
        .expect("session cookie")
}
