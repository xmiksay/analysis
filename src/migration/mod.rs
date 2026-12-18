//! Database migrations (sea-orm-migration).
//!
//! **Adding a migration:** create `src/migration/mYYYYMMDD_NNNNNN_<name>.rs`
//! implementing `MigrationTrait`, declare it with `mod` below and append it to
//! [`Migrator::migrations`]. Migrations are append-only — never edit one that
//! has been merged.

use anyhow::Context;
use sea_orm::{ConnectOptions, Database};
pub use sea_orm_migration::prelude::*;

mod ddl;
mod domain_idens;
mod domain_tables;
mod m20261217_000001_unaccent;
mod m20261218_000001_auth_spaces;
mod m20261219_000001_domain;
mod m20261220_000001_ingest;
mod m20261221_000001_sources;
mod m20261222_000001_mcp;
mod m20261223_000001_media;
mod m20261224_000001_links;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![
            Box::new(m20261217_000001_unaccent::Migration),
            Box::new(m20261218_000001_auth_spaces::Migration),
            Box::new(m20261219_000001_domain::Migration),
            Box::new(m20261220_000001_ingest::Migration),
            Box::new(m20261221_000001_sources::Migration),
            Box::new(m20261222_000001_mcp::Migration),
            Box::new(m20261223_000001_media::Migration),
            Box::new(m20261224_000001_links::Migration),
        ]
    }
}

/// Session advisory lock key, one per schema: replicas and `analysis migrate`
/// jobs on the same schema serialize, while parallel test schemas don't wait
/// on each other.
const LOCK: &str = "SELECT pg_advisory_lock(hashtext('analysis:migrate:' || current_schema()))";

/// Applies every pending migration while holding [`LOCK`], so concurrently
/// starting replicas never run the same migration twice. `opts` is the server's
/// (or a test schema's) connect options; a dedicated one-connection pool keeps
/// the lock and the migrations on one session.
pub async fn up_locked(mut opts: ConnectOptions) -> anyhow::Result<()> {
    opts.max_connections(1).min_connections(1);
    let conn = Database::connect(opts)
        .await
        .context("connect for migrations")?;
    let result = async {
        conn.execute_unprepared(LOCK)
            .await
            .context("take the migration lock")?;
        Migrator::up(&conn, None).await.context("apply migrations")
    }
    .await;
    // Ending the session releases the lock, also when a migration failed.
    let closed = conn.close().await.context("close the migration connection");
    result.and(closed)
}
