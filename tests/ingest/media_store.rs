//! `images: store`: article images queued at registration, downloaded once
//! by the store worker into the blob storage, served from it with an `ETag`;
//! refused images recorded as failed; without a storage, the proxy.

use std::sync::atomic::Ordering;

use analysis::media::store;
use analysis::storage::{self, Storage};
use axum::Router;
use axum::http::{Method, StatusCode};
use sea_orm::{ConnectionTrait, Statement};
use serde_json::{Value, json};

use crate::Ctx;
use crate::common::TestResponse;
use crate::common::request::req;
use crate::media_pages::PNG;
use crate::sites::{queue, settings};

/// `(file name, store_status, store_error, blob_sha256)` of a media row.
pub type Row = (String, Option<String>, Option<String>, Option<String>);

/// Every media row, by URL.
pub async fn rows(c: &Ctx) -> Vec<Row> {
    let rows =
        c.db.conn
            .query_all(Statement::from_string(
                c.db.conn.get_database_backend(),
                "SELECT url, store_status, store_error, blob_sha256 FROM media ORDER BY url",
            ))
            .await
            .expect("media rows");
    rows.iter()
        .map(|r| {
            let url: String = r.try_get("", "url").expect("url");
            let name = url.rsplit('/').next().unwrap_or_default().to_string();
            (
                name,
                r.try_get("", "store_status").expect("status"),
                r.try_get("", "store_error").expect("error"),
                r.try_get("", "blob_sha256").expect("sha"),
            )
        })
        .collect()
}

pub async fn count(c: &Ctx, sql: &str) -> i64 {
    let row =
        c.db.conn
            .query_one(Statement::from_string(
                c.db.conn.get_database_backend(),
                sql,
            ))
            .await
            .expect("query")
            .expect("one row");
    row.try_get_by_index(0).expect("count")
}

/// The `/api/media/{key}` of the image `alt` in the news item's article.
async fn image_path(c: &Ctx, id: &str, alt: &str) -> String {
    let n: Value = c.json(&format!("/api/news/{id}")).await;
    let md = n["article_markdown"].as_str().unwrap_or_default();
    let start = md
        .find(&format!("![{alt}](/api/media/"))
        .unwrap_or_else(|| panic!("no image {alt}: {md}"));
    let rest = &md[start + alt.len() + 4..];
    rest[..rest.find(')').expect("end")].to_string()
}

async fn get(c: &Ctx, app: &Router, path: &str, etag: Option<&str>) -> TestResponse {
    let mut r = req(Method::GET, &c.f.host(), path).session(&c.f.viewer.session);
    if let Some(tag) = etag {
        r = r.header("if-none-match", tag);
    }
    r.send(app).await
}

/// Runs the store worker until nothing is pending.
pub async fn store_all(c: &Ctx, storage: &Storage) -> usize {
    let mut total = 0;
    loop {
        let n = store::store_due(&c.db.conn, &c.fetcher, storage)
            .await
            .expect("store round");
        if n == 0 {
            return total;
        }
        total += n;
    }
}

fn hits(c: &Ctx) -> u32 {
    c.srv.knobs.image_hits.load(Ordering::Relaxed)
}

/// An article of a `store` source with its images stored; its id.
pub async fn stored_article(c: &Ctx) -> String {
    settings(c, "localhost", json!({"images": "store"})).await;
    let id = queue(c, &format!("{}/img/article", c.srv.local), "Pics").await;
    assert_eq!(c.fetch_articles().await, 1);
    assert_eq!(store_all(c, &c.storage).await, 6);
    id
}

