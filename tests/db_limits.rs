//! The server's pool has Postgres' `statement_timeout`, the migrations'
//! connection none; a statement cut off by it is a `503 unavailable`.

mod common;

use analysis::db;
use analysis::error::AppError;
use axum::http::StatusCode;
use sea_orm::{ConnectionTrait, Database, DatabaseConnection, Statement, TransactionTrait};

async fn statement_timeout(conn: &DatabaseConnection) -> String {
    let row = conn
        .query_one(Statement::from_string(
            conn.get_database_backend(),
            "SHOW statement_timeout",
        ))
        .await
        .expect("show")
        .expect("a row");
    row.try_get_by_index(0).expect("text")
}

#[tokio::test]
async fn only_the_serve_pool_cuts_long_statements() {
    let url = common::test_database_url();
    let serve = Database::connect(db::serve_options(&url))
        .await
        .expect("serve pool");
    assert_eq!(statement_timeout(&serve).await, db::STATEMENT_TIMEOUT);
    let migrations = Database::connect(db::options(&url))
        .await
        .expect("migration pool");
    assert_eq!(statement_timeout(&migrations).await, "0");

    // A shorter limit for this transaction only: the cut-off statement's error.
    let txn = serve.begin().await.expect("begin");
    txn.execute_unprepared("SET LOCAL statement_timeout = '20ms'")
        .await
        .expect("set local");
    let err = txn
        .execute_unprepared("SELECT pg_sleep(1)")
        .await
        .expect_err("cancelled");
    let e = AppError::from(err);
    assert_eq!(e.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(e.code(), "unavailable");
}
