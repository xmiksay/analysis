mod common;

use std::time::Duration;

use analysis::migration::{
    self, DbErr, MigrationName, MigrationTrait, Migrator, MigratorTrait, SchemaManager, async_trait,
};
use common::TestDb;
use sea_orm::{ConnectionTrait, Statement};

#[tokio::test]
async fn unaccent_is_available_in_public() {
    let db = TestDb::new().await;
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT public.unaccent('Příliš žluťoučký kůň') AS t",
        ))
        .await
        .expect("query")
        .expect("one row");
    let t: String = row.try_get("", "t").expect("text column");
    assert_eq!(t, "Prilis zlutoucky kun");
}

#[tokio::test]
async fn migrations_are_idempotent() {
    let db = TestDb::new().await;
    Migrator::up(&db.conn, None).await.expect("second run");
    let pending = Migrator::get_pending_migrations(&db.conn)
        .await
        .expect("pending");
    assert!(pending.is_empty());
}

/// Holds the migration lock of `db`'s schema on a session of its own.
async fn hold_migration_lock(db: &TestDb) -> sea_orm::DatabaseConnection {
    let mut opts = db.connect_options();
    opts.max_connections(1);
    let conn = sea_orm::Database::connect(opts).await.expect("connect");
    conn.execute_unprepared(
        "SELECT pg_advisory_lock(hashtext('analysis:migrate:' || current_schema()))",
    )
    .await
    .expect("take the lock");
    conn
}

#[tokio::test]
async fn migrations_wait_for_the_schema_lock() {
    let db = TestDb::new().await;
    let holder = hold_migration_lock(&db).await;

    let run = tokio::spawn(migration::up_locked(db.connect_options()));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!run.is_finished(), "migrations ran while the lock was held");

    holder.close().await.expect("release the lock");
    tokio::time::timeout(Duration::from_secs(10), run)
        .await
        .expect("migrations finish once the lock is free")
        .expect("task")
        .expect("migrations");
}

/// A run waits for the lock at most its lock timeout, then fails naming it.
#[tokio::test]
async fn a_held_lock_times_out() {
    let db = TestDb::new().await;
    let _holder = hold_migration_lock(&db).await;
    let err = tokio::time::timeout(
        Duration::from_secs(10),
        migration::up_locked_with::<Migrator>(db.connect_options(), Duration::from_millis(200)),
    )
    .await
    .expect("the lock wait is bounded")
    .expect_err("the lock stays held");
    let msg = format!("{err:#}");
    assert!(msg.contains("another migration run"), "{msg}");
    assert!(msg.contains("lock timeout"), "{msg}");
}

#[tokio::test]
async fn other_schemas_do_not_wait() {
    let (a, b) = (TestDb::new().await, TestDb::new().await);
    let _holder = hold_migration_lock(&a).await;
    tokio::time::timeout(
        Duration::from_secs(10),
        migration::up_locked(b.connect_options()),
    )
    .await
    .expect("another schema's lock must not block")
    .expect("migrations");
}

/// Two runs racing on a fresh schema both succeed: the second waits for the
/// first's transaction, then finds nothing pending.
#[tokio::test]
async fn concurrent_runs_apply_each_migration_once() {
    let db = TestDb::empty().await;
    let (a, b) = tokio::join!(
        migration::up_locked(db.connect_options()),
        migration::up_locked(db.connect_options()),
    );
    a.expect("first run");
    b.expect("second run");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT count(*) AS n, count(DISTINCT version) AS d FROM seaql_migrations",
        ))
        .await
        .expect("query")
        .expect("row");
    let n: i64 = row.try_get("", "n").expect("count");
    let d: i64 = row.try_get("", "d").expect("distinct");
    let all = i64::try_from(Migrator::migrations().len()).expect("small");
    assert_eq!((n, d), (all, all));
}

struct Fail;

