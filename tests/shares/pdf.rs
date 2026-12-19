//! PDFs through the stub mdcast-server: a share's PDF rendered once and kept
//! (concurrent first downloads store one), dropped on refresh; the members'
//! export (rendered each time, nothing stored); a missing stored PDF, a
//! refresh during a download; failures as `503 pdf_unavailable` without
//! detail, remembered per snapshot; the operator-set mdcast URL on a private
//! address works without `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS`.

use axum::http::{Method, StatusCode};
use serde_json::json;

use crate::common::request::req;
use crate::common::{PUBLIC_URL, Scratch};
use crate::{Ctx, page_path, renderer};

/// An analysis with one frozen image.
async fn with_image(c: &Ctx) {
    let n = c
        .write(
            Method::PUT,
            "/api/news",
            json!({"url": "https://news.example/p", "title": "P",
                "article_markdown": format!("![pic]({})", c.stub.url("/img.png"))}),
        )
        .await;
    let md = n["article_markdown"].as_str().expect("md").to_string();
    c.analysis("a", &format!("Text with [a link](/analyses/b).\n\n{md}"))
        .await;
}

#[tokio::test]
async fn a_share_pdf_is_rendered_once_and_kept() {
    let c = Ctx::new("pdf").await;
    with_image(&c).await;
    let created = c.share("analysis", "a").await;
    let pdf = format!("{}/pdf", page_path(&created));
    let res = c.public(&pdf).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.header("content-type"), "application/pdf");
    assert_eq!(res.header("cache-control"), "private, max-age=300");
    assert!(res.header("content-disposition").contains("Analysis a.pdf"));
    assert!(res.body.starts_with(b"%PDF-"));
    let r = c.stub.last_render();
    assert_eq!(r.meta.title.as_deref(), Some("Analysis a"));
    assert!(
        r.markdown.starts_with("# Analysis a\n\n*Analysis · "),
        "{}",
        r.markdown
    );
    assert!(r.markdown.contains("Text with a link."), "{}", r.markdown);
    let keys: Vec<&str> = r.assets.entries().map(|(k, _)| k).collect();
    assert_eq!(keys.len(), 1);
    assert!(
        r.markdown.contains(&format!("]({})", keys[0])),
        "{}",
        r.markdown
    );
    assert!(
        c.stub
            .seen
            .uploads
            .load(std::sync::atomic::Ordering::SeqCst)
            >= 1
    );

    // Served from the storage afterwards.
    let again = c.public(&pdf).await;
    assert_eq!(again.body, res.body);
    assert_eq!(c.stub.renders(), 1);
    assert_eq!(
        c.count("SELECT count(*) AS n FROM share_documents").await,
        1
    );

    // A refresh drops it; the next download renders the new snapshot.
    let id = created["share"]["id"].as_str().expect("id");
    let r = c
        .call(Method::POST, &format!("/api/shares/{id}/refresh"), None)
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(
        c.count("SELECT count(*) AS n FROM share_documents").await,
        0
    );
    let third = c.public(&pdf).await;
    assert_eq!(third.status, StatusCode::OK);
    assert_ne!(third.body, res.body);
    assert_eq!(c.stub.renders(), 2);
}

#[tokio::test]
async fn concurrent_first_downloads_store_one_document() {
    let c = Ctx::new("race").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    let pdf = format!("{}/pdf", page_path(&created));
    let downloads = (0..4).map(|_| c.public(&pdf));
    for res in futures::future::join_all(downloads).await {
        assert_eq!(res.status, StatusCode::OK);
    }
    assert_eq!(
        c.count("SELECT count(*) AS n FROM share_documents").await,
        1
    );
    let stored = c.public(&pdf).await.body;
    let renders = c.stub.renders();
    assert_eq!(c.public(&pdf).await.body, stored);
    assert_eq!(c.stub.renders(), renders);
}

#[tokio::test]
async fn members_export_the_current_version() {
    let c = Ctx::new("export").await;
    with_image(&c).await;
    let res = c
        .call(Method::GET, "/api/export/pdf?kind=analysis&key=a", None)
        .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.header("content-type"), "application/pdf");
    assert_eq!(res.header("cache-control"), "no-store");
    let r = c.stub.last_render();
    assert_eq!(r.assets.len(), 1);
    assert!(r.markdown.contains("Text with a link."));
    // Nothing kept: no share, no document, the image fetched in memory only.
    assert_eq!(c.count("SELECT count(*) AS n FROM shares").await, 0);
    assert_eq!(c.count("SELECT count(*) AS n FROM blobs").await, 0);
    let missing = c
        .call(Method::GET, "/api/export/pdf?kind=analysis&key=zz", None)
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    let anon = req(
        Method::GET,
        &c.f.host(),
        "/api/export/pdf?kind=analysis&key=a",
    )
    .send(&c.app)
    .await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_failing_or_missing_service_is_503_without_detail() {
    let c = Ctx::new("down").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    c.stub
        .seen
        .fail
        .store(true, std::sync::atomic::Ordering::SeqCst);
    for res in [
        c.public(&format!("{}/pdf", page_path(&created))).await,
        c.call(Method::GET, "/api/export/pdf?kind=analysis&key=a", None)
            .await,
    ] {
        assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(res.json(), json!({"code": "pdf_unavailable"}));
    }
    assert_eq!(
        c.count("SELECT count(*) AS n FROM share_documents").await,
        0
    );

    // No renderer configured at all.
    let scratch = Scratch::new("down-none");
    let mut state = crate::common::state(c.db.conn.clone(), PUBLIC_URL, None);
    state.storage = Some(scratch.storage());
    let app = analysis::app::router(state);
    let res = req(
        Method::GET,
        &c.f.host(),
        "/api/export/pdf?kind=analysis&key=a",
    )
    .session(&c.f.viewer.session)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.json()["code"], "pdf_unavailable");
}

