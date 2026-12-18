//! Attachments over REST with a per-test `fs` storage: uploads typed by
//! their bytes and deduplicated, the limits, downloads, the metadata merge,
//! deletes (the blob released). Links, search and `from-url`:
//! `attachments_api.rs`.

use analysis::blobs::gc;
use axum::Router;
use axum::http::{Method, StatusCode};
use sea_orm::ConnectionTrait;
use serde_json::{Value, json};

use crate::Ctx;
use crate::common::TestResponse;
use crate::common::request::{multipart, req};
use crate::media_store::count;
use crate::pdf_pages::REPORT;

/// A request as the space's editor to the app with the storage.
pub async fn call(
    c: &Ctx,
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> TestResponse {
    let mut r = req(method, &c.f.host(), path).session(&c.f.editor.session);
    if let Some(b) = body {
        r = r.json(b);
    }
    r.send(app).await
}

/// `POST /api/attachments` of `bytes` as `name` with the text `parts`.
pub async fn upload(
    c: &Ctx,
    app: &Router,
    name: &str,
    bytes: &[u8],
    parts: &[(&str, &str)],
) -> TestResponse {
    let mut all: Vec<(&str, Option<&str>, &[u8])> = vec![("file", Some(name), bytes)];
    all.extend(parts.iter().map(|(k, v)| (*k, None, v.as_bytes())));
    let (ct, body) = multipart(&all);
    req(Method::POST, &c.f.host(), "/api/attachments")
        .session(&c.f.editor.session)
        .raw(&ct, body)
        .send(app)
        .await
}

/// Uploads `bytes` (201) and returns the attachment.
pub async fn created(c: &Ctx, app: &Router, name: &str, bytes: &[u8]) -> Value {
    let res = upload(c, app, name, bytes, &[]).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    res.json()
}

/// Runs SQL in the test's schema.
pub async fn exec(c: &Ctx, sql: &str) {
    c.db.conn.execute_unprepared(sql).await.expect(sql);
}

pub fn codes(v: &Value) -> Vec<(String, String)> {
    v["warnings"]
        .as_array()
        .expect("warnings")
        .iter()
        .map(|w| {
            (
                w["code"].as_str().unwrap_or_default().into(),
                w["value"].as_str().unwrap_or_default().into(),
            )
        })
        .collect()
}

#[tokio::test]
async fn uploads_are_typed_by_their_bytes_and_deduplicated() {
    let c = Ctx::new("att-up").await;
    let app = c.app_stored();
    let tag = call(
        &c,
        &app,
        Method::PUT,
        "/api/tags/x",
        Some(json!({"name": "X"})),
    )
    .await;
    assert_eq!(tag.status, StatusCode::CREATED);
    let parts = [
        ("title", "Q3 report"),
        ("description", "See [a](/analyses/missing)."),
        ("tags", "x"),
        ("tags", "nope"),
    ];
    let res = upload(&c, &app, "C:\\docs\\report.bin", REPORT, &parts).await;
    assert_eq!(res.status, StatusCode::CREATED, "{}", res.text());
    let a = res.json();
    assert_eq!(a["title"], "Q3 report");
    assert_eq!(a["filename"], "report.bin");
    assert_eq!(a["content_type"], "application/pdf");
    assert_eq!(a["size"], REPORT.len());
    assert_eq!(a["sha256"], analysis::storage::sha256_hex(REPORT));
    assert_eq!(a["source"], "upload");
    assert_eq!(a["extract_status"], "pending");
    assert_eq!(a["tags"][0]["slug"], "x");
    assert_eq!(a["created_by"]["user_id"], c.f.editor.user.id.to_string());
    assert_eq!(
        codes(&a),
        [
            ("unknown_tag".to_string(), "nope".to_string()),
            ("link_unknown".to_string(), "/analyses/missing".to_string()),
        ]
    );
    // The same bytes: the same attachment, unchanged.
    let again = upload(&c, &app, "other.pdf", REPORT, &[("title", "Other")]).await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.text());
    let again = again.json();
    assert_eq!((&again["id"], &again["title"]), (&a["id"], &a["title"]));
    assert_eq!(count(&c, "SELECT count(*) FROM attachments").await, 1);
    assert_eq!(count(&c, "SELECT count(*) FROM blobs").await, 1);

    // The client's type and name never decide the type.
    let html = created(&c, &app, "page.html", b"<script>alert(1)</script>").await;
    assert_eq!(html["content_type"], "text/plain; charset=utf-8");
    assert_eq!(html["extract_status"], "none");
    assert_eq!(html["title"], "page.html");
    let bin = created(&c, &app, "x", b"\x00\x01binary").await;
    assert_eq!(bin["content_type"], "application/octet-stream");
}