impl MigrationName for Fail {
    fn name(&self) -> &str {
        "m29991231_000001_fail"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Fail {
    async fn up(&self, _: &SchemaManager) -> Result<(), DbErr> {
        Err(DbErr::Migration("injected failure".into()))
    }
}

/// Every real migration, then one that fails.
struct Broken;

#[async_trait::async_trait]
impl MigratorTrait for Broken {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        let mut all = Migrator::migrations();
        all.push(Box::new(Fail));
        all
    }
}

/// A run is one transaction: when its last migration fails, the earlier ones
/// and every `seaql_migrations` row (the table too) roll back with it.
#[tokio::test]
async fn a_failed_run_leaves_no_trace() {
    let db = TestDb::empty().await;
    let err = migration::up_locked_with::<Broken>(db.connect_options(), migration::LOCK_TIMEOUT)
        .await
        .expect_err("the injected migration fails");
    assert!(format!("{err:#}").contains("injected failure"), "{err:#}");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT count(*) AS n FROM pg_class c JOIN pg_namespace s ON s.oid = c.relnamespace \
             WHERE s.nspname = current_schema()",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(row.try_get::<i64>("", "n").expect("count"), 0);

    migration::up_locked(db.connect_options())
        .await
        .expect("the real migrations still apply");
}

/// The domain, ingest, sources, MCP, media, links, blobs, attachments,
/// shares, series, sharing, markdown-only, OHLCV, connector, pinned, skill-version and polarity migrations'
/// `down()` undo them completely: they apply again.
#[tokio::test]
async fn domain_migrations_roll_back() {
    let db = TestDb::new().await;
    Migrator::down(&db.conn, Some(17)).await.expect("down");
    let pending = Migrator::get_pending_migrations(&db.conn)
        .await
        .expect("pending");
    assert_eq!(pending.len(), 17);
    Migrator::up(&db.conn, None).await.expect("up again");
}

/// `m20261221_000001_sources` keeps the space defaults of `source_relevance`
/// as `sources` (the fetch settings at their defaults) and drops the topic
/// overrides; `down()` restores the relevance rows.
#[tokio::test]
async fn source_relevance_rows_become_sources() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig").await.space.id;
    // Back to before the sources migration (the MCP, media, links, blobs, attachments,
    // shares, series, sharing, markdown-only, OHLCV, connector, pinned, skill-version and polarity ones come after it).
    Migrator::down(&db.conn, Some(15)).await.expect("down");
    let topic = uuid::Uuid::new_v4();
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO source_relevance (space_id, domain, relevance, updated_at) VALUES \
               ('{space}', 'hn.cz', 'high', '2026-01-02T03:04:05Z'), \
               ('{space}', 'spam.cz', 'ignore', now()); \
             INSERT INTO topics (id, space_id, slug, title) VALUES ('{topic}', '{space}', 't', 'T'); \
             INSERT INTO topic_source_relevance (space_id, topic_id, domain, relevance) \
               VALUES ('{space}', '{topic}', 'hn.cz', 'low')"
        ))
        .await
        .expect("seed phase 3 rows");
    Migrator::up(&db.conn, None).await.expect("up");

    let rows = db
        .conn
        .query_all(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT domain, relevance, fetch_articles, try_md_variant, cardinality(include) AS inc, \
               user_agent IS NULL AS no_ua, created_at = updated_at AS same \
             FROM sources ORDER BY domain",
        ))
        .await
        .expect("sources");
    let got: Vec<(String, String, bool, bool, i32, bool, bool)> = rows
        .iter()
        .map(|r| {
            (
                r.try_get("", "domain").expect("domain"),
                r.try_get("", "relevance").expect("relevance"),
                r.try_get("", "fetch_articles").expect("fetch"),
                r.try_get("", "try_md_variant").expect("md"),
                r.try_get("", "inc").expect("include"),
                r.try_get("", "no_ua").expect("ua"),
                r.try_get("", "same").expect("stamps"),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("hn.cz".into(), "high".into(), true, false, 0, true, true),
            (
                "spam.cz".into(),
                "ignore".into(),
                true,
                false,
                0,
                true,
                true
            ),
        ]
    );
    let overrides = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT to_regclass('topic_source_relevance') IS NULL AS gone",
        ))
        .await
        .expect("query")
        .expect("row");
    assert!(overrides.try_get::<bool>("", "gone").expect("gone"));

    Migrator::down(&db.conn, Some(15))
        .await
        .expect("down again");
    let back = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT count(*) AS n FROM source_relevance",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(back.try_get::<i64>("", "n").expect("count"), 2);
}

