//! Phase 4 — ingest (feeds, poller, article fetcher) against an in-process
//! HTTP server on 127.0.0.1 (private endpoints allowed, as in development).
//! The workers never run here: tests poll through `POST /api/feeds/{id}/poll`
//! and fetch articles through the worker's service functions.

#[path = "../common/mod.rs"]
mod common;

mod article_links;
mod articles;
mod attachments;
mod attachments_api;
mod attachments_legacy;
mod attachments_limits;
mod attachments_pdf;
mod blob_gc;
mod claims;
mod content;
mod controls;
mod feeds;
mod ignored;
mod media;
mod media_limits;
mod media_pages;
mod media_store;
mod pages;
mod pdf_articles;
mod pdf_child;
mod pdf_pages;
mod poll;
mod server;
mod site_pages;
mod sites;
mod sites_api;

use analysis::ingest::{Fetcher, articles as worker};
use analysis::storage::Storage;
use axum::Router;
use axum::http::{Method, StatusCode};
use common::request::req;
use common::seed::Fixture;
use common::{Scratch, TestDb, TestResponse};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};
use server::Server;

/// A test schema, the router, one space with a member per role and a feed server.
pub struct Ctx {
    pub db: TestDb,
    pub app: Router,
    pub f: Fixture,
    pub srv: Server,
    pub fetcher: Fetcher,
    /// An `fs` blob storage of this test (not in `app`: see [`Ctx::app_stored`]).
    pub storage: Storage,
    pub scratch: Scratch,
}

impl Ctx {
    pub async fn new(slug: &str) -> Self {
        let db = TestDb::new().await;
        let app = db.app();
        let f = Fixture::new(&db.conn, slug).await;
        let scratch = Scratch::new(slug);
        Self {
            db,
            app,
            f,
            srv: Server::start().await,
            fetcher: Fetcher::new(true).expect("fetcher"),
            storage: scratch.storage(),
            scratch,
        }
    }

    /// The router with this test's blob storage.
    pub fn app_stored(&self) -> Router {
        self.db.app_with_storage(self.storage.clone())
    }

    /// A request as the space's editor.
    pub async fn call(&self, method: Method, path: &str, body: Option<Value>) -> TestResponse {
        let mut r = req(method, &self.f.host(), path).session(&self.f.editor.session);
        if let Some(b) = body {
            r = r.json(b);
        }
        r.send(&self.app).await
    }

    /// `GET path` → 200 JSON.
    pub async fn json(&self, path: &str) -> Value {
        let res = self.call(Method::GET, path, None).await;
        assert_eq!(res.status, StatusCode::OK, "GET {path}: {}", res.text());
        res.json()
    }

    /// Creates the feed of this server's `path`; returns its id.
    pub async fn feed(&self, path: &str) -> String {
        let res = self
            .call(
                Method::PUT,
                "/api/feeds",
                Some(json!({"url": self.srv.url(path)})),
            )
            .await;
        assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
        res.json()["id"].as_str().expect("feed id").to_string()
    }

    /// `POST /api/feeds/{id}/poll` → the poll result.
    pub async fn poll(&self, id: &str) -> Value {
        let res = self
            .call(Method::POST, &format!("/api/feeds/{id}/poll"), None)
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text());
        res.json()
    }

    /// The feed as listed.
    pub async fn feed_view(&self, id: &str) -> Value {
        let list = self.json("/api/feeds").await;
        list["items"]
            .as_array()
            .expect("items")
            .iter()
            .find(|f| f["id"] == id)
            .cloned()
            .unwrap_or_else(|| panic!("feed {id} not listed: {list}"))
    }

    /// Every news item of the space (no filter), newest first.
    pub async fn news(&self) -> Vec<Value> {
        let list = self.json("/api/news?limit=200").await;
        list["items"].as_array().expect("items").clone()
    }

    /// The news item whose title is `title`, in full.
    pub async fn news_titled(&self, title: &str) -> Value {
        let item = self
            .news()
            .await
            .into_iter()
            .find(|n| n["title"] == title)
            .unwrap_or_else(|| panic!("no news {title}"));
        let id = item["id"].as_str().expect("id");
        self.json(&format!("/api/news/{id}")).await
    }

    /// Ends every lease of the schema (a crashed worker's, once it ran out).
    pub async fn expire_leases(&self) {
        for sql in [
            "UPDATE feeds SET poll_lease_until = now() - interval '1 second' \
             WHERE poll_lease_until IS NOT NULL",
            "UPDATE news SET article_lease_until = now() - interval '1 second' \
             WHERE article_lease_until IS NOT NULL",
        ] {
            self.db
                .conn
                .execute_unprepared(sql)
                .await
                .expect("expire leases");
        }
    }

    /// Runs the article worker (without a blob storage) until nothing is
    /// pending; the number fetched.
    pub async fn fetch_articles(&self) -> usize {
        self.fetch_articles_with(None).await
    }

    /// [`Self::fetch_articles`] with this test's blob storage (PDF articles).
    pub async fn fetch_articles_stored(&self) -> usize {
        self.fetch_articles_with(Some(&self.storage)).await
    }

    async fn fetch_articles_with(&self, storage: Option<&Storage>) -> usize {
        let mut total = 0;
        loop {
            let store = storage.map(|s| (s, self.scratch.0.as_path()));
            let n = worker::fetch_due(&self.db.conn, &self.fetcher, store)
                .await
                .expect("fetch round");
            if n == 0 {
                return total;
            }
            total += n;
        }
    }
}
