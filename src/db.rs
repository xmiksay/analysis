//! The server's connection pool.

use std::time::Duration;

use anyhow::{Context, Result};
use sea_orm::{ConnectOptions, Database, DatabaseConnection};

pub const MAX_CONNECTIONS: u32 = 10;
/// Longest wait for a new connection or a free pooled one.
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// Postgres `statement_timeout` of the server's pool (requests and workers):
/// a runaway query (lock wait included) cannot hold a pooled connection for
/// long — it fails with SQLSTATE 57014, a `503 unavailable`. The longest
/// legitimate statements (a 10 000-point upsert, a GC batch of 500, a
/// space's staleness or search scan) take well under a second; the
/// migrations' connection ([`options`]) has none.
pub const STATEMENT_TIMEOUT: &str = "30s";

/// The pool's options without a statement timeout (the migrations).
pub fn options(url: &str) -> ConnectOptions {
    let mut opts = ConnectOptions::new(url);
    opts.max_connections(MAX_CONNECTIONS)
        .connect_timeout(TIMEOUT)
        .acquire_timeout(TIMEOUT)
        // sqlx logs every statement at info level otherwise.
        .sqlx_logging(false);
    opts
}

/// [`options`] with the [`STATEMENT_TIMEOUT`] on every connection.
pub fn serve_options(url: &str) -> ConnectOptions {
    let mut opts = options(url);
    opts.map_sqlx_postgres_opts(|pg| pg.options([("statement_timeout", STATEMENT_TIMEOUT)]));
    opts
}

/// The server's pool ([`serve_options`]).
pub async fn connect(url: &str) -> Result<DatabaseConnection> {
    Database::connect(serve_options(url))
        .await
        .context("connect to the database (ANALYSIS__DATABASE_URL)")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pool_is_bounded() {
        let opts = options("postgres://localhost/analysis");
        assert_eq!(opts.get_max_connections(), Some(MAX_CONNECTIONS));
        assert_eq!(opts.get_acquire_timeout(), Some(TIMEOUT));
        assert_eq!(opts.get_connect_timeout(), Some(TIMEOUT));
        let serve = serve_options("postgres://localhost/analysis");
        assert_eq!(serve.get_max_connections(), Some(MAX_CONNECTIONS));
    }
}
