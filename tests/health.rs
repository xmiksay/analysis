mod common;

use axum::http::StatusCode;
use common::{TestDb, app_without_db, get};

#[tokio::test]
async fn health_is_ok_with_database() {
    let db = TestDb::new().await;
    let res = get(db.app(), "/api/health").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json(), serde_json::json!({"status": "ok"}));
}

#[tokio::test]
async fn health_is_503_when_database_is_down() {
    let res = get(app_without_db().await, "/api/health").await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.json(), serde_json::json!({"code": "unavailable"}));
}

#[tokio::test]
async fn openapi_document_is_served() {
    let res = get(app_without_db().await, "/api/openapi.json").await;
    assert_eq!(res.status, StatusCode::OK);
    let doc = res.json();
    assert_eq!(doc["info"]["title"], "Analysis API");
    assert!(doc["paths"]["/api/health"]["get"].is_object());
    assert!(doc["paths"]["/api/live"]["get"].is_object());
}