#[tokio::test]
async fn uploads_respect_the_limits() {
    let c = Ctx::new("att-limits").await;
    let app = c.app_stored();
    // Without a storage: refused before the body is read.
    let res = upload(&c, &c.app, "a.txt", b"a", &[]).await;
    assert_eq!(res.status, StatusCode::CONFLICT);
    assert_eq!(res.json()["code"], "storage_not_configured");
    let res = call(&c, &app, Method::POST, "/api/attachments", Some(json!({}))).await;
    assert_eq!(res.status, StatusCode::BAD_REQUEST);
    let (ct, body) = multipart(&[("title", None, b"T")]);
    let none = req(Method::POST, &c.f.host(), "/api/attachments")
        .session(&c.f.editor.session)
        .raw(&ct, body)
        .send(&app)
        .await;
    assert_eq!(none.json()["fields"]["file"], "required", "{}", none.text());
    let odd = upload(&c, &app, "a.txt", b"a", &[("color", "red")]).await;
    assert_eq!(odd.json()["fields"]["color"], "unknown");
    let long = upload(&c, &app, "a.txt", b"a", &[("title", &"t".repeat(201))]).await;
    assert_eq!(long.json()["fields"]["title"], "too_long");
    let big = vec![b'a'; analysis::attachments::FILE_MAX_BYTES + 1];
    let res = upload(&c, &app, "big.txt", &big, &[]).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["fields"]["file"], "too_large");
    let over = vec![b'a'; analysis::attachments::routes::upload::BODY_MAX + 10];
    let res = upload(&c, &app, "over.txt", &over, &[]).await;
    assert_eq!(res.json()["fields"]["file"], "too_large", "{}", res.text());
    assert_eq!(count(&c, "SELECT count(*) FROM attachments").await, 0);

    // 1000 per space: a new one is refused, known bytes still answer.
    let kept = created(&c, &app, "kept.txt", b"kept").await;
    let space = c.f.space.id;
    exec(
        &c,
        &format!(
            "INSERT INTO blobs (space_id, sha256, size, content_type) \
           SELECT '{space}', encode(sha256(i::text::bytea), 'hex'), 1, 'text/plain' \
           FROM generate_series(1, 999) i; \
         INSERT INTO attachments (id, space_id, title, filename, content_type, size, sha256, \
           blob_sha256, source, created_by_label) \
           SELECT gen_random_uuid(), '{space}', 'f', 'f', 'text/plain', 1, \
             encode(sha256(i::text::bytea), 'hex'), encode(sha256(i::text::bytea), 'hex'), \
             'upload', 'seed' FROM generate_series(1, 999) i"
        ),
    )
    .await;
    let res = upload(&c, &app, "new.txt", b"new", &[]).await;
    assert_eq!(res.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(res.json()["code"], "too_many_attachments");
    let res = upload(&c, &app, "again.txt", b"kept", &[]).await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.json()["id"], kept["id"]);
}

