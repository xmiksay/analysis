//! `m20270109_000001_share_news`: `spaces.share_news`, off for the spaces
//! that exist, rolled back and forth.

#[path = "common/mod.rs"]
mod common;

use analysis::migration::{Migrator, MigratorTrait};
use common::TestDb;
use sea_orm::{ConnectionTrait, Statement};

async fn count(db: &TestDb, sql: &str) -> i64 {
    db.conn
        .query_one(Statement::from_string(db.conn.get_database_backend(), sql))
        .await
        .expect("query")
        .expect("row")
        .try_get::<i64>("", "n")
        .expect("n")
}

const COLUMN: &str = "SELECT count(*) AS n FROM information_schema.columns \
     WHERE table_schema = current_schema() AND table_name = 'spaces' \
       AND column_name = 'share_news'";

#[tokio::test]
async fn share_news_rolls_back_and_forth() {
    let db = TestDb::new().await;
    common::seed::space(&db.conn, "mig-news").await;
    db.roll_back_through("m20270109_000001_share_news").await;
    assert_eq!(count(&db, COLUMN).await, 0);

    Migrator::up(&db.conn, None).await.expect("up");
    assert_eq!(count(&db, COLUMN).await, 1);
    let off = "SELECT count(*) AS n FROM spaces WHERE slug = 'mig-news' AND NOT share_news";
    assert_eq!(
        count(&db, off).await,
        1,
        "existing spaces do not share news"
    );
    assert!(
        db.conn
            .execute_unprepared("UPDATE spaces SET share_news = NULL")
            .await
            .is_err(),
        "not null"
    );
}
