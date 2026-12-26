//! Phase 9 — shares and exports: snapshots (links as text, frozen images),
//! the REST routes, the public pages on the base host and the PDFs through
//! a stub mdcast-server (`stub.rs`, 127.0.0.1: no real network).

#[path = "../common/mod.rs"]
mod common;

mod api;
mod blocks;
mod limits;
mod pdf;
mod public;
mod stub;

use analysis::config::{MdcastConfig, Secret};
use analysis::mdcast::Renderer;
use analysis::render::mermaid::Mermaid;
use axum::http::{Method, StatusCode};
use common::request::req;
use common::scratch::Scratch;
use common::seed::Fixture;
use common::{BASE_HOST, PUBLIC_URL, TestDb, TestResponse};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};
use stub::Stub;

/// The core [`common::ctx::Ctx`] (a schema, a space, the router) with a
/// storage and the stub, the router with both.
pub struct Ctx {
    pub core: common::ctx::Ctx,
    pub stub: Stub,
    pub scratch: Scratch,
}

pub fn renderer(stub: &Stub) -> Renderer {
    Renderer::new(&MdcastConfig {
        url: url::Url::parse(&stub.url("")).expect("url"),
        token: Some(Secret::new(stub::TOKEN)),
        concurrency: 2,
    })
    .expect("renderer")
}

impl std::ops::Deref for Ctx {
    type Target = common::ctx::Ctx;

    fn deref(&self) -> &Self::Target {
        &self.core
    }
}

impl Ctx {
    pub async fn new(slug: &str) -> Self {
        Self::with_mermaid(slug, None).await
    }

    /// `mermaid`: in place of the app binary's renderer.
    pub async fn with_mermaid(slug: &str, mermaid: Option<Mermaid>) -> Self {
        let db = TestDb::new().await;
        let f = Fixture::new(&db.conn, slug).await;
        let stub = Stub::start().await;
        let scratch = Scratch::new(slug);
        let mut state = common::state(db.conn.clone(), PUBLIC_URL, None);
        state.storage = Some(scratch.storage());
        state.pdf = Some(renderer(&stub));
        if let Some(m) = mermaid {
            state.render = std::sync::Arc::new(analysis::render::Renderer::new(m));
        }
        let app = analysis::app::router(state);
        Self {
            core: common::ctx::Ctx { db, app, f },
            stub,
            scratch,
        }
    }

    /// A request as the space's viewer (shares need no more); in place of the
    /// core's editor `call`.
    pub async fn call(&self, method: Method, path: &str, body: Option<Value>) -> TestResponse {
        common::ctx::call(&self.app, &self.f, &self.f.viewer, method, path, body).await
    }

    /// A content write as the space's editor → 200 / 201 JSON.
    pub async fn write(&self, method: Method, path: &str, body: Value) -> Value {
        let res = self.core.call(method, path, Some(body)).await;
        assert!(res.status.is_success(), "{path}: {}", res.text());
        res.json()
    }

    /// `GET path` on the base host, without credentials.
    pub async fn public(&self, path: &str) -> TestResponse {
        req(Method::GET, BASE_HOST, path).send(&self.app).await
    }

    /// Analysis `slug` with `body` (+ the required fields).
    pub async fn analysis(&self, slug: &str, body: &str) -> Value {
        self.write(Method::PUT, "/api/topics/t", json!({"title": "Topic T"}))
            .await;
        let input = json!({
            "topics": ["t"],
            "title": format!("Analysis {slug}"),
            "summary": "Summary.",
            "body": body,
            "relevance": "normal",
            "impact": "neutral",
            "confidence": "medium",
        });
        self.write(Method::PUT, &format!("/api/analyses/{slug}"), input)
            .await
    }

    /// Creates a share → 201 `{share, warnings}`.
    pub async fn share(&self, kind: &str, key: &str) -> Value {
        let res = self
            .call(
                Method::POST,
                "/api/shares",
                Some(json!({"kind": kind, "key": key})),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
        res.json()
    }

    pub async fn sql(&self, sql: &str) {
        self.db.conn.execute_unprepared(sql).await.expect(sql);
    }
}

/// The `/s/{token}` path of a created share.
pub fn page_path(created: &Value) -> String {
    format!("/s/{}", created["share"]["token"].as_str().expect("token"))
}
