//! Phase 14 B — feed tokens and the digest feeds (Atom, widget JSON), as one
//! test binary.

#[path = "../common/mod.rs"]
mod common;

mod access;
mod content;
mod tokens;

use axum::Router;
use axum::http::{Method, StatusCode};
use common::TestResponse;
use common::request::req;
use common::seed::{Fixture, Person};
use serde_json::{Value, json};

/// A created feed token: its id, secret and the answer's ready URLs.
pub struct Created {
    pub id: String,
    pub secret: String,
    pub body: Value,
}

/// `who` creates a feed token named `name` on the fixture's space.
pub async fn create(app: &Router, f: &Fixture, who: &Person, name: &str) -> Created {
    let res = req(Method::POST, &f.host(), "/api/feed-tokens")
        .session(&who.session)
        .json(json!({ "name": name }))
        .send(app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let body = res.json();
    Created {
        id: body["token"]["id"].as_str().expect("id").to_string(),
        secret: body["secret"].as_str().expect("secret").to_string(),
        body,
    }
}

/// `GET /feeds/{slug}/{file}?token=…` on `host` (`token` as sent, unencoded:
/// the tests' tokens are `[a-z0-9_]`).
pub async fn feed(app: &Router, host: &str, slug: &str, file: &str, token: &str) -> TestResponse {
    req(
        Method::GET,
        host,
        &format!("/feeds/{slug}/{file}?token={token}"),
    )
    .send(app)
    .await
}

/// The fixture's widget with `token`.
pub async fn widget(app: &Router, f: &Fixture, token: &str) -> TestResponse {
    feed(app, &f.host(), &f.space.slug, "widget.json", token).await
}

/// The fixture's Atom feed with `token`.
pub async fn atom(app: &Router, f: &Fixture, token: &str) -> TestResponse {
    feed(app, &f.host(), &f.space.slug, "digests.atom", token).await
}
