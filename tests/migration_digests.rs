//! `m20270106_000001_digests`: the table's checks and its link rows (which
//! cascade with a digest), rolled back and forth.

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
async fn digests_roll_back_and_forth() {
    let db = TestDb::new().await;
    let space = common::seed::space(&db.conn, "mig-digests").await.id;
    let (digest, analysis) = (Uuid::new_v4(), Uuid::new_v4());
    let insert = |id: Uuid, run: &str, title: &str, summary: &str, pages: &str| {
        format!(
            "INSERT INTO digests (id, space_id, run, title, summary, body, pages, markets) \
             VALUES ('{id}', '{space}', '{run}', E'{title}', '{summary}', 'B', '{pages}', '{{}}')"
        )
    };
    db.conn
        .execute_unprepared(&insert(digest, "2026-12-25T06:00:00Z", "T", "S", "[]"))
        .await
        .expect("a digest");
    for bad in [
        insert(Uuid::new_v4(), "2026-12-25T06:00:00Z", "T", "", "[]"),
        insert(Uuid::new_v4(), "2026-12-26T06:00:00Z", "a\\nb", "", "[]"),
        insert(Uuid::new_v4(), "2026-12-26T06:00:00Z", "", "", "[]"),
        insert(
            Uuid::new_v4(),
            "2026-12-26T06:00:00Z",
            "T",
            &"s".repeat(301),
            "[]",
        ),
        insert(Uuid::new_v4(), "2026-12-26T06:00:00Z", "T", "", "{}"),
    ] {
        assert!(db.conn.execute_unprepared(&bad).await.is_err(), "{bad}");
    }
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO topics (id, space_id, slug, title) VALUES ('{analysis}', '{space}', 't', 'T'); \
             INSERT INTO analyses (id, space_id, slug, title, body, relevance, impact, confidence) \
               VALUES ('{analysis}', '{space}', 'a', 'A', 'B', 'low', 'mixed', 'low'); \
             INSERT INTO links (space_id, from_kind, from_id, to_kind, to_key) VALUES \
               ('{space}', 'digest', '{digest}', 'series', 's'), \
               ('{space}', 'digest', '{digest}', 'analysis', 'a'), \
               ('{space}', 'analysis', '{analysis}', 'digest', '2026-12-25T06:00:00Z'), \
               ('{space}', 'analysis', '{analysis}', 'topic', 't')"
        ))
        .await
        .expect("links");
    // A digest's link rows go with it.
    let other = Uuid::new_v4();
    db.conn
        .execute_unprepared(&format!(
            "{}; INSERT INTO links (space_id, from_kind, from_id, to_kind, to_key) \
             VALUES ('{space}', 'digest', '{other}', 'analysis', 'a'); \
             DELETE FROM digests WHERE id = '{other}'",
            insert(other, "2026-12-27T06:00:00Z", "T", "", "[]")
        ))
        .await
        .expect("a second digest, deleted");
    assert_eq!(
        count(
            &db,
            &format!("SELECT count(*) AS n FROM links WHERE from_id = '{other}'")
        )
        .await,
        0
    );

    db.roll_back_through("m20270106_000001_digests").await;
    assert_eq!(
        count(
            &db,
            "SELECT count(*) AS n FROM pg_class WHERE relname = 'digests' \
             AND relnamespace = current_schema()::regnamespace"
        )
        .await,
        0
    );
    assert_eq!(
        count(&db, "SELECT count(*) AS n FROM links").await,
        1,
        "only the analysis → topic link stays"
    );
    let digest_link = format!(
        "INSERT INTO links (space_id, from_kind, from_id, to_kind, to_key) \
         VALUES ('{space}', 'digest', '{digest}', 'analysis', 'a')"
    );
    assert!(db.conn.execute_unprepared(&digest_link).await.is_err());
    Migrator::up(&db.conn, None).await.expect("up again");
    assert_eq!(count(&db, "SELECT count(*) AS n FROM digests").await, 0);
}
