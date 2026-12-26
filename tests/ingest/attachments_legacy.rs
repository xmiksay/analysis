//! A legacy attachment whose extraction `failed` (from before #13, no
//! re-extract route): uploading or fetching its bytes again extracts them,
//! and on success that row becomes `ok` in place (its file dropped); a
//! failure answers as a new upload and leaves the row as it is.

use axum::http::{Method, StatusCode};

use crate::Ctx;
use crate::attachments::{call, exec, upload};
use crate::pdf_pages::REPORT;

const CORRUPT: &[u8] = b"%PDF-1.4\nnot really a pdf";

/// Turns the attachment `id` (of `bytes`) into a legacy failed PDF that
/// keeps its file.
async fn make_legacy(c: &Ctx, id: &str, bytes: &[u8]) {
    let sha = analysis::storage::sha256_hex(bytes);
    let space = c.f.space.id;
    exec(
        c,
        &format!(
            "DELETE FROM attachment_figures WHERE attachment_id = '{id}'; \
             INSERT INTO blobs (space_id, sha256, size, content_type) \
               VALUES ('{space}', '{sha}', {}, 'application/pdf') ON CONFLICT DO NOTHING; \
             UPDATE attachments SET extract_status = 'failed', \
               extract_error = 'processing interrupted', markdown = NULL, \
               blob_sha256 = '{sha}', file_deleted_at = NULL WHERE id = '{id}'",
            bytes.len()
        ),
    )
    .await;
}

/// A legacy failed PDF of `bytes` inserted as it was before #13; its id.
async fn insert_legacy(c: &Ctx, bytes: &[u8]) -> String {
    let id = uuid::Uuid::new_v4().to_string();
    let (sha, space, size) = (
        analysis::storage::sha256_hex(bytes),
        c.f.space.id,
        bytes.len(),
    );
    exec(
        c,
        &format!(
            "INSERT INTO blobs (space_id, sha256, size, content_type) \
               VALUES ('{space}', '{sha}', {size}, 'application/pdf'); \
             INSERT INTO attachments (id, space_id, title, filename, content_type, size, sha256, \
               blob_sha256, source, extract_status, extract_error, created_by_label) \
             VALUES ('{id}', '{space}', 'old', 'old.pdf', 'application/pdf', {size}, '{sha}', \
               '{sha}', 'upload', 'failed', 'processing interrupted', 'seed')"
        ),
    )
    .await;
    id
}

#[tokio::test]
async fn uploading_a_failed_pdf_again_extracts_it_in_place() {
    let c = Ctx::new("legacy-up").await;
    let app = c.app_stored();
    let id = insert_legacy(&c, REPORT).await;
    let res = upload(&c, &app, "again.pdf", REPORT, &[("title", "ignored")]).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let a = res.json();
    assert_eq!(a["id"], id.as_str());
    assert_eq!(a["title"], "old");
    assert_eq!(a["extract_status"], "ok");
    assert!(a["extract_error"].is_null());
    assert!(a["file_deleted_at"].is_string());
    let md = a["markdown"].as_str().expect("markdown");
    assert!(md.contains("Quarterly report"), "{md}");
    assert!(
        md.contains(&format!("/api/attachments/{id}/figures/")),
        "{md}"
    );
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) FROM attachment_figures")
            .await,
        1
    );
    // The PDF's blob row is held by nothing now: the GC's.
    let held = "SELECT count(*) FROM attachments WHERE blob_sha256 IS NOT NULL";
    assert_eq!(c.db.scalar::<i64>(held).await, 0);
    let file = call(
        &c,
        &app,
        Method::GET,
        &format!("/api/attachments/{id}/file"),
        None,
    )
    .await;
    assert_eq!(file.status, StatusCode::GONE);
    // Extracted once: the next upload is a plain duplicate.
    let res = upload(&c, &app, "third.pdf", REPORT, &[]).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["markdown"], a["markdown"]);
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) FROM attachments").await,
        1
    );
}

#[tokio::test]
async fn a_failing_retry_leaves_the_legacy_row() {
    let c = Ctx::new("legacy-bad").await;
    let app = c.app_stored();
    let id = insert_legacy(&c, CORRUPT).await;
    let res = upload(&c, &app, "c.pdf", CORRUPT, &[]).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["fields"]["file"], "not a readable PDF");
    let a = call(
        &c,
        &app,
        Method::GET,
        &format!("/api/attachments/{id}"),
        None,
    )
    .await
    .json();
    assert_eq!(a["extract_status"], "failed");
    assert_eq!(a["extract_error"], "processing interrupted");
    assert!(a["file_deleted_at"].is_null());
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) FROM attachments").await,
        1
    );
}

#[tokio::test]
async fn fetching_a_failed_pdf_again_extracts_it() {
    let c = Ctx::new("legacy-fetch").await;
    let feed = c.feed("/pdfs").await;
    c.poll(&feed).await;
    c.fetch_articles_stored().await;
    let report = c.news_titled("Report").await;
    let att = report["article_attachment"].as_str().expect("attachment");
    make_legacy(&c, att, REPORT).await;
    let id = report["id"].as_str().expect("id");
    let res = c
        .call(Method::POST, &format!("/api/news/{id}/refetch"), None)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    c.fetch_articles_stored().await;
    let n = c.json(&format!("/api/news/{id}")).await;
    assert_eq!(n["article_status"], "ok", "{n}");
    assert_eq!(n["article_attachment"], att);
    let md = n["article_markdown"].as_str().expect("markdown");
    assert!(md.contains("Quarterly report"), "{md}");
    let a = c.json(&format!("/api/attachments/{att}")).await;
    assert_eq!(a["extract_status"], "ok");
    assert!(a["file_deleted_at"].is_string());
}
