//! `m20270107_000001_feed_tokens`: the table's checks, its member foreign key
//! (same space, cascading with the user), rolled back and forth.

#[path = "common/mod.rs"]
mod common;

use analysis::migration::{Migrator, MigratorTrait};
use common::TestDb;
use sea_orm::{ConnectionTrait, Statement};
use uuid::Uuid;

async fn count(db: &TestDb, sql: &str) -> i64 {
    db.conn
        .query_one(Statement::from_string(db.conn.get_database_backend(), sql))
        .await
        .expect("query")
        .expect("row")
        .try_get::<i64>("", "n")
        .expect("n")
}

#[tokio::test]
async fn feed_tokens_roll_back_and_forth() {
    let db = TestDb::new().await;
    let space = common::seed::space(&db.conn, "mig-feeds").await.id;
    let other = common::seed::space(&db.conn, "mig-feeds-b").await.id;
    let member = common::seed::user(&db.conn, space, "m@x.cz", None).await.id;
    let stranger = common::seed::user(&db.conn, other, "s@x.cz", None).await.id;
    let insert = |space: Uuid, user: Uuid, name: &str, prefix: &str| {
        format!(
            "INSERT INTO feed_tokens (id, space_id, user_id, name, prefix, token_digest) \
             VALUES ('{}', '{space}', '{user}', '{name}', '{prefix}', '\\x{prefix}')",
            Uuid::new_v4()
        )
    };
    db.conn
        .execute_unprepared(&insert(space, member, "reader", "aa"))
        .await
        .expect("a token");
    for bad in [
        insert(space, member, "", "bb"),
        insert(space, member, &"n".repeat(101), "bb"),
        insert(space, member, "dup", "aa"),
        // A user of another space.
        insert(space, stranger, "x", "cc"),
    ] {
        assert!(db.conn.execute_unprepared(&bad).await.is_err(), "{bad}");
    }
    db.conn
        .execute_unprepared(&format!("DELETE FROM users WHERE id = '{member}'"))
        .await
        .expect("remove the member");
    assert_eq!(
        count(&db, "SELECT count(*) AS n FROM feed_tokens").await,
        0,
        "gone with the member"
    );

    db.roll_back_through("m20270107_000001_feed_tokens").await;
    assert_eq!(
        count(
            &db,
            "SELECT count(*) AS n FROM pg_class WHERE relname = 'feed_tokens' \
             AND relnamespace = current_schema()::regnamespace"
        )
        .await,
        0
    );
    Migrator::up(&db.conn, None).await.expect("up again");
    assert_eq!(count(&db, "SELECT count(*) AS n FROM feed_tokens").await, 0);
}
