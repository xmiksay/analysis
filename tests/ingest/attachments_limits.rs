//! The extraction's guards and the upload races: a page too large, attempts
//! that never record a result (a crash each time), an unwritable temp dir,
//! the stale temp file sweep, the article read racing the result, equal
//! bytes and the cap under concurrent uploads.

use std::time::Duration;

use analysis::attachments::{extract, repo, service, temp};
use axum::http::StatusCode;
use sea_orm::TransactionTrait;

use crate::Ctx;
use crate::attachments::{created, exec, upload};
use crate::attachments_pdf::extract_all;
use crate::media_store::count;
use crate::pdf_pages::{REPORT, pages, sized_pages};

async fn claim_all(c: &Ctx) -> Vec<repo::ExtractClaim> {
    repo::claim_extracts(&c.db.conn, extract::LEASE, extract::ATTEMPTS, 10)
        .await
        .expect("claim")
}

async fn expire_extract_leases(c: &Ctx) {
    exec(
        c,
        "UPDATE attachments SET extract_lease_until = now() - interval '1 second' \
         WHERE extract_lease_until IS NOT NULL",
    )
    .await;
}

fn slot() -> analysis::ingest::Slot {
    let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(1));
    std::sync::Arc::new(slots.try_acquire_owned().expect("slot"))
}

#[tokio::test]
async fn pages_larger_than_the_bound_fail() {
    let c = Ctx::new("pdf-big-page").await;
    let app = c.app_stored();
    let big = created(&c, &app, "big.pdf", &sized_pages(1, 5000)).await;
    let fine = created(&c, &app, "fine.pdf", &sized_pages(2, 1400)).await;
    assert_eq!(extract_all(&c).await, 2);
    let error = |a: &serde_json::Value| {
        format!(
            "SELECT count(*) FROM attachments WHERE id = '{}' AND extract_error = '{}'",
            a["id"].as_str().expect("id"),
            "page too large"
        )
    };
    assert_eq!(count(&c, &error(&big)).await, 1);
    // Empty pages within the bound pass the check (then have no text).
    assert_eq!(count(&c, &error(&fine)).await, 0);
}

#[tokio::test]
async fn extractions_interrupted_twice_fail_with_their_news() {
    let c = Ctx::new("pdf-crash").await;
    let feed = c.feed("/pdfs").await;
    c.poll(&feed).await;
    c.fetch_articles_stored().await;
    // Two rounds that die before recording anything (the process killed).
    for _ in 0..extract::ATTEMPTS {
        assert_eq!(claim_all(&c).await.len(), 2);
        expire_extract_leases(&c).await;
    }
    assert!(claim_all(&c).await.is_empty(), "claimed a third time");
    assert_eq!(extract_all(&c).await, 0);
    let failed = "SELECT count(*) FROM attachments WHERE extract_status = 'failed' \
        AND extract_error = 'processing interrupted' AND extract_attempts = 0 \
        AND extract_lease_until IS NULL";
    assert_eq!(count(&c, failed).await, 2);
    for title in ["Report", "Copy", "Big"] {
        let n = c.news_titled(title).await;
        assert_eq!(n["article_status"], "failed", "{title}");
        assert_eq!(n["article_error"], "processing interrupted", "{title}");
    }
}

#[tokio::test]
async fn an_unwritable_temp_dir_records_nothing() {
    let c = Ctx::new("pdf-tmp").await;
    let app = c.app_stored();
    created(&c, &app, "report.pdf", REPORT).await;
    let claims = claim_all(&c).await;
    let missing = c.scratch.0.join("missing");
    let got = extract::process(&c.db.conn, &c.storage, &missing, &claims[0], &slot()).await;
    assert!(got.is_err(), "a transient failure");
    let sql = "SELECT count(*) FROM attachments WHERE extract_status = 'pending' \
        AND extract_attempts = 1 AND extract_error IS NULL";
    assert_eq!(count(&c, sql).await, 1);
    // The next attempt (after the lease) succeeds and resets the count.
    expire_extract_leases(&c).await;
    assert_eq!(extract_all(&c).await, 1);
    let sql = "SELECT count(*) FROM attachments WHERE extract_status = 'ok' \
        AND extract_attempts = 0";
    assert_eq!(count(&c, sql).await, 1);
}

