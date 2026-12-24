//! An in-process stand-in for the connector providers on 127.0.0.1 (every
//! provider's base URL points at it): ČNB serves the recorded files, FRED
//! wants the key `fred-key`, Tiingo answers `429`; requests are counted.

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use axum::Router;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use serde::Deserialize;

const REPO: &str = include_str!("../fixtures/connectors/cnb_repo.txt");
const FX: &str = include_str!("../fixtures/connectors/cnb_fx_2026.txt");
const FRED: &str = include_str!("../fixtures/connectors/fred_dgs10.json");

#[derive(Default)]
pub struct Hits {
    pub cnb: AtomicU32,
    pub fred: AtomicU32,
    pub tiingo: AtomicU32,
}

pub struct Stub {
    /// `http://127.0.0.1:{port}`.
    pub base: String,
    pub hits: Arc<Hits>,
}

impl Stub {
    pub async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind");
        let port = listener.local_addr().expect("addr").port();
        let hits = Arc::new(Hits::default());
        let app = Router::new()
            .route(
                "/cs/casto-kladene-dotazy/.galleries/vyvoj_repo_historie.txt",
                get(repo),
            )
            .route(
                "/cs/financni-trhy/devizovy-trh/kurzy-devizoveho-trhu/kurzy-devizoveho-trhu/rok.txt",
                get(fx),
            )
            .route("/fred/series/observations", get(fred))
            .route("/tiingo/daily/{symbol}/prices", get(tiingo))
            .with_state(hits.clone());
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self {
            base: format!("http://127.0.0.1:{port}"),
            hits,
        }
    }

    pub fn count(n: &AtomicU32) -> u32 {
        n.load(Ordering::Relaxed)
    }
}

async fn repo(State(h): State<Arc<Hits>>) -> &'static str {
    h.cnb.fetch_add(1, Ordering::Relaxed);
    REPO
}

async fn fx(State(h): State<Arc<Hits>>) -> &'static str {
    h.cnb.fetch_add(1, Ordering::Relaxed);
    FX
}

#[derive(Deserialize)]
struct FredQuery {
    api_key: Option<String>,
}

async fn fred(State(h): State<Arc<Hits>>, Query(q): Query<FredQuery>) -> Response {
    h.fred.fetch_add(1, Ordering::Relaxed);
    if q.api_key.as_deref() != Some("fred-key") {
        return (StatusCode::BAD_REQUEST, "{\"error_code\":400}").into_response();
    }
    FRED.into_response()
}

async fn tiingo(State(h): State<Arc<Hits>>) -> Response {
    h.tiingo.fetch_add(1, Ordering::Relaxed);
    (StatusCode::TOO_MANY_REQUESTS, "slow down").into_response()
}
