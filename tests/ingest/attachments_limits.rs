//! The temp file sweep and the upload races: equal bytes, the cap under
//! concurrent uploads, a space's share of the upload slots.

use std::time::Duration;

use analysis::attachments::routes::upload::SPACE_UPLOADS;
use analysis::attachments::temp;
use axum::Router;
use axum::body::{Body, Bytes};
use axum::http::{Method, Request, StatusCode, header};
use futures::{StreamExt, stream};
use tower::ServiceExt;

use crate::Ctx;
use crate::attachments::{exec, upload};
use crate::common::request::{multipart, req};
use crate::common::seed::Fixture;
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
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) FROM attachments").await,
        1
    );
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
    assert_eq!(
        c.db.scalar::<i64>("SELECT count(*) FROM attachments").await,
        1000
    );
}

/// An upload of `f`'s space whose body stops after its first bytes: it holds
/// an upload slot until it is dropped.
fn stalled(app: &Router, f: &Fixture) -> tokio::task::JoinHandle<()> {
    let head = Bytes::from_static(
        b"--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.txt\"\r\n\r\nx",
    );
    let body = stream::once(async move { Ok::<_, std::io::Error>(head) }).chain(stream::pending());
    let req = Request::builder()
        .method(Method::POST)
        .uri("/api/attachments")
        .header(header::HOST, f.host())
        .header(header::ORIGIN, f.origin())
        .header(
            header::COOKIE,
            format!("analysis_session={}", f.editor.session),
        )
        .header(header::CONTENT_TYPE, "multipart/form-data; boundary=b")
        .body(Body::from_stream(body))
        .expect("request");
    let app = app.clone();
    tokio::spawn(async move {
        let _ = app.oneshot(req).await;
    })
}

#[tokio::test]
async fn one_space_cannot_hold_every_upload_slot() {
    let c = Ctx::new("att-slots").await;
    let app = c.app_stored();
    let held: Vec<_> = (0..SPACE_UPLOADS).map(|_| stalled(&app, &c.f)).collect();
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The space waits for its own slots (`503 busy` after 30 s) ...
    let mine = tokio::time::timeout(
        Duration::from_secs(2),
        upload(&c, &app, "mine.txt", b"mine", &[]),
    )
    .await;
    assert!(mine.is_err(), "the space's slots are all held");
    // ... while another space still gets the process's last one.
    let other = Fixture::new(&c.db.conn, "att-slots-other").await;
    let (ct, body) = multipart(&[("file", Some("o.txt"), b"other")]);
    let res = req(Method::POST, &other.host(), "/api/attachments")
        .session(&other.editor.session)
        .raw(&ct, body)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    for h in held {
        h.abort();
    }
    let res = upload(&c, &app, "mine.txt", b"mine", &[]).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
}
