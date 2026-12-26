//! Phase 11 — public and shared spaces, as one test binary: the trust
//! routes (`trust.rs`), reads of followed spaces and their isolation
//! (`reader.rs`, `summaries.rs`, `links.rs`), the public pages on the base host
//! (`public.rs`), digests (`digests.rs`), shared news (`news.rs`, phase 15) and
//! impossible path values (`nul.rs`).

#[path = "../common/mod.rs"]
mod common;

mod digests;
mod links;
mod news;
mod nul;
mod public;
mod reader;
mod summaries;
mod trust;

use axum::Router;
use axum::http::{Method, StatusCode};
use common::request::req;
use common::seed::{Fixture, Person};
use common::{BASE_HOST, TestDb, TestResponse};
use serde_json::{Value, json};

/// A test schema, the router, a reader space `r` and a publisher space `p`,
/// each with a member per role.
pub struct Ctx {
    pub db: TestDb,
    pub app: Router,
    pub r: Fixture,
    pub p: Fixture,
}

impl Ctx {
    /// Spaces `{name}-r` and `{name}-p`.
    pub async fn new(name: &str) -> Self {
        let db = TestDb::new().await;
        let app = db.app();
        let r = Fixture::new(&db.conn, &format!("{name}-r")).await;
        let p = Fixture::new(&db.conn, &format!("{name}-p")).await;
        Self { db, app, r, p }
    }

    /// A request on `f`'s host as `who` (a session), with an optional body.
    pub async fn call(
        &self,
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
        r.send(&self.app).await
    }

    /// `GET path` on `f`'s host as its viewer → the response.
    pub async fn read(&self, f: &Fixture, path: &str) -> TestResponse {
        self.call(f, &f.viewer, Method::GET, path, None).await
    }

    /// `GET path` as `f`'s viewer → 200 JSON.
    pub async fn json(&self, f: &Fixture, path: &str) -> Value {
        let res = self.read(f, path).await;
        assert_eq!(res.status, StatusCode::OK, "GET {path}: {}", res.text());
        res.json()
    }

    /// `PUT path` as `f`'s editor → 200 / 201 JSON.
    pub async fn write(&self, f: &Fixture, path: &str, body: Value) -> Value {
        let res = self.call(f, &f.editor, Method::PUT, path, Some(body)).await;
        assert!(
            res.status == StatusCode::OK || res.status == StatusCode::CREATED,
            "PUT {path}: {} {}",
            res.status,
            res.text()
        );
        res.json()
    }

    /// A trust route as `f`'s owner.
    pub async fn owner(
        &self,
        f: &Fixture,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> TestResponse {
        self.call(f, &f.owner, method, path, body).await
    }

    /// `f` becomes public (and indexable).
    pub async fn publish(&self, f: &Fixture, indexable: bool) {
        let body = json!({"visibility": "public", "indexable": indexable});
        let res = self.owner(f, Method::PUT, "/api/sharing", Some(body)).await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    }

    /// `p` grants read to `r` and `r` follows it.
    pub async fn trust(&self) {
        let grant = json!({"reader": self.r.space.slug});
        let res = self
            .owner(&self.p, Method::POST, "/api/sharing/grants", Some(grant))
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
        let path = format!("/api/sharing/follows/{}", self.p.space.slug);
        let res = self.owner(&self.r, Method::PUT, &path, None).await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    }

    /// A topic `t` and an active analysis `slug` of it in `f`, with `body`.
    pub async fn analysis(&self, f: &Fixture, slug: &str, body: &str) -> Value {
        self.write(f, "/api/topics/t", json!({"title": "Topic T"}))
            .await;
        self.write(
            f,
            &format!("/api/analyses/{slug}"),
            json!({"title": format!("Analysis {slug}"), "summary": "Sum", "body": body,
                   "relevance": "normal", "impact": "neutral", "confidence": "low",
                   "topics": ["t"]}),
        )
        .await
    }

    /// `GET path` on the base host (no login).
    pub async fn web(&self, path: &str) -> TestResponse {
        req(Method::GET, BASE_HOST, path).send(&self.app).await
    }
}
