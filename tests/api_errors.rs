//! `/api/*` answers JSON only, also for unknown paths and wrong methods.

mod common;

use axum::http::{Method, StatusCode};
use common::{app_without_db, get, send};

#[tokio::test]
async fn unknown_api_paths_are_json_404() {
    for uri in [
        "/api",
        "/api/",
        "/api/nope",
        "/api/topics/nvidia/overview",
        "/api/x.js",
    ] {
        let res = get(app_without_db().await, uri).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{uri}");
        assert_eq!(res.header("content-type"), "application/json", "{uri}");
        assert_eq!(
            res.json(),
            serde_json::json!({"code": "not_found"}),
            "{uri}"
        );
    }
}

#[tokio::test]
async fn wrong_method_on_api_route_is_json_405() {
    for (method, uri) in [
        (Method::POST, "/api/health"),
        (Method::DELETE, "/api/live"),
        (Method::PUT, "/api/openapi.json"),
    ] {
        let res = send(app_without_db().await, method.clone(), uri).await;
        assert_eq!(res.status, StatusCode::METHOD_NOT_ALLOWED, "{method} {uri}");
        assert_eq!(res.header("content-type"), "application/json");
        assert_eq!(res.header("allow"), "GET,HEAD", "{method} {uri}");
        assert_eq!(
            res.json(),
            serde_json::json!({"code": "method_not_allowed"})
        );
    }
}

#[tokio::test]
async fn liveness_does_not_need_the_database() {
    let res = get(app_without_db().await, "/api/live").await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json(), serde_json::json!({"status": "ok"}));
}
