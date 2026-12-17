//! `unaccent` for the full-text search (phase 3: `simple` tsvector over unaccented text).
//!
//! A trusted extension since PG 13: the database owner may create it. It is pinned
//! to schema `public` so its functions have one fixed name (`public.unaccent`)
//! whatever the connection's `search_path` (tests run in a schema of their own).

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261217_000001_unaccent"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        // Concurrent `CREATE EXTENSION IF NOT EXISTS` (parallel test schemas in
        // one database) race on pg_extension's unique index; the advisory lock
        // serializes them for the duration of this one statement's transaction.
        manager
            .get_connection()
            .execute_unprepared(
                "DO $$ BEGIN
                    PERFORM pg_advisory_xact_lock(hashtext('analysis:create-extension'));
                    CREATE EXTENSION IF NOT EXISTS unaccent WITH SCHEMA public;
                END $$",
            )
            .await
            .map(drop)
    }

    // Deliberately a no-op: the extension lives in `public` and is shared by
    // every schema of the database (other test schemas, later other apps).
    // Rolling back one schema must not drop it from under the others.
    async fn down(&self, _manager: &SchemaManager) -> Result<(), DbErr> {
        Ok(())
    }
}
