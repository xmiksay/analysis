//! The server's connection pool.

use std::time::Duration;

use anyhow::{Context, Result};
use sea_orm::{ConnectOptions, Database, DatabaseConnection};

pub const MAX_CONNECTIONS: u32 = 10;
/// Longest wait for a new connection or a free pooled one.
pub const TIMEOUT: Duration = Duration::from_secs(5);

pub fn options(url: &str) -> ConnectOptions {
    let mut opts = ConnectOptions::new(url);
    opts.max_connections(MAX_CONNECTIONS)
        .connect_timeout(TIMEOUT)
        .acquire_timeout(TIMEOUT)
        // sqlx logs every statement at info level otherwise.
        .sqlx_logging(false);
    opts
}

pub async fn connect(url: &str) -> Result<DatabaseConnection> {
    Database::connect(options(url))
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
    }
}
