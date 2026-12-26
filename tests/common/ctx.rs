//! The core of each test binary's `Ctx`: a test schema, the router and one
//! space with a member per role; a binary wraps it (`Deref`) or adds its own
//! helpers in an `impl` of its own.

use axum::Router;
use axum::http::{Method, StatusCode};
use serde_json::Value;

use super::request::req;
use super::seed::{Fixture, Person};
use super::{TestDb, TestResponse};

pub struct Ctx {
    pub db: TestDb,
    pub app: Router,
    pub f: Fixture,
}

impl Ctx {
    /// A fresh schema, the full router and the space `slug`.
    pub async fn new(slug: &str) -> Self {
        let db = TestDb::new().await;
        let app = db.app();
        let f = Fixture::new(&db.conn, slug).await;
        Self { db, app, f }
    }

    /// A request as the space's editor.
    pub async fn call(&self, method: Method, path: &str, body: Option<Value>) -> TestResponse {
        call(&self.app, &self.f, &self.f.editor, method, path, body).await
    }

    /// `GET path` as the space's editor → 200 JSON.
    pub async fn json(&self, path: &str) -> Value {
        ok_json(path, self.call(Method::GET, path, None).await)
    }
}

/// A request on `f`'s host as `who` (a session), with an optional JSON body.
pub async fn call(
    app: &Router,
    f: &Fixture,
    who: &Person,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> TestResponse {
    let mut r = req(method, &f.host(), path).session(&who.session);
    if let Some(b) = body {
        r = r.json(b);
    }
    r.send(app).await
}

/// The JSON of `GET path`'s response `res` (fails unless 200).
pub fn ok_json(path: &str, res: TestResponse) -> Value {
    assert_eq!(res.status, StatusCode::OK, "GET {path}: {}", res.text());
    res.json()
}
