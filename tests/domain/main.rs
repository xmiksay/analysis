//! Phase 3 — the domain (tags, topics, source relevance, news, analyses,
//! overview pages, reviews, skills, staleness, search; phase 14 digests), as
//! one test binary.

#[path = "../common/mod.rs"]
mod common;

mod access;
mod analyses;
mod caps;
mod controls;
mod deadlocks;
mod digest_links;
mod digests;
mod links;
mod links_keys;
mod merge;
mod news;
mod page_restore;
mod pages;
mod races;
mod render;
mod row_locks;
mod search;
mod series;
mod series_charts;
mod series_links;
mod series_markets;
mod series_ohlcv;
mod series_reads;
mod series_snapshot;
mod series_stream;
mod series_stub;
mod series_sync;
mod skill_versions;
mod skills;
mod sources;
mod tag_filters;
mod tags;
mod topics;

use axum::Router;
use axum::http::{Method, StatusCode};
use common::request::req;
use common::seed::Fixture;
use common::{TestDb, TestResponse};
use serde_json::{Value, json};

/// A test schema, the router and one space with a member per role.
pub struct Ctx {
    pub db: TestDb,
    pub app: Router,
    pub f: Fixture,
}

impl Ctx {
    pub async fn new(slug: &str) -> Self {
        let db = TestDb::new().await;
        let app = db.app();
        let f = Fixture::new(&db.conn, slug).await;
        Self { db, app, f }
    }

    /// A request as the space's editor.
    pub async fn call(&self, method: Method, path: &str, body: Option<Value>) -> TestResponse {
        let mut r = req(method, &self.f.host(), path).session(&self.f.editor.session);
        if let Some(b) = body {
            r = r.json(b);
        }
        r.send(&self.app).await
    }

    pub async fn get(&self, path: &str) -> TestResponse {
        self.call(Method::GET, path, None).await
    }

    pub async fn put(&self, path: &str, body: Value) -> TestResponse {
        self.call(Method::PUT, path, Some(body)).await
    }

    pub async fn delete(&self, path: &str) -> TestResponse {
        self.call(Method::DELETE, path, None).await
    }

    /// `GET path` → 200 JSON.
    pub async fn json(&self, path: &str) -> Value {
        let res = self.get(path).await;
        assert_eq!(res.status, StatusCode::OK, "GET {path}: {}", res.text());
        res.json()
    }

    /// `PUT path` → 200 or 201 JSON.
    pub async fn ok(&self, path: &str, body: Value) -> Value {
        let res = self.put(path, body).await;
        assert!(
            res.status == StatusCode::OK || res.status == StatusCode::CREATED,
            "PUT {path}: {} {}",
            res.status,
            res.text()
        );
        res.json()
    }

    /// Creates or replaces topic `slug` under `parent`.
    pub async fn topic(&self, slug: &str, parent: Option<&str>) -> Value {
        self.ok(
            &format!("/api/topics/{slug}"),
            json!({"title": slug.to_uppercase(), "parent": parent}),
        )
        .await
    }

    /// Creates or replaces analysis `slug` (an active, normal one) with `extra` fields merged in.
    pub async fn analysis(&self, slug: &str, topics: &[&str], extra: Value) -> Value {
        let mut body = json!({
            "title": format!("Analysis {slug}"),
            "body": "Body text.",
            "relevance": "normal",
            "impact": "neutral",
            "confidence": "medium",
            "topics": topics,
        });
        if let (Some(b), Some(e)) = (body.as_object_mut(), extra.as_object()) {
            b.extend(e.clone());
        }
        self.ok(&format!("/api/analyses/{slug}"), body).await
    }

    /// Creates or replaces tag `slug` (named after it).
    pub async fn tag(&self, slug: &str) -> Value {
        self.ok(
            &format!("/api/tags/{slug}"),
            json!({"name": slug.to_uppercase()}),
        )
        .await
    }

    /// Another space `space` with a topic `slug` (for isolation checks).
    pub async fn foreign_topic(&self, space: &str, slug: &str) {
        self.foreign_put(
            space,
            &format!("/api/topics/{slug}"),
            json!({"title": "Foreign"}),
        )
        .await;
    }

    /// Another space `space` where `PUT path` creates something.
    pub async fn foreign_put(&self, space: &str, path: &str, body: Value) {
        let other = Fixture::new(&self.db.conn, space).await;
        let res = req(Method::PUT, &other.host(), path)
            .session(&other.editor.session)
            .json(body)
            .send(&self.app)
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    }

    /// Inserts a news item of `url`; returns its id.
    pub async fn news(&self, url: &str, title: &str) -> String {
        let v = self
            .ok("/api/news", json!({"url": url, "title": title}))
            .await;
        v["id"].as_str().expect("news id").to_string()
    }
}

/// The `fields` reason of a 422.
pub fn field(res: &TestResponse, name: &str) -> String {
    assert_eq!(
        res.status,
        StatusCode::UNPROCESSABLE_ENTITY,
        "{}",
        res.text()
    );
    res.json()["fields"][name]
        .as_str()
        .unwrap_or_else(|| panic!("no field {name}: {}", res.text()))
        .to_string()
}

/// The `code` of an error response with `status`.
pub fn code(res: &TestResponse, status: StatusCode) -> String {
    assert_eq!(res.status, status, "{}", res.text());
    res.json()["code"].as_str().unwrap_or_default().to_string()
}

/// The slugs of a record's tag objects (`v["tags"]`).
pub fn tag_slugs(v: &Value) -> Vec<String> {
    v["tags"]
        .as_array()
        .unwrap_or_else(|| panic!("no tags: {v}"))
        .iter()
        .map(|t| t["slug"].as_str().unwrap_or_default().to_string())
        .collect()
}

/// The values of `key` of `v["items"]`.
pub fn keys(v: &Value, key: &str) -> Vec<String> {
    v["items"]
        .as_array()
        .expect("items")
        .iter()
        .map(|i| i[key].as_str().unwrap_or_default().to_string())
        .collect()
}
