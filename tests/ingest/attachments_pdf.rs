//! PDF attachments (libpdfium from `make pdfium`): extracted while the
//! upload waits into markdown + figures, the PDF itself never stored;
//! failures (corrupt, too many pages, a page too large) refused with their
//! reason and nothing created.

use axum::http::{Method, StatusCode};

use crate::Ctx;
use crate::attachments::{call, created, upload};
use crate::common::request::req;
use crate::pdf_pages::{REPORT, pages, sized_pages};

#[tokio::test]
async fn pdfs_keep_only_markdown_with_figures() {
    let c = Ctx::new("pdf-ok").await;
    let app = c.app_stored();
    let a = created(&c, &app, "report.pdf", REPORT).await;
    let id = a["id"].as_str().expect("id").to_string();
    assert_eq!(a["content_type"], "application/pdf");
    assert_eq!(a["extract_status"], "ok", "{a}");
    assert_eq!(a["size"], REPORT.len());
    assert!(a["file_deleted_at"].is_string());
    let md = a["markdown"].as_str().expect("markdown");
    assert!(md.contains("Quarterly report"), "{md}");
    assert!(md.contains("twelve percent"), "{md}");
    let prefix = format!("![](/api/attachments/{id}/figures/");
    let at = md
        .find(&prefix)
        .unwrap_or_else(|| panic!("no figure: {md}"));
    let sha = &md[at + prefix.len()..at + prefix.len() + 64];
    // Only the figure is a blob: the PDF's bytes were never stored.
    let report = analysis::storage::sha256_hex(REPORT);
    let blobs = format!("SELECT count(*) FROM blobs WHERE sha256 = '{report}'");
    assert_eq!(c.db.scalar::<i64>(&blobs).await, 0);
    assert_eq!(c.db.scalar::<i64>("SELECT count(*) FROM blobs").await, 1);
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) FROM attachment_figures")
            .await,
        1
    );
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
    let file = call(
        &c,
        &app,
        Method::GET,
        &format!("/api/attachments/{id}/file"),
        None,
    )
    .await;
    assert_eq!(file.status, StatusCode::GONE);
    assert_eq!(file.json()["code"], "file_deleted");
    // The extracted text is searched.
    let hits = call(&c, &app, Method::GET, "/api/search?q=twelve", None)
        .await
        .json();
    assert_eq!(hits["items"][0]["key"], id.as_str(), "{hits}");
    // The same bytes again: the same attachment, nothing extracted again.
    let res = upload(&c, &app, "again.pdf", REPORT, &[]).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["id"], id.as_str());
    assert_eq!(c.db.scalar::<i64>("SELECT count(*) FROM blobs").await, 1);
}

#[tokio::test]
async fn broken_pdfs_are_refused_with_their_reason() {
    let c = Ctx::new("pdf-bad").await;
    let app = c.app_stored();
    for (name, bytes, reason) in [
        (
            "c.pdf",
            b"%PDF-1.4\nnot really a pdf".to_vec(),
            "not a readable PDF",
        ),
        ("long.pdf", pages(301), "more than 300 pages"),
        ("big.pdf", sized_pages(1, 5000), "page too large"),
        // Empty pages within the bound pass the check, then have no text.
        ("blank.pdf", sized_pages(2, 1400), "no readable content"),
    ] {
        let res = upload(&c, &app, name, &bytes, &[]).await;
        assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY, "{name}");
        assert_eq!(res.json()["fields"]["file"], reason, "{name}");
    }
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) FROM attachments").await,
        0
    );
    assert_eq!(c.db.scalar::<i64>("SELECT count(*) FROM blobs").await, 0);
}

/// The PDF is copied to the temp dir for pdf2md: an unwritable one is a
/// transient failure (`503`), nothing is created.
#[tokio::test]
async fn an_unwritable_temp_dir_creates_nothing() {
    let c = Ctx::new("pdf-tmp").await;
    let missing = c.scratch.0.join("missing");
    let app = c.db.app_with_storage_in(c.storage.clone(), missing);
    let res = upload(&c, &app, "report.pdf", REPORT, &[]).await;
    assert_eq!(
        res.status,
        StatusCode::SERVICE_UNAVAILABLE,
        "{}",
        res.text()
    );
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) FROM attachments").await,
        0
    );
    // Text needs no temporary file.
    created(&c, &app, "notes.txt", b"notes").await;
}
