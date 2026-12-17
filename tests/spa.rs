//! Needs a built SPA (`make frontend-build`; `make test-integration` builds it first).

mod common;

use std::path::Path;

use axum::http::StatusCode;
use common::{TestDb, get};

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
    let db = TestDb::new().await;
    for uri in ["/", "/topics/nvidia", "/spaces?x=1"] {
        let res = get(db.app(), uri).await;
        assert_eq!(res.status, StatusCode::OK, "{uri}");
        assert!(res.header("content-type").starts_with("text/html"), "{uri}");
        assert_eq!(res.header("cache-control"), "no-cache", "{uri}");
        assert!(res.text().contains("<div id=\"app\">"), "{uri}");
    }
}

#[tokio::test]
async fn hashed_assets_are_cached_forever() {
    require_built_spa();
    let db = TestDb::new().await;
    let res = get(db.app(), &format!("/{}", some_asset())).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        res.header("cache-control"),
        "public, max-age=31536000, immutable"
    );
}

#[tokio::test]
async fn missing_files_are_404_not_index_html() {
    require_built_spa();
    let db = TestDb::new().await;
    let res = get(db.app(), "/assets/missing-0000.js").await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}
