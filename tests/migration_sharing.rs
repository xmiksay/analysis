//! The phase 11 migration rolled back and forth (a binary of its own:
//! `migration.rs` is at the size cap).

#[path = "common/mod.rs"]
mod common;

use analysis::migration::{Migrator, MigratorTrait};
use common::TestDb;
use sea_orm::{ConnectionTrait, Statement};

/// `m20261229_000001_sharing` rolled back drops the grants and follows, the
/// spaces' visibility columns and the cross-space links (the own links stay);
/// applied again, spaces are private and their slugs unique per link key.
#[tokio::test]
async fn sharing_rolls_back() {
    let db = TestDb::new().await;
    let a = common::seed::space(&db.conn, "mig-a").await.id;
    let b = common::seed::space(&db.conn, "mig-b").await.id;
    let from = uuid::Uuid::new_v4();
    db.conn
        .execute_unprepared(&format!(
            "UPDATE spaces SET visibility = 'public', indexable = true WHERE id = '{b}'; \
             INSERT INTO space_grants (publisher_space_id, reader_space_id) VALUES ('{b}', '{a}'); \
             INSERT INTO space_follows (reader_space_id, publisher_space_id) VALUES ('{a}', '{b}'); \
             INSERT INTO analyses (id, space_id, slug, title, body, relevance, impact, confidence) \
               VALUES ('{from}', '{a}', 'x', 'X', 'B', 'normal', 'neutral', 'low'); \
             INSERT INTO links (space_id, from_kind, from_id, to_space, to_kind, to_key) VALUES \
               ('{a}', 'analysis', '{from}', '', 'analysis', 'y'), \
               ('{a}', 'analysis', '{from}', 'mig-b', 'analysis', 'y')"
        ))
        .await
        .expect("rows");
    // A space never grants or follows itself; the space slug shape is checked.
    for bad in [
        format!(
            "INSERT INTO space_grants (publisher_space_id, reader_space_id) VALUES ('{a}', '{a}')"
        ),
        format!(
            "INSERT INTO space_follows (reader_space_id, publisher_space_id) VALUES ('{b}', '{b}')"
        ),
        format!(
            "INSERT INTO links (space_id, from_kind, from_id, to_space, to_kind, to_key) \
             VALUES ('{a}', 'analysis', '{from}', 'Bad!', 'analysis', 'y')"
        ),
    ] {
        assert!(db.conn.execute_unprepared(&bad).await.is_err(), "{bad}");
    }
    // The markdown-only, OHLCV, connector, pinned, skill-version and polarity migrations come after it.
    Migrator::down(&db.conn, Some(7)).await.expect("down");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT to_regclass('space_grants') IS NULL AND to_regclass('space_follows') IS NULL \
               AS gone, (SELECT count(*) FROM links) AS links, \
               (SELECT count(*) FROM information_schema.columns WHERE table_schema = current_schema() \
                 AND table_name = 'spaces' AND column_name = 'visibility') AS columns",
        ))
        .await
        .expect("query")
        .expect("row");
    assert!(row.try_get::<bool>("", "gone").expect("gone"));
    assert_eq!(row.try_get::<i64>("", "links").expect("links"), 1);
    assert_eq!(row.try_get::<i64>("", "columns").expect("columns"), 0);
    Migrator::up(&db.conn, None).await.expect("up again");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT bool_and(visibility = 'private' AND NOT indexable) AS private FROM spaces",
        ))
        .await
        .expect("query")
        .expect("row");
    assert!(row.try_get::<bool>("", "private").expect("private"));
}
