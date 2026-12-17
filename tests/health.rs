mod common;

use std::time::Duration;

use analysis::app::{self, AppState};
use axum::http::StatusCode;
use common::{TestDb, get};
use sea_orm::{ConnectOptions, Database};

#[tokio::test]
async fn health_is_ok_with_database() {
    let db = TestDb::new().await;
    let res = get(db.app(), "/api/health").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json(), serde_json::json!({"status": "ok"}));
}

#[tokio::test]
async fn health_is_503_when_database_is_down() {
    // Nothing listens on port 1; the lazy pool only fails once pinged.
    let mut opts = ConnectOptions::new("postgres://analysis:analysis@127.0.0.1:1/analysis");
    opts.connect_lazy(true)
        .acquire_timeout(Duration::from_secs(1))
        .connect_timeout(Duration::from_secs(1));
    let conn = Database::connect(opts).await.expect("lazy pool");
    let res = get(app::router(AppState { db: conn }), "/api/health").await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.json(), serde_json::json!({"code": "unavailable"}));
}

#[tokio::test]
async fn openapi_document_is_served() {
    let db = TestDb::new().await;
    let res = get(db.app(), "/api/openapi.json").await;
    assert_eq!(res.status, StatusCode::OK);
    let doc = res.json();
    assert_eq!(doc["info"]["title"], "Analysis API");
    assert!(doc["paths"]["/api/health"]["get"].is_object());
}
