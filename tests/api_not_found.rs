mod common;

use axum::http::StatusCode;
use common::{TestDb, get};

#[tokio::test]
async fn unknown_api_paths_are_json_404() {
    let db = TestDb::new().await;
    for uri in [
        "/api",
        "/api/",
        "/api/nope",
        "/api/topics/nvidia/overview",
        "/api/x.js",
    ] {
        let res = get(db.app(), uri).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(res.header("content-type"), "application/json", "{uri}");
        assert_eq!(
            res.json(),
            serde_json::json!({"code": "not_found"}),
            "{uri}"
        );
    }
}
