mod common;

use analysis::migration::{Migrator, MigratorTrait};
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
