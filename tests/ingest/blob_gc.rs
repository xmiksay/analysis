//! The blob GC over an `fs` storage: object ages injected through the
//! files' modification times, row ages through `created_at`.

use std::time::{Duration, SystemTime};

use analysis::blobs::gc::{self, Collected};
use analysis::blobs::service as blobs;
use analysis::storage;
use bytes::Bytes;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use crate::Ctx;
use crate::common::seed::Fixture;
use crate::media_pages::PNG;
use crate::media_store::{count, stored_article};

/// Makes the object `key` `hours` old.
fn age(c: &Ctx, key: &str, hours: u64) {
    let file = std::fs::File::options()
        .write(true)
        .open(c.scratch.0.join(key))
        .expect("object file");
    let then = SystemTime::now() - Duration::from_secs(hours * 3600);
    file.set_modified(then).expect("set mtime");
}

/// A blob object of `bytes` in `space`, `hours` old; its key.
async fn object(c: &Ctx, space: Uuid, bytes: &'static [u8], hours: u64) -> String {
    let sha = blobs::put(&c.storage, space, Bytes::from_static(bytes))
        .await
        .expect("put");
    let key = storage::blob_key(space, &sha);
    age(c, &key, hours);
    key
}

/// A `blobs` row of `key`, `hours` old, referenced by nothing.
async fn row(c: &Ctx, key: &str, hours: u64) {
    let (space, sha) = storage::parse_blob_key(key).expect("a blob key");
    c.db.conn
        .execute_unprepared(&format!(
            "INSERT INTO blobs (space_id, sha256, size, content_type, created_at) VALUES \
             ('{space}', '{sha}', 1, 'image/png', now() - interval '{hours} hours')"
        ))
        .await
        .expect("blob row");
}

async fn exists(c: &Ctx, key: &str) -> bool {
    match c.storage.get(key).await {
        Ok(_) => true,
        Err(storage::Error::NotFound) => false,
        Err(e) => panic!("{key}: {e}"),
    }
}

#[tokio::test]
async fn gc_deletes_what_nothing_references_once_old() {
    let c = Ctx::new("gc-run").await;
    let space = c.f.space.id;
    stored_article(&c).await;
    let image = storage::blob_key(space, &storage::sha256_hex(PNG));
    age(&c, &image, 48);
    c.db.conn
        .execute_unprepared("UPDATE blobs SET created_at = now() - interval '48 hours'")
        .await
        .expect("age the image's row");

    let orphan = object(&c, space, b"orphan", 48).await;
    let young = object(&c, space, b"young", 1).await;
    let unreferenced = object(&c, space, b"unreferenced", 48).await;
    row(&c, &unreferenced, 48).await;
    let fresh_row = object(&c, space, b"fresh row", 48).await;
    row(&c, &fresh_row, 1).await;
    std::fs::write(c.scratch.0.join("notes"), b"not a blob").expect("other object");
    age(&c, "notes", 48);
    let gone = Fixture::new(&c.db.conn, "gc-gone").await.space.id;
    let deleted = object(&c, gone, b"of a deleted space", 48).await;
    row(&c, &deleted, 48).await;
    c.db.conn
        .execute_unprepared(&format!("DELETE FROM spaces WHERE id = '{gone}'"))
        .await
        .expect("delete the space");

    let dry = gc::run_now(&c.db.conn, &c.storage, true)
        .await
        .expect("dry run");
    let want = Collected {
        rows: 1,
        objects: 2,
        young: 1,
        kept: 3,
        other: 1,
    };
    assert_eq!(dry, want);
    for key in [&orphan, &unreferenced, &deleted] {
        assert!(exists(&c, key).await, "dry: {key} kept");
    }

    let done = gc::run_now(&c.db.conn, &c.storage, false)
        .await
        .expect("run");
    let want = Collected {
        rows: 1,
        objects: 3,
        young: 1,
        kept: 2,
        other: 1,
    };
    assert_eq!(done, want);
    for key in [&orphan, &unreferenced, &deleted] {
        assert!(!exists(&c, key).await, "{key} deleted");
    }
    for key in [&image, &young, &fresh_row, &"notes".to_string()] {
        assert!(exists(&c, key).await, "{key} kept");
    }
    assert_eq!(count(&c, "SELECT count(*) FROM blobs").await, 2);
    let stamped = "SELECT count(*) FROM jobs WHERE name = 'gc' AND last_run_at IS NOT NULL";
    assert_eq!(count(&c, stamped).await, 1);

    // Nothing left: a second run deletes nothing.
    let again = gc::run_now(&c.db.conn, &c.storage, false)
        .await
        .expect("again");
    assert_eq!((again.rows, again.objects), (0, 0));
}

#[tokio::test]
async fn one_run_at_a_time() {
    let c = Ctx::new("gc-lease").await;
    c.db.conn
        .execute_unprepared(
            "INSERT INTO jobs (name, lease_until) VALUES ('gc', now() + interval '1 hour')",
        )
        .await
        .expect("a held lease");
    let err = gc::run_now(&c.db.conn, &c.storage, false)
        .await
        .expect_err("leased elsewhere");
    assert!(err.to_string().contains("lease"), "{err}");
    // A dry run takes no lease.
    gc::run_now(&c.db.conn, &c.storage, true)
        .await
        .expect("dry run");
    c.db.conn
        .execute_unprepared("UPDATE jobs SET lease_until = now() - interval '1 second'")
        .await
        .expect("the lease ran out");
    gc::run_now(&c.db.conn, &c.storage, false)
        .await
        .expect("run");
}

/// A row a writer holds ([`blobs::keep`] in an open transaction) is skipped,
/// not waited for, and keeps its object.
#[tokio::test]
async fn rows_held_by_a_writer_are_skipped() {
    use sea_orm::TransactionTrait;

    let c = Ctx::new("gc-held").await;
    let key = object(&c, c.f.space.id, b"held", 48).await;
    row(&c, &key, 48).await;
    let (space, sha) = storage::parse_blob_key(&key).expect("a blob key");
    let txn = c.db.conn.begin().await.expect("begin");
    blobs::keep(&txn, space, &sha, 4, "image/png")
        .await
        .expect("keep");
    let run = gc::run_now(&c.db.conn, &c.storage, false);
    let done = tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("the gc does not wait for the writer")
        .expect("run");
    assert_eq!((done.rows, done.objects, done.kept), (0, 0, 1));
    txn.rollback().await.expect("rollback");
    let done = gc::run_now(&c.db.conn, &c.storage, false)
        .await
        .expect("run");
    assert_eq!((done.rows, done.objects), (1, 1));
    assert!(!exists(&c, &key).await);
}
