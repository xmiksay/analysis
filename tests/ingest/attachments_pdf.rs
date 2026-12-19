//! PDF attachments through the extraction worker (libpdfium from `make
//! pdfium`): markdown + figures, "keep only the markdown", a file stored
//! again, failures (corrupt, too many pages), the extraction queued again.

use analysis::attachments::extract;
use axum::http::{Method, StatusCode};
use serde_json::Value;

use crate::Ctx;
use crate::attachments::{call, created, upload};
use crate::common::request::req;
use crate::media_store::count;
use crate::pdf_pages::{REPORT, pages};

/// Runs the extraction worker until nothing is pending; the number claimed.
pub async fn extract_all(c: &Ctx) -> usize {
    let mut total = 0;
    loop {
        let n = extract::extract_due(&c.db.conn, &c.storage, &c.scratch.0)
            .await
            .expect("extraction round");
        if n == 0 {
            return total;
        }
        total += n;
    }
}

async fn get(c: &Ctx, app: &axum::Router, id: &str) -> Value {
    let res = call(c, app, Method::GET, &format!("/api/attachments/{id}"), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    res.json()
}

#[tokio::test]
async fn pdfs_are_extracted_to_markdown_with_figures() {
    let c = Ctx::new("pdf-ok").await;
    let app = c.app_stored();
    let a = created(&c, &app, "report.pdf", REPORT).await;
    let id = a["id"].as_str().expect("id").to_string();
    assert_eq!(extract_all(&c).await, 1);
    let v = get(&c, &app, &id).await;
    assert_eq!(v["extract_status"], "ok", "{v}");
    let md = v["markdown"].as_str().expect("markdown");
    assert!(md.contains("Quarterly report"), "{md}");
    assert!(md.contains("twelve percent"), "{md}");
    let prefix = format!("![](/api/attachments/{id}/figures/");
    let at = md
        .find(&prefix)
        .unwrap_or_else(|| panic!("no figure: {md}"));
    let sha = &md[at + prefix.len()..at + prefix.len() + 64];
    let figure = format!("/api/attachments/{id}/figures/{sha}");
    let res = req(Method::GET, &c.f.host(), &figure)
        .session(&c.f.viewer.session)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.header("content-type"), "image/png");
    assert_eq!(res.header("x-content-type-options"), "nosniff");
    let cached = req(Method::GET, &c.f.host(), &figure)
        .session(&c.f.viewer.session)
        .header("if-none-match", &format!("\"{sha}\""))
        .send(&app)
        .await;
    assert_eq!(cached.status, StatusCode::NOT_MODIFIED);
    // The extracted text is searched.
    let hits = call(&c, &app, Method::GET, "/api/search?q=twelve", None)
        .await
        .json();
    assert_eq!(hits["items"][0]["key"], id.as_str(), "{hits}");

    // Keep only the markdown: the file goes, the text and figures stay.
    let path = format!("/api/attachments/{id}");
    let res = call(&c, &app, Method::DELETE, &format!("{path}/file"), None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert!(res.json()["file_deleted_at"].is_string());
    let file = call(&c, &app, Method::GET, &format!("{path}/file"), None).await;
    assert_eq!(file.status, StatusCode::GONE);
    assert_eq!(file.json()["code"], "file_deleted");
    for (method, sub) in [(Method::DELETE, "/file"), (Method::POST, "/extract")] {
        let res = call(&c, &app, method, &format!("{path}{sub}"), None).await;
        assert_eq!(res.json()["code"], "file_deleted", "{sub}");
    }
    assert_eq!(get(&c, &app, &id).await["markdown"], md);
    let figures = "SELECT count(*) FROM blobs b \
        JOIN attachment_figures f ON f.space_id = b.space_id AND f.sha256 = b.sha256";
    assert_eq!(count(&c, figures).await, 1, "the figure's blob is kept");
    assert_eq!(
        count(
            &c,
            "SELECT count(*) FROM attachments WHERE blob_sha256 IS NULL"
        )
        .await,
        1
    );

    // The same bytes again store the file again.
    let res = upload(&c, &app, "again.pdf", REPORT, &[]).await;
    assert_eq!(res.status, StatusCode::OK);
    let v = res.json();
    assert_eq!(
        (v["id"].as_str(), v["file_deleted_at"].is_null()),
        (Some(id.as_str()), true)
    );
    let file = call(&c, &app, Method::GET, &format!("{path}/file"), None).await;
    assert_eq!(file.status, StatusCode::OK);

    // Queued again: `pending`, the markdown kept until it ends.
    let res = call(&c, &app, Method::POST, &format!("{path}/extract"), None).await;
    assert_eq!(res.json()["extract_status"], "pending");
    assert_eq!(res.json()["markdown"], md);
    assert_eq!(extract_all(&c).await, 1);
    assert_eq!(get(&c, &app, &id).await["extract_status"], "ok");
    assert_eq!(
        count(&c, "SELECT count(*) FROM attachment_figures").await,
        1
    );
}

#[tokio::test]
async fn broken_pdfs_fail_with_a_reason() {
    let c = Ctx::new("pdf-bad").await;
    let app = c.app_stored();
    let corrupt = created(&c, &app, "c.pdf", b"%PDF-1.4\nnot really a pdf").await;
    let long = created(&c, &app, "long.pdf", &pages(301)).await;
    assert_eq!(extract_all(&c).await, 2);
    let id = corrupt["id"].as_str().expect("id");
    let v = get(&c, &app, id).await;
    assert_eq!(v["extract_status"], "failed");
    assert_eq!(v["extract_error"], "not a readable PDF");
    assert!(v["markdown"].is_null());
    let v = get(&c, &app, long["id"].as_str().expect("id")).await;
    assert_eq!(v["extract_error"], "more than 300 pages");
    // A failed one may be queued again; without a storage it may not.
    let path = format!("/api/attachments/{id}/extract");
    let res = call(&c, &app, Method::POST, &path, None).await;
    assert_eq!(res.json()["extract_status"], "pending");
    let res = call(&c, &c.app, Method::POST, &path, None).await;
    assert_eq!(res.json()["code"], "storage_not_configured");
    // Only an `ok` extraction may replace the file.
    let res = call(
        &c,
        &app,
        Method::DELETE,
        &format!("/api/attachments/{id}/file"),
        None,
    )
    .await;
    assert_eq!(res.json()["code"], "extraction_not_ok");
}

#[tokio::test]
async fn a_lost_claim_records_nothing() {
    let c = Ctx::new("pdf-lost").await;
    let app = c.app_stored();
    let a = created(&c, &app, "report.pdf", REPORT).await;
    let id = a["id"].as_str().expect("id");
    let claims = analysis::attachments::repo::claim_extracts(
        &c.db.conn,
        extract::LEASE,
        extract::ATTEMPTS,
        1,
    )
    .await
    .expect("claim");
    // Queued again meanwhile: the running extraction's result is dropped.
    call(
        &c,
        &app,
        Method::POST,
        &format!("/api/attachments/{id}/extract"),
        None,
    )
    .await;
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    let slot = std::sync::Arc::new(slots.acquire_owned().await.expect("slot"));
    let stored = extract::process(&c.db.conn, &c.storage, &c.scratch.0, &claims[0], &slot)
        .await
        .expect("process");
    assert!(!stored);
    assert_eq!(get(&c, &app, id).await["extract_status"], "pending");
    assert_eq!(
        count(&c, "SELECT count(*) FROM attachment_figures").await,
        0
    );
}
