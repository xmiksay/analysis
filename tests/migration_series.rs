//! The phase 10 migration rolled back and forth (a binary of its own:
//! `migration.rs` is at the size cap).

#[path = "common/mod.rs"]
mod common;

use analysis::migration::{Migrator, MigratorTrait};
use common::TestDb;
use sea_orm::{ConnectionTrait, Statement};

/// `m20261228_000001_series` rolled back drops the series with their points
/// and topic links; topics stay.
#[tokio::test]
async fn series_roll_back() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig-series")
        .await
        .space
        .id;
    let (series, topic) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO topics (id, space_id, slug, title) VALUES ('{topic}', '{space}', 't', 'T'); \
             INSERT INTO series (id, space_id, slug, name, point_count) \
               VALUES ('{series}', '{space}', 's', 'S', 1); \
             INSERT INTO series_topics (space_id, series_id, topic_id) VALUES ('{space}', '{series}', '{topic}'); \
             INSERT INTO series_points (space_id, series_id, ts, value) \
               VALUES ('{space}', '{series}', '2026-01-01', 1.5)"
        ))
        .await
        .expect("a series");
    // Non-finite values are refused by the table itself.
    for bad in ["'NaN'", "'Infinity'", "'-Infinity'"] {
        let res = db
            .conn
            .execute_unprepared(&format!(
                "INSERT INTO series_points (space_id, series_id, ts, value) \
                 VALUES ('{space}', '{series}', '2026-01-02', {bad}::float8)"
            ))
            .await;
        assert!(res.is_err(), "{bad} stored");
    }
    Migrator::down(&db.conn, Some(2)).await.expect("down");
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT to_regclass('series') IS NULL AND to_regclass('series_points') IS NULL AS gone, \
               (SELECT count(*) FROM topics) AS topics",
        ))
        .await
        .expect("query")
        .expect("row");
    assert!(row.try_get::<bool>("", "gone").expect("gone"));
    assert_eq!(row.try_get::<i64>("", "topics").expect("topics"), 1);
    Migrator::up(&db.conn, None).await.expect("up again");
}
