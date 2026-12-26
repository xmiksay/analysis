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
use crate::media_store::stored_article;

/// Makes the object `key` `hours` old.
fn age(c: &Ctx, key: &str, hours: u64) {
    let file = std::fs::File::options()
        .write(true)
        .open(c.scratch.0.join(key))
        .expect("object file");
    let then = SystemTime::now() - Duration::from_secs(hours * 3600);
    file.set_modified(then).expect("set mtime");
}

/// A blob object of `bytes` in `space` without a row, `hours` old; its key.
async fn object(c: &Ctx, space: Uuid, bytes: &'static [u8], hours: u64) -> String {
    let key = storage::blob_key(space, &storage::sha256_hex(bytes));
    c.storage
        .put(&key, Bytes::from_static(bytes))
        .await
        .expect("put");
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
    // As the run: the rows it would delete count as gone.
    let want = Collected {
        rows: 1,
        objects: 3,
        young: 1,
        kept: 2,
        other: 1,
        failed: 0,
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
        failed: 0,
    };
    assert_eq!(done, want);
    for key in [&orphan, &unreferenced, &deleted] {
        assert!(!exists(&c, key).await, "{key} deleted");
    }
    for key in [&image, &young, &fresh_row, &"notes".to_string()] {
        assert!(exists(&c, key).await, "{key} kept");
    }
    assert_eq!(c.db.scalar::<i64>("SELECT count(*) FROM blobs").await, 2);
    let stamped = "SELECT count(*) FROM jobs WHERE name = 'gc' AND last_run_at IS NOT NULL";
    assert_eq!(c.db.scalar::<i64>(stamped).await, 1);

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

/// An object the storage fails to delete is counted and kept; the run goes
/// on with the others, releases its claim and completes.
#[tokio::test]
async fn a_failed_delete_does_not_stop_the_run() {
    use std::os::unix::fs::PermissionsExt as _;

    let c = Ctx::new("gc-fail").await;
    let stuck_space = Fixture::new(&c.db.conn, "gc-stuck").await.space.id;
    let stuck = object(&c, stuck_space, b"undeletable", 48).await;
    let orphans = [
        object(&c, c.f.space.id, b"orphan one", 48).await,
        object(&c, c.f.space.id, b"orphan two", 48).await,
    ];
    // A read-only directory: its files cannot be unlinked (not as root).
    let dir = c.scratch.0.join(format!("{stuck_space}/blobs"));
    let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m));
    mode(0o555).expect("read-only directory");
    assert!(
        std::fs::write(dir.join("probe"), b"").is_err(),
        "the directory must be read-only (tests do not run as root)"
    );

    let done = gc::run_now(&c.db.conn, &c.storage, false).await;
    mode(0o755).expect("writable again");
    let done = done.expect("the run completes");
    assert_eq!((done.objects, done.failed, done.kept), (2, 1, 0));
    assert!(exists(&c, &stuck).await, "the undeletable object stays");
    for key in &orphans {
        assert!(!exists(&c, key).await, "{key} deleted");
    }
    // The claim rolled back; the run stamped and released its lease.
    assert_eq!(c.db.scalar::<i64>("SELECT count(*) FROM blobs").await, 0);
    let stamped = "SELECT count(*) FROM jobs WHERE name = 'gc' AND last_run_at IS NOT NULL";
    assert_eq!(c.db.scalar::<i64>(stamped).await, 1);

    // The next run takes it.
    let again = gc::run_now(&c.db.conn, &c.storage, false)
        .await
        .expect("again");
    assert_eq!((again.objects, again.failed), (1, 0));
    assert!(!exists(&c, &stuck).await, "deleted once writable");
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

