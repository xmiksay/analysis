//! Shared integration-test harness.
//!
//! Each [`TestDb`] owns a throwaway Postgres schema on the server named by
//! `TEST_DATABASE_URL`, runs every migration into it and drops it on teardown,
//! so tests run in parallel without shared state. Without Postgres the tests
//! fail — they never skip.

#![allow(dead_code)]

pub mod logs;
pub mod mail;
pub mod oidc;
pub mod request;
pub mod seed;
pub mod sharing;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use analysis::app::{self, AppState};
use analysis::crypto::SecretKey;
use analysis::mail::Mailer;
use analysis::migration;
use analysis::storage::Storage;
use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use http_body_util::BodyExt;
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement,
};
use tower::ServiceExt;

/// `ANALYSIS__PUBLIC_URL` of the tests: spaces live on `{slug}.analysis.test`.
pub const PUBLIC_URL: &str = "http://analysis.test";
pub const BASE_HOST: &str = "analysis.test";
pub const BASE_ORIGIN: &str = "http://analysis.test";

pub fn space_host(slug: &str) -> String {
    format!("{slug}.{BASE_HOST}")
}

pub fn space_origin(slug: &str) -> String {
    format!("http://{slug}.{BASE_HOST}")
}

/// `build` of `GET /api/context` as this test binary was built: the version, and the commit / date
/// it was given at compile time, else `dev` (worked out here, not by `build_info`).
pub fn expected_build() -> serde_json::Value {
    let given =
        |v: Option<&'static str>| v.map(str::trim).filter(|v| !v.is_empty()).unwrap_or("dev");
    serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "commit": given(option_env!("ANALYSIS_BUILD_COMMIT")),
        "built_at": given(option_env!("ANALYSIS_BUILD_DATE")),
    })
}

/// `ANALYSIS__SECRET_KEY` of the tests.
pub fn key() -> SecretKey {
    SecretKey::new([7; 32])
}

/// The app state of the tests on `public_url`; `mail` replaces SMTP. Private
/// endpoints are allowed: the mock providers listen on 127.0.0.1 over http.
pub fn state(db: DatabaseConnection, public_url: &str, mail: Option<Arc<dyn Mailer>>) -> AppState {
    let url = url::Url::parse(public_url).expect("public url");
    let mut state = AppState::new(db, &url, key(), true).expect("app state");
    state.mail_override = mail;
    state.render = std::sync::Arc::new(analysis::render::Renderer::new(mermaid(
        analysis::render::mermaid::Limits::default(),
    )));
    state
}

/// Mermaid renders through the app binary (`render-mermaid`), as in production:
/// a test binary is not one.
pub fn mermaid(limits: analysis::render::mermaid::Limits) -> analysis::render::mermaid::Mermaid {
    analysis::render::mermaid::Mermaid::new(env!("CARGO_BIN_EXE_analysis").into(), limits)
}

/// How long a test's document waits for an extraction slot: long enough for
/// the binary's other extractions under load, bounded so a stuck one still
/// fails the test.
const EXTRACT_SLOT_WAIT: std::time::Duration = std::time::Duration::from_secs(300);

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

/// `test_<pid>_<nanos>_<n>` schemas created more than an hour ago: left by a
/// killed run (Ctrl-C, timeout) whose `Drop` never ran. Once per process.
async fn drop_stale_schemas(admin: &DatabaseConnection) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let stale = admin
        .query_all(Statement::from_string(
            DbBackend::Postgres,
            "SELECT nspname FROM pg_namespace WHERE nspname ~ '^test_[0-9]+_[0-9]+_[0-9]+$' \
             AND split_part(nspname, '_', 3)::numeric \
                 < (extract(epoch FROM now()) - 3600) * 1e9",
        ))
        .await
        .unwrap_or_default();
    for row in stale {
        let Ok(schema) = row.try_get_by_index::<String>(0) else {
            continue;
        };
        // One statement each: a single transaction would run out of lock slots.
        if let Err(e) = admin.execute_unprepared(&drop_schema_sql(&schema)).await {
            eprintln!("stale test schema {schema} not dropped: {e}");
        }
    }
}

/// Drops `schema` (one of ours, so safe to quote verbatim). Its pooled
/// connections are terminated first: a current-thread test blocks its runtime
/// in `Drop`, so the task returning a connection after a rolled-back
/// transaction never runs, and that session would keep its table locks.
fn drop_schema_sql(schema: &str) -> String {
    format!(
        "SELECT pg_terminate_backend(l.pid) FROM pg_locks l \
         JOIN pg_class c ON c.oid = l.relation JOIN pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = '{schema}' AND l.pid <> pg_backend_pid(); \
         SET lock_timeout = '10s'; DROP SCHEMA IF EXISTS \"{schema}\" CASCADE"
    )
}

pub struct TestDb {
    pub conn: DatabaseConnection,
    pub schema: String,
    base_url: String,
}

impl TestDb {
    /// Rolls back the migration `name` and every one after it; how many. By
    /// name, not by count: a new migration leaves the other tests' targets alone.
    pub async fn roll_back_through(&self, name: &str) -> usize {
        use analysis::migration::{Migrator, MigratorTrait};
        let all = Migrator::migrations();
        let at = all
            .iter()
            .position(|m| m.name() == name)
            .unwrap_or_else(|| panic!("no migration {name}"));
        let n = all.len() - at;
        Migrator::down(
            &self.conn,
            Some(u32::try_from(n).expect("a few migrations")),
        )
        .await
        .unwrap_or_else(|e| panic!("roll back through {name}: {e}"));
        n
    }

