mod common;

use std::time::Duration;

use analysis::migration::{self, Migrator, MigratorTrait};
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

/// The domain and ingest migrations' `down()` undo them completely: they apply again.
#[tokio::test]
async fn domain_migrations_roll_back() {
    let db = TestDb::new().await;
    Migrator::down(&db.conn, Some(2)).await.expect("down");
    let pending = Migrator::get_pending_migrations(&db.conn)
        .await
        .expect("pending");
    assert_eq!(pending.len(), 2);
    Migrator::up(&db.conn, None).await.expect("up again");
}
