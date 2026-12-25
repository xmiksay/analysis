//! The series migrations (phase 10, phase 12 OHLCV, connectors and pinned, phase 13 polarity, connector key
//! metadata) rolled back and forth (a binary of its own: `migration.rs` is at the size cap).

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
    db.roll_back_through("m20261228_000001_series").await;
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

/// `m20261231_000001_series_ohlcv`: the table refuses a partial OHLC and a
/// negative volume; rolled back, the points keep their values.
#[tokio::test]
async fn ohlcv_roll_back() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig-ohlcv")
        .await
        .space
        .id;
    let series = uuid::Uuid::new_v4();
    let insert = |day: u32, cols: &str, vals: &str| {
        format!(
            "INSERT INTO series_points (space_id, series_id, ts, value{cols}) \
             VALUES ('{space}', '{series}', '2026-01-{day:02}', 1.5{vals})"
        )
    };
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO series (id, space_id, slug, name, point_count) \
               VALUES ('{series}', '{space}', 's', 'S', 2); {}; {}",
            insert(1, ", open, high, low, volume", ", 1, 2, 1, 10"),
            insert(2, ", volume", ", 0"),
        ))
        .await
        .expect("points");
    for (cols, vals) in [
        (", open, high", ", 1, 2"),
        (", low", ", 1"),
        (", volume", ", -1"),
        (", open, high, low", ", 'NaN', 2, 1"),
    ] {
        let res = db.conn.execute_unprepared(&insert(3, cols, vals)).await;
        assert!(res.is_err(), "{cols} {vals} stored");
    }
    db.roll_back_through("m20261231_000001_series_ohlcv").await;
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT count(*) AS n, \
               (SELECT count(*) FROM information_schema.columns \
                WHERE table_schema = current_schema() AND table_name = 'series_points' \
                  AND column_name = 'volume') AS cols \
             FROM series_points",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(row.try_get::<i64>("", "n").expect("n"), 2);
    assert_eq!(row.try_get::<i64>("", "cols").expect("cols"), 0);
    Migrator::up(&db.conn, None).await.expect("up again");
}

