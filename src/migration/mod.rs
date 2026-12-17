//! Database migrations (sea-orm-migration).
//!
//! **Adding a migration:** create `src/migration/mYYYYMMDD_NNNNNN_<name>.rs`
//! implementing `MigrationTrait`, declare it with `mod` below and append it to
//! [`Migrator::migrations`]. Migrations are append-only — never edit one that
//! has been merged.

pub use sea_orm_migration::prelude::*;

mod m20261217_000001_unaccent;

pub struct Migrator;

#[async_trait::async_trait]
impl MigratorTrait for Migrator {
    fn migrations() -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(m20261217_000001_unaccent::Migration)]
    }
}