#[tokio::test]
async fn store_sources_serve_their_images_from_the_storage() {
    let c = Ctx::new("store").await;
    settings(&c, "localhost", json!({"images": "store"})).await;
    let id = queue(&c, &format!("{}/img/article", c.srv.local), "Pics").await;
    c.fetch_articles().await;
    let queued = rows(&c).await;
    assert_eq!(queued.len(), 6);
    assert!(
        queued.iter().all(|r| r.1.as_deref() == Some("pending")),
        "{queued:?}"
    );

    assert_eq!(store_all(&c, &c.storage).await, 6);
    let sha = storage::sha256_hex(PNG);
    let by_name =
        |name: &str, rows: &[Row]| rows.iter().find(|r| r.0 == name).cloned().expect(name);
    let done = rows(&c).await;
    // The same bytes behind three URLs: one blob.
    for name in ["dot.png", "plain", "moved.png"] {
        let r = by_name(name, &done);
        assert_eq!(
            (r.1.as_deref(), r.3.as_deref()),
            (Some("stored"), Some(&*sha)),
            "{name}"
        );
    }
    for (name, why) in [
        ("pic.svg", "not a raster image"),
        ("page.png", "not a raster image"),
        ("big.png", "response larger than 5 MiB"),
    ] {
        let r = by_name(name, &done);
        assert_eq!(
            (r.1.as_deref(), r.2.as_deref(), r.3),
            (Some("failed"), Some(why), None)
        );
    }
    assert_eq!(count(&c, "SELECT count(*) FROM blobs").await, 1);
    let key = storage::blob_key(c.f.space.id, &sha);
    assert_eq!(c.storage.get(&key).await.expect("object").as_ref(), PNG);

    // Served from the storage: no upstream request, an ETag, longer caching.
    let app = c.app_stored();
    let dot = image_path(&c, &id, "Dot").await;
    let before = hits(&c);
    let res = get(&c, &app, &dot, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.body, PNG);
    let etag = format!("\"{sha}\"");
    assert_eq!(res.header("etag"), etag);
    assert_eq!(res.header("cache-control"), "private, max-age=604800");
    assert_eq!(res.header("content-type"), "image/png");
    assert_eq!(res.header("x-content-type-options"), "nosniff");
    let res = get(&c, &app, &dot, None).await;
    assert_eq!(res.status, StatusCode::OK);
    let res = get(&c, &app, &dot, Some(&etag)).await;
    assert_eq!(res.status, StatusCode::NOT_MODIFIED);
    assert_eq!(res.header("etag"), etag);
    assert!(res.body.is_empty());
    let res = get(&c, &app, &dot, Some("*")).await;
    assert_eq!(
        res.status,
        StatusCode::NOT_MODIFIED,
        "`*` matches a stored blob"
    );
    assert_eq!(hits(&c), before, "never fetched upstream");

    // A refused image is not stored; the proxy fallback refuses it as well.
    let res = get(&c, &app, &image_path(&c, &id, "Svg").await, None).await;
    assert_eq!(res.status, StatusCode::BAD_GATEWAY, "{}", res.text());
    assert_eq!(res.json(), json!({"code": "media_unavailable"}));

    // A missing object: served through the proxy, queued and stored again.
    c.storage.delete(&key).await.expect("delete");
    let res = get(&c, &app, &dot, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.header("etag"), "");
    assert_eq!(res.header("cache-control"), "private, max-age=86400");
    assert_eq!(hits(&c), before + 1);
    assert_eq!(
        by_name("dot.png", &rows(&c).await).1.as_deref(),
        Some("pending")
    );
    assert_eq!(store_all(&c, &c.storage).await, 1);
    assert_eq!(
        c.storage.get(&key).await.expect("stored again").as_ref(),
        PNG
    );
}

/// A storage failure ends the round: no download per queued image while
/// it is down; the claimed rows wait for their lease, the rest stay queued.
#[tokio::test]
async fn a_failing_storage_ends_the_round() {
    let c = Ctx::new("store-down").await;
    settings(&c, "localhost", json!({"images": "store"})).await;
    queue(&c, &format!("{}/img/article", c.srv.local), "Pics").await;
    c.fetch_articles().await;
    let dir = c.scratch.0.join("down");
    let broken = Storage::local(&dir).expect("fs storage");
    // Its directory replaced by a file: every write fails.
    std::fs::remove_dir(&dir).expect("remove");
    std::fs::write(&dir, b"").expect("a file");
    let claimed = store::store_due(&c.db.conn, &c.fetcher, &broken)
        .await
        .expect("store round");
    assert!(claimed < 6, "stopped early: {claimed}");
    let pending = rows(&c)
        .await
        .into_iter()
        .filter(|r| r.1.as_deref() == Some("pending"))
        .count();
    assert!(pending >= 1, "the failed one waits for its lease");
}

#[tokio::test]
async fn without_a_storage_store_is_proxy() {
    let c = Ctx::new("store-none").await;
    let id = stored_article(&c).await;
    // `c.app` has no storage: the stored blob is not used.
    let before = hits(&c);
    let res = get(&c, &c.app, &image_path(&c, &id, "Dot").await, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    assert_eq!(res.header("etag"), "");
    assert_eq!(res.header("cache-control"), "private, max-age=86400");
    assert_eq!(hits(&c), before + 1);
}

#[tokio::test]
async fn switching_to_store_queues_registered_and_failed_images() {
    let c = Ctx::new("store-switch").await;
    let id = queue(&c, &format!("{}/img/article", c.srv.local), "Pics").await;
    c.fetch_articles().await;
    assert!(
        rows(&c).await.iter().all(|r| r.1.is_none()),
        "proxy: not queued"
    );
    assert_eq!(store_all(&c, &c.storage).await, 0);

    settings(&c, "localhost", json!({"images": "store"})).await;
    let refetch = format!("/api/news/{id}/refetch");
    let res = c.call(Method::POST, &refetch, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    c.fetch_articles().await;
    assert!(
        rows(&c)
            .await
            .iter()
            .all(|r| r.1.as_deref() == Some("pending"))
    );
    assert_eq!(store_all(&c, &c.storage).await, 6);
    let failed = |rows: &[Row]| {
        rows.iter()
            .filter(|r| r.1.as_deref() == Some("failed"))
            .count()
    };
    assert_eq!(failed(&rows(&c).await), 3);

    // Registering again retries the failed ones, never the stored ones.
    let res = c.call(Method::POST, &refetch, None).await;
    assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    c.fetch_articles().await;
    assert_eq!(store_all(&c, &c.storage).await, 3);
    assert_eq!(failed(&rows(&c).await), 3);
    assert_eq!(count(&c, "SELECT count(*) FROM blobs").await, 1);
}