#[tokio::test]
async fn files_download_safely() {
    let c = Ctx::new("att-file").await;
    let app = c.app_stored();
    let a = created(&c, &app, "Zpráva Q3;x.pdf", REPORT).await;
    let id = a["id"].as_str().expect("id");
    let path = format!("/api/attachments/{id}/file");
    let res = req(Method::GET, &c.f.host(), &path)
        .session(&c.f.viewer.session)
        .send(&app)
        .await;
    assert_eq!(res.status, StatusCode::OK);
    assert_eq!(res.body, REPORT);
    assert_eq!(res.header("content-type"), "application/pdf");
    assert_eq!(
        res.header("content-disposition"),
        "attachment; filename=\"Zpr_va Q3;x.pdf\"; filename*=UTF-8''Zpr%C3%A1va%20Q3%3Bx.pdf"
    );
    assert_eq!(res.header("x-content-type-options"), "nosniff");
    assert!(res.header("content-security-policy").starts_with("sandbox"));
    let etag = format!("\"{}\"", a["sha256"].as_str().expect("sha"));
    assert_eq!(res.header("etag"), etag);
    let cached = req(Method::GET, &c.f.host(), &path)
        .session(&c.f.viewer.session)
        .header("if-none-match", &etag)
        .send(&app)
        .await;
    assert_eq!(cached.status, StatusCode::NOT_MODIFIED);
    // Without the storage configured.
    let res = req(Method::GET, &c.f.host(), &path)
        .session(&c.f.viewer.session)
        .send(&c.app)
        .await;
    assert_eq!(res.json()["code"], "storage_not_configured");
    for bad in [
        "/api/attachments/nope/file",
        &format!("/api/attachments/{id}/figures/{}", "0".repeat(64)),
    ] {
        let res = call(&c, &app, Method::GET, bad, None).await;
        assert_eq!(res.status, StatusCode::NOT_FOUND, "{bad}");
    }
}

#[tokio::test]
async fn metadata_writes_merge() {
    let c = Ctx::new("att-put").await;
    let app = c.app_stored();
    let a = created(&c, &app, "notes.txt", b"notes").await;
    let path = format!("/api/attachments/{}", a["id"].as_str().expect("id"));
    let put = |body: Value| call(&c, &app, Method::PUT, &path, Some(body));
    let res = put(json!({"description": "About [it](/attachments/x)"})).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    let v = res.json();
    assert_eq!(v["title"], "notes.txt");
    assert_eq!(
        codes(&v),
        [("link_unknown".to_string(), "/attachments/x".to_string())]
    );
    let v = put(json!({"title": "Notes"})).await.json();
    assert_eq!(
        (v["title"].as_str(), v["description"].as_str()),
        (Some("Notes"), Some("About [it](/attachments/x)"))
    );
    let v = put(json!({"description": null})).await.json();
    assert_eq!(v["description"], "");
    let res = put(json!({"title": null})).await;
    assert_eq!(res.json()["fields"]["title"], "required");
    let res = put(json!({"filename": "x"})).await;
    assert_eq!(res.json()["fields"]["filename"], "unknown");
    let missing = format!("/api/attachments/{}", uuid::Uuid::new_v4());
    let res = call(&c, &app, Method::PUT, &missing, Some(json!({}))).await;
    assert_eq!(res.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn deletes_release_the_blob() {
    let c = Ctx::new("att-del").await;
    let app = c.app_stored();
    let a = created(&c, &app, "notes.txt", b"notes").await;
    let path = format!("/api/attachments/{}", a["id"].as_str().expect("id"));
    // Only an `ok` extraction may replace the file.
    let res = call(&c, &app, Method::DELETE, &format!("{path}/file"), None).await;
    assert_eq!(res.json()["code"], "extraction_not_ok");
    let res = call(&c, &app, Method::POST, &format!("{path}/extract"), None).await;
    assert_eq!(res.json()["code"], "not_a_pdf");
    let res = call(&c, &app, Method::DELETE, &path, None).await;
    assert_eq!(res.status, StatusCode::NO_CONTENT);
    assert_eq!(
        call(&c, &app, Method::GET, &path, None).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        call(&c, &app, Method::DELETE, &path, None).await.status,
        StatusCode::NOT_FOUND
    );
    exec(
        &c,
        "UPDATE blobs SET created_at = now() - interval '25 hours'",
    )
    .await;
    let done = gc::collect(&c.db.conn, &c.storage, false)
        .await
        .expect("gc");
    assert_eq!(done.rows, 1);
    assert_eq!(count(&c, "SELECT count(*) FROM blobs").await, 0);
}