/// `m20270101_000001_series_connectors`: the table refuses a partial or
/// unknown connector, a non-object params and a key of an unknown provider;
/// rolled back, the series stays and the keys are gone.
#[tokio::test]
async fn connectors_roll_back() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig-conn")
        .await
        .space
        .id;
    let series = uuid::Uuid::new_v4();
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO series (id, space_id, slug, name, point_count, connector_kind, \
               connector_params, connector_transform, sync_due_at) \
             VALUES ('{series}', '{space}', 's', 'S', 0, 'cnb_fx', '{{\"currency\": \"EUR\"}}', \
               'none', now()); \
             INSERT INTO connector_keys (space_id, provider, secret) \
               VALUES ('{space}', 'fred', '\\x00'::bytea)"
        ))
        .await
        .expect("a connector and a key");
    for bad in [
        "connector_kind = NULL",
        "connector_kind = 'stooq'",
        "connector_params = '[1]'",
        "connector_transform = 'log'",
        "sync_error = ''",
        "synced_points = -1",
    ] {
        let res = db
            .conn
            .execute_unprepared(&format!("UPDATE series SET {bad} WHERE id = '{series}'"))
            .await;
        assert!(res.is_err(), "{bad} stored");
    }
    let res = db
        .conn
        .execute_unprepared(&format!(
            "INSERT INTO connector_keys (space_id, provider, secret) \
             VALUES ('{space}', 'yahoo', '\\x00'::bytea)"
        ))
        .await;
    assert!(res.is_err(), "unknown provider stored");
    db.roll_back_through("m20270101_000001_series_connectors")
        .await;
    let row = db
        .conn
        .query_one(Statement::from_string(
            db.conn.get_database_backend(),
            "SELECT count(*) AS n, to_regclass('connector_keys') IS NULL AS gone FROM series",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(row.try_get::<i64>("", "n").expect("n"), 1);
    assert!(row.try_get::<bool>("", "gone").expect("gone"));
    Migrator::up(&db.conn, None).await.expect("up again");
}

/// `m20270102_000001_series_pinned`: a series is unpinned by default; rolled
/// back, the column goes and the series stays.
#[tokio::test]
async fn pinned_rolls_back() {
    let db = TestDb::new().await;
    let space = common::seed::Fixture::new(&db.conn, "mig-pin")
        .await
        .space
        .id;
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO series (id, space_id, slug, name, point_count) \
             VALUES ('{}', '{space}', 's', 'S', 0)",
            uuid::Uuid::new_v4()
        ))
        .await
        .expect("a series");
    let query = |sql: &str| Statement::from_string(db.conn.get_database_backend(), sql.to_string());
    let row = db
        .conn
        .query_one(query("SELECT bool_or(pinned) AS any FROM series"))
        .await
        .expect("query")
        .expect("row");
    assert!(!row.try_get::<bool>("", "any").expect("any"));
    db.roll_back_through("m20270102_000001_series_pinned").await;
    let row = db
        .conn
        .query_one(query(
            "SELECT count(*) AS n, bool_and(NOT EXISTS (SELECT 1 FROM information_schema.columns \
               WHERE table_schema = current_schema() AND table_name = 'series' \
                 AND column_name = 'pinned')) AS gone FROM series",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(row.try_get::<i64>("", "n").expect("n"), 1);
    assert!(row.try_get::<bool>("", "gone").expect("gone"));
    Migrator::up(&db.conn, None).await.expect("up again");
}

/// `m20270104_000001_series_polarity`: an existing series becomes `neutral`;
/// the table refuses another value; rolled back, the series stay.
#[tokio::test]
async fn polarity_rolls_back() {
    let db = TestDb::new().await;
    let space = common::seed::space(&db.conn, "mig-polarity").await.id;
    db.roll_back_through("m20270104_000001_series_polarity")
        .await;
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO series (id, space_id, slug, name, point_count) \
             VALUES ('{}', '{space}', 's', 'S', 0)",
            uuid::Uuid::new_v4()
        ))
        .await
        .expect("a series");
    Migrator::up(&db.conn, None).await.expect("up");
    let query = |sql: &str| Statement::from_string(db.conn.get_database_backend(), sql.to_string());
    let row = db
        .conn
        .query_one(query("SELECT string_agg(polarity, ',') AS p FROM series"))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(row.try_get::<String>("", "p").expect("p"), "neutral");
    for ok in ["up_good", "up_bad", "neutral"] {
        db.conn
            .execute_unprepared(&format!("UPDATE series SET polarity = '{ok}'"))
            .await
            .expect(ok);
    }
    for bad in ["'up'", "''", "NULL"] {
        let res = db
            .conn
            .execute_unprepared(&format!("UPDATE series SET polarity = {bad}"))
            .await;
        assert!(res.is_err(), "{bad} stored");
    }
    db.roll_back_through("m20270104_000001_series_polarity")
        .await;
    let row = db
        .conn
        .query_one(query(
            "SELECT count(*) AS n, bool_and(NOT EXISTS (SELECT 1 FROM information_schema.columns \
               WHERE table_schema = current_schema() AND table_name = 'series' \
                 AND column_name = 'polarity')) AS gone FROM series",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(row.try_get::<i64>("", "n").expect("n"), 1);
    assert!(row.try_get::<bool>("", "gone").expect("gone"));
    Migrator::up(&db.conn, None).await.expect("up again");
}

/// `m20270105_000001_connector_key_meta`: a key stored before has no last 4
/// characters and no author; the table refuses a `last4` of another length;
/// rolled back, the key stays and the columns go.
#[tokio::test]
async fn connector_key_meta_rolls_back() {
    let db = TestDb::new().await;
    let space = common::seed::space(&db.conn, "mig-keymeta").await.id;
    db.roll_back_through("m20270105_000001_connector_key_meta")
        .await;
    db.conn
        .execute_unprepared(&format!(
            "INSERT INTO connector_keys (space_id, provider, secret) \
             VALUES ('{space}', 'fred', '\\x00'::bytea)"
        ))
        .await
        .expect("a key");
    Migrator::up(&db.conn, None).await.expect("up");
    let query = |sql: &str| Statement::from_string(db.conn.get_database_backend(), sql.to_string());
    let row = db
        .conn
        .query_one(query(
            "SELECT last4 IS NULL AND set_by_user_id IS NULL AND set_by_token_id IS NULL \
               AND set_by_label IS NULL AS empty FROM connector_keys",
        ))
        .await
        .expect("query")
        .expect("row");
    assert!(row.try_get::<bool>("", "empty").expect("empty"));
    db.conn
        .execute_unprepared("UPDATE connector_keys SET last4 = 'ab12', set_by_label = 'CLI'")
        .await
        .expect("metadata");
    for bad in ["'abc'", "'abcde'", "''"] {
        let res = db
            .conn
            .execute_unprepared(&format!("UPDATE connector_keys SET last4 = {bad}"))
            .await;
        assert!(res.is_err(), "{bad} stored");
    }
    db.roll_back_through("m20270105_000001_connector_key_meta")
        .await;
    let row = db
        .conn
        .query_one(query(
            "SELECT count(*) AS n, bool_and(NOT EXISTS (SELECT 1 FROM information_schema.columns \
               WHERE table_schema = current_schema() AND table_name = 'connector_keys' \
                 AND column_name IN ('last4', 'set_by_user_id', 'set_by_token_id', \
                   'set_by_label'))) AS gone FROM connector_keys",
        ))
        .await
        .expect("query")
        .expect("row");
    assert_eq!(row.try_get::<i64>("", "n").expect("n"), 1);
    assert!(row.try_get::<bool>("", "gone").expect("gone"));
    Migrator::up(&db.conn, None).await.expect("up again");
}
