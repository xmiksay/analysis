//! Shared integration-test harness.
//!
//! Each [`TestDb`] owns a throwaway Postgres schema on the server named by
//! `TEST_DATABASE_URL`, runs every migration into it and drops it on teardown,
//! so tests run in parallel without shared state. Without Postgres the tests
//! fail — they never skip.

#![allow(dead_code)]

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use analysis::app::{self, AppState};
use analysis::migration::{Migrator, MigratorTrait};
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection};
use tower::ServiceExt;

pub fn test_database_url() -> String {
    std::env::var("TEST_DATABASE_URL").expect(
        "TEST_DATABASE_URL must be set for the integration tests \
         (local Postgres, see .env.example; `make test-integration` sets it)",
    )
}

fn unique_schema() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    format!(
        "test_{}_{nanos}_{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

pub struct TestDb {
    pub conn: DatabaseConnection,
    pub schema: String,
    base_url: String,
}

impl TestDb {
    /// A fresh schema with every migration applied.
    pub async fn new() -> Self {
        let base_url = test_database_url();
        let schema = unique_schema();

        let admin = Database::connect(&base_url)
            .await
            .expect("connect to TEST_DATABASE_URL (is the local Postgres running?)");
        admin
            .execute_unprepared(&format!("CREATE SCHEMA \"{schema}\""))
            .await
            .expect("create test schema");
        admin.close().await.expect("close admin connection");

        let mut opts = ConnectOptions::new(base_url.clone());
        opts.set_schema_search_path(schema.clone())
            .max_connections(5)
            .sqlx_logging(false);
        let conn = Database::connect(opts)
            .await
            .expect("connect to the test schema");
        Migrator::up(&conn, None).await.expect("apply migrations");

        Self {
            conn,
            schema,
            base_url,
        }
    }

    pub fn app(&self) -> Router {
        app::router(AppState {
            db: self.conn.clone(),
        })
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        // A dedicated thread + runtime: Drop cannot await, and blocking the
        // test's own runtime would deadlock a current-thread flavor.
        let url = self.base_url.clone();
        let schema = self.schema.clone();
        let _ = std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async move {
                if let Ok(conn) = Database::connect(&url).await {
                    let _ = conn
                        .execute_unprepared(&format!(
                            "SET lock_timeout = '10s'; DROP SCHEMA IF EXISTS \"{schema}\" CASCADE"
                        ))
                        .await;
                }
            });
        })
        .join();
    }
}

pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl TestResponse {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "response is not JSON ({e}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
    }
}

pub async fn get(app: Router, uri: &str) -> TestResponse {
    let req = Request::get(uri).body(Body::empty()).expect("request");
    let res = app.oneshot(req).await.expect("infallible router");
    let status = res.status();
    let headers = res.headers().clone();
    let body = res
        .into_body()
        .collect()
        .await
        .expect("read body")
        .to_bytes()
        .to_vec();
    TestResponse {
        status,
        headers,
        body,
    }
}