/// `m20261225_000001_blobs` rolled back turns `store` sources into `proxy`
/// ones (the value no longer exists).
#[tokio::test]
async fn store_sources_become_proxy_on_rollback() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig-blobs")
        .await
        .space
        .id;
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO sources (space_id, domain, relevance, images) \
             VALUES ('{space}', 'a.cz', 'normal', 'store')"
        ))
        .await
        .expect("a store source");
    // The attachments, shares, series, sharing, markdown-only, OHLCV, connector, pinned, skill-version and polarity migrations come after it.
    Migrator::down(&db.conn, Some(11)).await.expect("down");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT images FROM sources",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(
        row.try_get::<String>("", "images").expect("images"),
        "proxy"
    );
    Migrator::up(&db.conn, None).await.expect("up again");
}

/// `m20261226_000001_attachments` rolled back: news of a PDF article keep
/// their text without the `pdf` source, attachment links are gone.
#[tokio::test]
async fn pdf_articles_lose_their_source_on_rollback() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig-att")
        .await
        .space
        .id;
    let (news, att) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO news (id, space_id, url, canonical_url, domain, title, status, \
               article_markdown, article_status, article_source) \
             VALUES ('{news}', '{space}', 'https://a.cz/x.pdf', 'https://a.cz/x.pdf', 'a.cz', \
               'X', 'new', 'text', 'ok', 'pdf'); \
             INSERT INTO links (space_id, from_kind, from_id, to_kind, to_key) \
             VALUES ('{space}', 'news', '{news}', 'attachment', '{att}')"
        ))
        .await
        .expect("a PDF article");
    // The shares, series, sharing, markdown-only, OHLCV, connector, pinned, skill-version and polarity migrations come after it.
    Migrator::down(&db.conn, Some(10)).await.expect("down");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT article_source, article_markdown, \
               (SELECT count(*) FROM links) AS links FROM news",
        ))
        .await
        .expect("query")
        .expect("row");
    let source: Option<String> = row.try_get("", "article_source").expect("source");
    assert_eq!(source, None);
    assert_eq!(
        row.try_get::<String>("", "article_markdown").expect("md"),
        "text"
    );
    assert_eq!(row.try_get::<i64>("", "links").expect("links"), 0);
    Migrator::up(&db.conn, None).await.expect("up again");
}

/// `m20261227_000001_shares` rolled back drops the shares with their images
/// and documents; the blobs stay for the GC.
#[tokio::test]
async fn shares_roll_back() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig-shares")
        .await
        .space
        .id;
    let (share, sha) = (uuid::Uuid::new_v4(), "a".repeat(64));
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO blobs (space_id, sha256, size, content_type) \
               VALUES ('{space}', '{sha}', 1, 'image/png'); \
             INSERT INTO shares (id, space_id, token, kind, origin, title, markdown, created_by_label) \
               VALUES ('{share}', '{space}', '{}', 'analysis', 'a', 'A', 'x', 'seed'); \
             INSERT INTO share_images (space_id, share_id, sha256) VALUES ('{space}', '{share}', '{sha}'); \
             INSERT INTO share_documents (space_id, share_id, format, sha256) \
               VALUES ('{space}', '{share}', 'pdf', '{sha}')",
            "t".repeat(43)
        ))
        .await
        .expect("a share");
    // The series, sharing, markdown-only, OHLCV, connector, pinned, skill-version and polarity migrations come after it.
    Migrator::down(&db.conn, Some(9)).await.expect("down");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT to_regclass('shares') IS NULL AS gone, (SELECT count(*) FROM blobs) AS blobs",
        ))
        .await
        .expect("query")
        .expect("row");
    assert!(row.try_get::<bool>("", "gone").expect("gone"));
    assert_eq!(row.try_get::<i64>("", "blobs").expect("blobs"), 1);
    Migrator::up(&db.conn, None).await.expect("up again");
}
