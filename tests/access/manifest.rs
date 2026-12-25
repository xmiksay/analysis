//! The web app manifest (phase 14 E): members get the space's name and the
//! install fields; nobody else learns the name.

use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::common::request::req;
use crate::common::seed::Fixture;
use crate::common::{BASE_HOST, TestDb};

const URI: &str = "/api/space/manifest";

#[tokio::test]
async fn a_member_gets_the_manifest_of_the_space() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let res = req(Method::GET, &f.host(), URI)
        .session(&f.viewer.session)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.header("content-type"), "application/manifest+json");
    assert_eq!(res.header("cache-control"), "private, no-cache");
    let icon = |src: &str, sizes: &str, purpose: &str| json!({"src": src, "sizes": sizes, "type": "image/png", "purpose": purpose});
    assert_eq!(
        res.json(),
        json!({
            "id": "/",
            "name": "Space acme",
            "short_name": "Space acme",
            "start_url": "/today",
            "scope": "/",
            "display": "standalone",
            "background_color": "#f8fafc",
            "theme_color": "#f8fafc",
            "icons": [
                icon("/icons/icon-192.png", "192x192", "any"),
                icon("/icons/icon-512.png", "512x512", "any"),
                icon("/icons/maskable-512.png", "512x512", "maskable"),
            ],
        })
    );
}

#[tokio::test]
async fn others_do_not_learn_the_name() {
    let db = TestDb::new().await;
    let app = db.app();
    let f = Fixture::new(&db.conn, "acme").await;
    let anonymous = req(Method::GET, &f.host(), URI).send(&app).await;
    assert_eq!(anonymous.status, StatusCode::UNAUTHORIZED);
    let outsider = req(Method::GET, &f.host(), URI)
        .session(&f.outsider.session)
        .send(&app)
        .await;
    assert_eq!(outsider.status, StatusCode::NOT_FOUND);
    let base = req(Method::GET, BASE_HOST, URI).send(&app).await;
    assert_eq!(base.status, StatusCode::NOT_FOUND);
    for res in [anonymous, outsider, base] {
        assert!(!res.text().contains("Space acme"), "{}", res.text());
    }
}
