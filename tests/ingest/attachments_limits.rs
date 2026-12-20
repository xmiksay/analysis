//! The temp file sweep and the upload races: equal bytes and the cap under
//! concurrent uploads.

use std::time::Duration;

use analysis::attachments::temp;
use axum::http::StatusCode;

use crate::Ctx;
use crate::attachments::{exec, upload};
use crate::media_store::count;
use crate::pdf_pages::REPORT;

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
    let (a, b) = tokio::join!(
        upload(&c, &app, "x.txt", b"x", &[]),
        upload(&c, &app, "y.txt", b"y", &[])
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