    /// A fresh schema with every migration applied.
    pub async fn new() -> Self {
        let db = Self::empty().await;
        migration::up_locked(db.connect_options())
            .await
            .expect("apply migrations");
        db
    }

    /// A fresh schema without any migration applied.
    pub async fn empty() -> Self {
        // The extraction slots are process-wide, so all tests of a binary
        // share them: under load the parallel tests' PDFs hold both longer
        // than the production wait and an unrelated upload got `503 busy`.
        // Tests queue for a slot instead (the limit itself: a unit test of
        // `attachments::extract`).
        analysis::attachments::extract::set_slot_wait(EXTRACT_SLOT_WAIT);
        // PDFs are extracted by the app binary (`extract-pdf`), as in production.
        analysis::attachments::pdf::process::set_program(env!("CARGO_BIN_EXE_analysis").into());
        let base_url = test_database_url();
        let schema = unique_schema();

        let admin = Database::connect(&base_url)
            .await
            .expect("connect to TEST_DATABASE_URL (is the local Postgres running?)");
        drop_stale_schemas(&admin).await;
        admin
            .execute_unprepared(&format!("CREATE SCHEMA \"{schema}\""))
            .await
            .expect("create test schema");
        admin.close().await.expect("close admin connection");

        let conn = Database::connect(Self::options(&base_url, &schema))
            .await
            .expect("connect to the test schema");

        Self {
            conn,
            schema,
            base_url,
        }
    }

    /// Connect options of this test's schema (as the server's pool would use).
    pub fn connect_options(&self) -> ConnectOptions {
        Self::options(&self.base_url, &self.schema)
    }

    fn options(base_url: &str, schema: &str) -> ConnectOptions {
        let mut opts = ConnectOptions::new(base_url.to_string());
        opts.set_schema_search_path(schema.to_string())
            .max_connections(5)
            .sqlx_logging(false);
        opts
    }

    /// The full router (each space logs in through its own provider, see `seed`).
    pub fn app(&self) -> Router {
        app::router(state(self.conn.clone(), PUBLIC_URL, None))
    }

    /// The full router as configured in production: private endpoints refused, real SMTP.
    pub fn app_strict(&self) -> Router {
        let mut s = state(self.conn.clone(), PUBLIC_URL, None);
        s.allow_private_endpoints = false;
        s.fetcher = analysis::ingest::Fetcher::new(false).expect("fetcher");
        app::router(s)
    }

    /// The full router on `public_url` (e.g. https).
    pub fn app_on(&self, public_url: &str) -> Router {
        app::router(state(self.conn.clone(), public_url, None))
    }

    /// The full router; spaces with SMTP settings deliver to `mail` instead.
    pub fn app_with_mail(&self, mail: Arc<dyn Mailer>) -> Router {
        app::router(state(self.conn.clone(), PUBLIC_URL, Some(mail)))
    }

    /// The full router with a blob storage (PDF copies under Cargo's `target/tmp`).
    pub fn app_with_storage(&self, storage: Storage) -> Router {
        self.app_with_storage_in(storage, temp_dir())
    }

    /// The full router with a blob storage and PDF copies in `temp_dir`.
    pub fn app_with_storage_in(&self, storage: Storage, temp_dir: PathBuf) -> Router {
        let mut s = state(self.conn.clone(), PUBLIC_URL, None);
        s.storage = Some(storage);
        s.temp_dir = temp_dir;
        app::router(s)
    }
}

/// Cargo's `target/tmp`: the extraction's temporary copies in tests (never
/// the system `/tmp`).
pub fn temp_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
}

/// A directory of its own under Cargo's `target/tmp` (never the system
/// `/tmp`), removed on drop.
pub struct Scratch(pub PathBuf);

impl Scratch {
    pub fn new(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "{name}-{}",
            unique_schema().trim_start_matches("test_")
        ));
        std::fs::create_dir_all(&dir).expect("create a scratch directory");
        Self(dir)
    }

    /// An `fs` blob storage in this directory.
    pub fn storage(&self) -> Storage {
        Storage::local(&self.0).expect("fs storage")
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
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
                let dropped = match Database::connect(&url).await {
                    Ok(conn) => conn
                        .execute_unprepared(&drop_schema_sql(&schema))
                        .await
                        .map(drop),
                    Err(e) => Err(e),
                };
                // Drop cannot fail the test; a leftover schema must at least be visible.
                if let Err(e) = dropped {
                    eprintln!("test schema {schema} not dropped: {e}");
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

/// The full router on a lazy pool to a closed port: for tests that never touch
/// the database (no schema, no Postgres needed). A query fails within 1 s.
pub async fn app_without_db() -> Router {
    let mut opts = ConnectOptions::new("postgres://analysis:analysis@127.0.0.1:1/analysis");
    opts.connect_lazy(true)
        .acquire_timeout(Duration::from_secs(1))
        .connect_timeout(Duration::from_secs(1));
    let db = Database::connect(opts).await.expect("lazy pool");
    app::router(state(db, PUBLIC_URL, None))
}

pub async fn get(app: Router, uri: &str) -> TestResponse {
    send(app, Method::GET, uri).await
}

pub async fn send(app: Router, method: Method, uri: &str) -> TestResponse {
    let req = Request::builder()
        .method(method)
        .uri(uri)
        .body(Body::empty())
        .expect("request");
    respond(app, req).await
}

pub async fn respond(app: Router, req: Request<Body>) -> TestResponse {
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
