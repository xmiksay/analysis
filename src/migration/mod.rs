//! Database migrations (sea-orm-migration).
//!
//! **Adding a migration:** create `src/migration/mYYYYMMDD_NNNNNN_<name>.rs`
//! implementing `MigrationTrait`, declare it with `mod` below and append it to
//! [`Migrator::migrations`]. Migrations are append-only — never edit one that
//! has been merged.

use std::time::Duration;

use anyhow::Context;
use sea_orm::{ConnectOptions, Database, DatabaseConnection, TransactionTrait};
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
mod m20261225_000001_blobs;
mod m20261226_000001_attachments;
mod m20261227_000001_shares;
mod m20261228_000001_series;
mod m20261229_000001_sharing;
mod m20261230_000001_markdown_only;
mod m20261231_000001_series_ohlcv;
mod m20270101_000001_series_connectors;
mod m20270102_000001_series_pinned;
mod m20270103_000001_skill_versions;
mod m20270104_000001_series_polarity;
mod m20270105_000001_connector_key_meta;
mod m20270106_000001_digests;
mod m20270107_000001_feed_tokens;
mod m20270108_000001_article_skipped;
mod m20270109_000001_share_news;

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
            Box::new(m20261225_000001_blobs::Migration),
            Box::new(m20261226_000001_attachments::Migration),
            Box::new(m20261227_000001_shares::Migration),
            Box::new(m20261228_000001_series::Migration),
            Box::new(m20261229_000001_sharing::Migration),
            Box::new(m20261230_000001_markdown_only::Migration),
            Box::new(m20261231_000001_series_ohlcv::Migration),
            Box::new(m20270101_000001_series_connectors::Migration),
            Box::new(m20270102_000001_series_pinned::Migration),
            Box::new(m20270103_000001_skill_versions::Migration),
            Box::new(m20270104_000001_series_polarity::Migration),
            Box::new(m20270105_000001_connector_key_meta::Migration),
            Box::new(m20270106_000001_digests::Migration),
            Box::new(m20270107_000001_feed_tokens::Migration),
            Box::new(m20270108_000001_article_skipped::Migration),
            Box::new(m20270109_000001_share_news::Migration),
        ]
    }
}

/// Transaction advisory lock key, one per schema: replicas and `analysis
/// migrate` jobs on the same schema serialize, while parallel test schemas
/// don't wait on each other. Transaction-scoped, not session-scoped: through
/// PgBouncer in transaction pooling a session lock would stay on whichever
/// server connection took it, long after this process is gone.
const LOCK: &str =
    "SELECT pg_advisory_xact_lock(hashtext('analysis:migrate:' || current_schema()))";

/// How long a run waits for [`LOCK`] (and for any other lock in its
/// transaction) before it fails, instead of hanging a starting replica forever
/// behind a stuck migration run.
pub const LOCK_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Applies every pending migration of [`Migrator`] (see [`up_locked_with`]).
pub async fn up_locked(opts: ConnectOptions) -> anyhow::Result<()> {
    up_locked_with::<Migrator>(opts, LOCK_TIMEOUT).await
}

/// Applies every pending migration of `M` in one transaction that first takes
/// [`LOCK`]: concurrently starting replicas never run the same migration twice,
/// and a failure rolls back every migration of the run together with its
/// `seaql_migrations` rows. `opts` is the server's (or a test schema's) connect
/// options; a one-connection pool is enough for one transaction. Every lock
/// wait of the run, [`LOCK`] included, is bounded by `lock_timeout`.
pub async fn up_locked_with<M: MigratorTrait>(
    mut opts: ConnectOptions,
    lock_timeout: Duration,
) -> anyhow::Result<()> {
    opts.max_connections(1).min_connections(1);
    let conn = Database::connect(opts)
        .await
        .context("connect for migrations")?;
    let result = run_in_transaction::<M>(&conn, lock_timeout).await;
    let closed = conn.close().await.context("close the migration connection");
    result.and(closed)
}

async fn run_in_transaction<M: MigratorTrait>(
    conn: &DatabaseConnection,
    lock_timeout: Duration,
) -> anyhow::Result<()> {
    let txn = conn
        .begin()
        .await
        .context("begin the migration transaction")?;
    let applied = async {
        // `SET LOCAL` ends with the transaction, so it is safe through PgBouncer;
        // advisory lock waits honour lock_timeout like any other lock wait.
        txn.execute_unprepared(&format!(
            "SET LOCAL lock_timeout = {}",
            lock_timeout.as_millis()
        ))
        .await
        .context("set the migration lock timeout")?;
        txn.execute_unprepared(LOCK).await.with_context(|| {
            format!(
                "take the migration lock (another migration run of this schema \
                 holds it; gave up after {}s)",
                lock_timeout.as_secs_f32()
            )
        })?;
        // On a transaction, sea-orm-migration nests its own one as a savepoint,
        // so the migrations and their bookkeeping commit or roll back with ours.
        M::up(&txn, None).await.context("apply migrations")
    }
    .await;
    match applied {
        Ok(()) => txn.commit().await.context("commit the migrations"),
        Err(e) => {
            if let Err(rb) = txn.rollback().await {
                tracing::warn!(error = %rb, "rolling back the failed migrations");
            }
            Err(e)
        }
    }
}
