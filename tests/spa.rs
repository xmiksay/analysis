//! Needs a built SPA (`make frontend-build`; `make test-integration` builds it first).

mod common;

use std::path::Path;

use axum::http::{Method, StatusCode};
use common::{app_without_db, get, send};

const DIST: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/frontend/dist");

fn require_built_spa() {
    assert!(
        Path::new(DIST).join("index.html").is_file(),
        "frontend/dist/index.html missing: run `make frontend-build` first"
    );
}

/// One content-hashed bundle file from `frontend/dist/assets`.
fn some_asset() -> String {
    let entry = std::fs::read_dir(Path::new(DIST).join("assets"))
        .expect("frontend/dist/assets")
        .filter_map(Result::ok)
        .find(|e| e.path().is_file())
        .expect("at least one bundle file");
    format!("assets/{}", entry.file_name().to_string_lossy())
}

#[tokio::test]
async fn client_routes_fall_back_to_index_html() {
    require_built_spa();
    // Dotted last segments are routes too: slugs and source domains.
    for uri in [
        "/",
        "/topics/nvidia",
        "/spaces?x=1",
        "/topics/node.js",
        "/sources/reuters.com",
    ] {
        let res = get(app_without_db().await, uri).await;
        assert_eq!(res.status, StatusCode::OK, "{uri}");
        assert!(res.header("content-type").starts_with("text/html"), "{uri}");
        assert_eq!(res.header("cache-control"), "no-cache", "{uri}");
        assert!(res.text().contains("<div id=\"app\">"), "{uri}");
    }
}

#[tokio::test]
async fn hashed_assets_are_cached_forever() {
    require_built_spa();
    let res = get(app_without_db().await, &format!("/{}", some_asset())).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
}

/// The installable app's files (phase 14 E): the service worker revalidates (a
/// browser would keep an old one up to 24 h otherwise) under the default CSP,
/// whose `script-src 'self'` admits it as a worker; the manifest's icons exist.
#[tokio::test]
async fn the_app_install_files_are_served() {
    require_built_spa();
    for (uri, mime) in [
        ("/sw.js", "text/javascript"),
        ("/offline.html", "text/html"),
        ("/icons/icon-192.png", "image/png"),
        ("/icons/icon-512.png", "image/png"),
        ("/icons/maskable-512.png", "image/png"),
        ("/icons/apple-touch-icon.png", "image/png"),
    ] {
        let res = get(app_without_db().await, uri).await;
        assert_eq!(res.status, StatusCode::OK, "{uri}");
        assert_eq!(res.header("content-type"), mime, "{uri}");
        assert_eq!(res.header("cache-control"), "no-cache", "{uri}");
        assert_eq!(
            res.header("content-security-policy"),
            analysis::app::CSP,
            "{uri}"
        );
    }
    let sw = get(app_without_db().await, "/sw.js").await;
    assert!(sw.text().contains("addEventListener(\"fetch\""));
}

#[tokio::test]
async fn missing_files_are_404_not_index_html() {
    require_built_spa();
    let res = get(app_without_db().await, "/assets/missing-0000.js").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn head_is_served_like_get() {
    require_built_spa();
    let res = send(app_without_db().await, Method::HEAD, "/topics/nvidia").await;
    assert_eq!(res.status, StatusCode::OK);
    assert!(res.header("content-type").starts_with("text/html"));
}

#[tokio::test]
async fn other_methods_outside_api_are_405() {
    for method in [Method::POST, Method::PUT, Method::DELETE] {
        let res = send(app_without_db().await, method.clone(), "/topics/nvidia").await;
        assert_eq!(res.status, StatusCode::METHOD_NOT_ALLOWED, "{method}");
        assert_eq!(res.header("allow"), "GET,HEAD", "{method}");
        assert_eq!(
            res.json(),
            serde_json::json!({"code": "method_not_allowed"})
        );
    }
}

/// Anti-framing and sniffing headers on every kind of response: the SPA, an API
/// JSON answer and an API error.
#[tokio::test]
async fn every_response_carries_hardening_headers() {
    require_built_spa();
    for uri in ["/", "/api/live", "/api/nope"] {
        let res = get(app_without_db().await, uri).await;
        for (name, value) in [
            ("x-frame-options", "DENY"),
            ("content-security-policy", analysis::app::CSP),
            ("x-content-type-options", "nosniff"),
            ("referrer-policy", "same-origin"),
        ] {
            assert_eq!(res.header(name), value, "{name} on {uri}");
        }
    }
}
