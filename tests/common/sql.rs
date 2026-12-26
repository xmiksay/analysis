//! Raw SQL reads of a test's schema: what a test checks below the API.

use sea_orm::{ConnectionTrait, QueryResult, Statement, TryGetable};

use super::TestDb;

impl TestDb {
    /// The one row of `sql` (fails without one).
    pub async fn row(&self, sql: &str) -> QueryResult {
        let backend = self.conn.get_database_backend();
        self.conn
            .query_one(Statement::from_string(backend, sql))
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
            .unwrap_or_else(|| panic!("{sql}: no row"))
    }

    /// Every row of `sql`.
    pub async fn rows(&self, sql: &str) -> Vec<QueryResult> {
        let backend = self.conn.get_database_backend();
        self.conn
            .query_all(Statement::from_string(backend, sql))
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }

    /// The first column of the one row of `sql` (e.g. a `count(*)`).
    pub async fn scalar<T: TryGetable>(&self, sql: &str) -> T {
        self.row(sql)
            .await
            .try_get_by_index(0)
            .unwrap_or_else(|e| panic!("{sql}: {e:?}"))
    }
}