#[tokio::test]
async fn a_private_mdcast_url_needs_no_private_endpoints_flag() {
    let c = Ctx::new("strict").await;
    c.analysis("a", "Text").await;
    // As production: third-party content behind the egress rule, mdcast on
    // a private address (in-cluster) all the same.
    let mut state = crate::common::state(c.db.conn.clone(), PUBLIC_URL, None);
    state.allow_private_endpoints = false;
    state.fetcher = analysis::ingest::Fetcher::new(false).expect("fetcher");
    state.pdf = Some(renderer(&c.stub));
    let app = analysis::app::router(state);
    let res = req(
        Method::GET,
        &c.f.host(),
        "/api/export/pdf?kind=analysis&key=a",
    )
    .session(&c.f.viewer.session)
    .send(&app)
    .await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(c.stub.renders(), 1);
}

/// The SHA-256 of the share's stored PDF.
async fn stored_pdf(c: &Ctx) -> String {
    use sea_orm::ConnectionTrait;
    let row =
        c.db.conn
            .query_one(sea_orm::Statement::from_string(
                c.db.conn.get_database_backend(),
                "SELECT sha256 FROM share_documents",
            ))
            .await
            .expect("query")
            .expect("a document");
    row.try_get("", "sha256").expect("sha256")
}

#[tokio::test]
async fn a_missing_stored_pdf_is_rendered_again() {
    let c = Ctx::new("lost").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    let pdf = format!("{}/pdf", page_path(&created));
    assert_eq!(c.public(&pdf).await.status, StatusCode::OK);
    let first = stored_pdf(&c).await;
    let key = analysis::storage::blob_key(c.f.space.id, &first);
    c.scratch.storage().delete(&key).await.expect("delete");

    let res = c.public(&pdf).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert!(res.body.starts_with(b"%PDF-"));
    assert_eq!(c.stub.renders(), 2);
    // The new rendering replaced the record; served from the storage again.
    assert_ne!(stored_pdf(&c).await, first);
    assert_eq!(c.public(&pdf).await.body, res.body);
    assert_eq!(c.stub.renders(), 2);
}

#[tokio::test]
async fn a_refresh_during_the_first_download_records_nothing() {
    use std::sync::atomic::Ordering;
    let c = Ctx::new("midway").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    let id = created["share"]["id"].as_str().expect("id");
    let pdf = format!("{}/pdf", page_path(&created));
    c.stub.seen.hold.store(true, Ordering::SeqCst);
    let refresh = async {
        // The download is rendering the old snapshot now.
        c.stub.seen.entered.notified().await;
        c.stub.seen.hold.store(false, Ordering::SeqCst);
        let r = c
            .call(Method::POST, &format!("/api/shares/{id}/refresh"), None)
            .await;
        assert_eq!(r.status, StatusCode::OK, "{}", r.text());
        c.stub.seen.release.notify_one();
    };
    let (res, ()) = tokio::join!(c.public(&pdf), refresh);
    // The download gets its bytes; they are not kept for the new snapshot.
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(
        c.count("SELECT count(*) AS n FROM share_documents").await,
        0
    );
    assert_eq!(c.public(&pdf).await.status, StatusCode::OK);
    assert_eq!(c.stub.renders(), 2);
    assert_eq!(
        c.count("SELECT count(*) AS n FROM share_documents").await,
        1
    );
}

#[tokio::test]
async fn a_failed_render_is_not_retried_for_a_while() {
    use std::sync::atomic::Ordering;
    let c = Ctx::new("memo").await;
    c.analysis("a", "Text").await;
    let created = c.share("analysis", "a").await;
    let pdf = format!("{}/pdf", page_path(&created));
    c.stub.seen.fail.store(true, Ordering::SeqCst);
    assert_eq!(c.public(&pdf).await.status, StatusCode::SERVICE_UNAVAILABLE);
    // mdcast works again, but the snapshot's failure is remembered: no render.
    c.stub.seen.fail.store(false, Ordering::SeqCst);
    let res = c.public(&pdf).await;
    assert_eq!(res.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(res.json(), json!({"code": "pdf_unavailable"}));
    assert_eq!(c.stub.renders(), 0);
    // Members' exports are not affected; a refresh (new snapshot) renders.
    let export = c
        .call(Method::GET, "/api/export/pdf?kind=analysis&key=a", None)
        .await;
    assert_eq!(export.status, StatusCode::OK);
    let id = created["share"]["id"].as_str().expect("id");
    let r = c
        .call(Method::POST, &format!("/api/shares/{id}/refresh"), None)
        .await;
    assert_eq!(r.status, StatusCode::OK);
    assert_eq!(c.public(&pdf).await.status, StatusCode::OK);
    assert_eq!(c.stub.renders(), 2);
}