/// The GC's claim on a key without a row, held across a writer's upload of
/// those bytes: the writer waits for it, then registers its row and writes
/// the object, which is there after both.
#[tokio::test]
async fn a_writer_waits_for_the_gc_claim() {
    use analysis::blobs::repo;
    use sea_orm::TransactionTrait;

    let c = Ctx::new("gc-claim").await;
    let space = c.f.space.id;
    let key = object(&c, space, b"claimed", 48).await;
    let (_, sha) = storage::parse_blob_key(&key).expect("a blob key");

    let gc = c.db.conn.begin().await.expect("begin");
    assert!(repo::claim_orphan(&gc, space, &sha).await.expect("claim"));
    let (db, store) = (c.db.conn.clone(), c.storage.clone());
    let mut writer = tokio::spawn(async move {
        blobs::put(
            &db,
            &store,
            space,
            Bytes::from_static(b"claimed"),
            "text/plain",
        )
        .await
    });
    let waited = tokio::time::timeout(Duration::from_millis(500), &mut writer).await;
    assert!(waited.is_err(), "the writer waits for the claim");
    // What the GC does under its claim, then its rollback.
    c.storage.delete(&key).await.expect("delete");
    gc.rollback().await.expect("release");

    let put = tokio::time::timeout(Duration::from_secs(10), writer)
        .await
        .expect("the writer goes on")
        .expect("join")
        .expect("put");
    assert_eq!(put, sha);
    assert!(
        exists(&c, &key).await,
        "the object is written after the claim"
    );
    let real = format!(
        "SELECT count(*) FROM blobs WHERE sha256 = '{sha}' AND size = 7 \
         AND content_type = 'text/plain' AND created_at > now() - interval '1 minute'"
    );
    assert_eq!(c.db.scalar::<i64>(&real).await, 1);
    let claims = format!(
        "SELECT count(*) FROM blobs WHERE content_type = '{}'",
        repo::GC_CLAIM
    );
    assert_eq!(c.db.scalar::<i64>(&claims).await, 0);
    // A key with a row is never claimed; the run keeps its object.
    assert!(
        !repo::claim_orphan(&c.db.conn, space, &sha)
            .await
            .expect("claim")
    );
    age(&c, &key, 48);
    let done = gc::run_now(&c.db.conn, &c.storage, false)
        .await
        .expect("run");
    assert_eq!((done.objects, done.kept), (0, 1));
    assert!(exists(&c, &key).await);
}

/// A writer's upload of bytes whose row exists sets the row's size and type
/// and makes it young again (the row GC leaves it).
#[tokio::test]
async fn a_put_renews_an_existing_row() {
    let c = Ctx::new("gc-renew-row").await;
    let space = c.f.space.id;
    let key = object(&c, space, b"again", 48).await;
    row(&c, &key, 48).await;
    blobs::put(
        &c.db.conn,
        &c.storage,
        space,
        Bytes::from_static(b"again"),
        "text/plain",
    )
    .await
    .expect("put");
    let renewed = "SELECT count(*) FROM blobs WHERE size = 5 AND content_type = 'text/plain' \
                   AND created_at > now() - interval '1 minute'";
    assert_eq!(c.db.scalar::<i64>(renewed).await, 1);
    let done = gc::run_now(&c.db.conn, &c.storage, false)
        .await
        .expect("run");
    assert_eq!((done.rows, done.objects, done.young), (0, 0, 1));
}

/// The lease is renewed only by its holder (the stored `lease_until`).
#[tokio::test]
async fn only_the_holder_renews_the_lease() {
    use analysis::blobs::repo;

    let c = Ctx::new("gc-renew").await;
    let hour = chrono::Duration::hours(1);
    let held = repo::claim_job(&c.db.conn, "gc", hour, None)
        .await
        .expect("claim")
        .expect("free");
    let other = held - chrono::Duration::seconds(1);
    let lost = repo::renew_job(&c.db.conn, "gc", other, hour)
        .await
        .expect("renew");
    assert_eq!(lost, None);
    let renewed = repo::renew_job(&c.db.conn, "gc", held, chrono::Duration::hours(2))
        .await
        .expect("renew")
        .expect("held");
    assert!(renewed > held);
}