#[tokio::test]
async fn stale_temp_files_are_swept() {
    let c = Ctx::new("pdf-sweep").await;
    let dir = c.scratch.0.join("tmp");
    std::fs::create_dir_all(&dir).expect("dir");
    let ours = dir.join(format!("analysis-{}.pdf", uuid::Uuid::new_v4()));
    let other = dir.join("analysis-notes.pdf");
    for f in [&ours, &other] {
        std::fs::write(f, b"%PDF-").expect("file");
    }
    assert_eq!(temp::prepare(&dir).await, 0, "young files stay");
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert_eq!(temp::sweep(&dir, Duration::ZERO).await.expect("sweep"), 1);
    assert!(!ours.exists() && other.exists());
    assert_eq!(
        std::fs::read_dir(&dir).expect("dir").count(),
        1,
        "no probe left"
    );
}

/// The article fetcher reads the attachment's state `FOR SHARE` until it
/// stores the article: the extraction's result waits for that commit, so it
/// then finds the article awaiting it (no article stuck `pending`).
#[tokio::test]
async fn a_result_waits_for_the_article_reading_the_state() {
    let c = Ctx::new("pdf-share").await;
    let app = c.app_stored();
    let a = created(&c, &app, "report.pdf", REPORT).await;
    let id: uuid::Uuid = a["id"].as_str().expect("id").parse().expect("uuid");
    let claim = claim_all(&c).await.remove(0);
    let txn = c.db.conn.begin().await.expect("txn");
    let state = service::for_article(&txn, c.f.space.id, id)
        .await
        .expect("state");
    assert_eq!(state, Some(None), "pending");
    let db = c.db.conn.clone();
    let record =
        tokio::spawn(async move { repo::record_extract(&db, &claim, Ok("# Report")).await });
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!record.is_finished(), "the result did not wait");
    txn.commit().await.expect("commit");
    let recorded = record.await.expect("task").expect("record");
    assert!(recorded);
}

#[tokio::test]
async fn concurrent_equal_uploads_make_one_attachment() {
    let c = Ctx::new("att-race").await;
    let app = c.app_stored();
    let (a, b) = tokio::join!(
        upload(&c, &app, "a.pdf", REPORT, &[]),
        upload(&c, &app, "b.pdf", REPORT, &[])
    );
    let mut statuses = [a.status, b.status];
    statuses.sort();
    assert_eq!(statuses, [StatusCode::OK, StatusCode::CREATED]);
    assert_eq!(a.json()["id"], b.json()["id"]);
    assert_eq!(count(&c, "SELECT count(*) FROM attachments").await, 1);
}

#[tokio::test]
async fn the_cap_holds_under_concurrent_uploads() {
    let c = Ctx::new("att-cap-race").await;
    let app = c.app_stored();
    let space = c.f.space.id;
    // 999 attachments whose files were dropped (no blobs needed).
    exec(
        &c,
        &format!(
            "INSERT INTO attachments (id, space_id, title, filename, content_type, size, sha256, \
               file_deleted_at, source, created_by_label) \
             SELECT gen_random_uuid(), '{space}', 'f', 'f', 'text/plain; charset=utf-8', 1, \
               md5(i::text) || md5(i::text), now(), 'upload', 'seed' \
             FROM generate_series(1, 999) i"
        ),
    )
    .await;
    let (x, y) = (pages(1), pages(2));
    let (a, b) = tokio::join!(
        upload(&c, &app, "x.pdf", &x, &[]),
        upload(&c, &app, "y.pdf", &y, &[])
    );
    let mut got = [a.status, b.status];
    got.sort();
    assert_eq!(got, [StatusCode::CREATED, StatusCode::UNPROCESSABLE_ENTITY]);
    let refused = if a.status == StatusCode::CREATED {
        b
    } else {
        a
    };
    assert_eq!(refused.json()["code"], "too_many_attachments");
    assert_eq!(count(&c, "SELECT count(*) FROM attachments").await, 1000);
}
