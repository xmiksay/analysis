//! Phase 12 A: OHLCV points.
//!
//! - `series_points` gets nullable `open`, `high`, `low`, `volume` (`double
//!   precision`, finite like `value`; `volume` ≥ 0). `value` stays and is the
//!   close of such a point; a scalar point has the four empty.
//! - `series_points_ohlc`: `open`, `high`, `low` all three or none (the
//!   ordering rules `low ≤ open, value ≤ high` stay in the app: one 422 per
//!   field).

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261231_000001_series_ohlcv"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum SeriesPoints {
    Table,
    Open,
    High,
    Low,
    Volume,
}

fn finite(col: SeriesPoints, min: f64) -> ColumnDef {
    ColumnDef::new(col)
        .double()
        .null()
        .check(Expr::col(col).between(min, f64::MAX))
        .take()
}

// Raw SQL: the schema builder cannot add a table check to an existing table.
const OHLC_UP: &str = "ALTER TABLE series_points ADD CONSTRAINT series_points_ohlc \
     CHECK ((open IS NULL) = (high IS NULL) AND (open IS NULL) = (low IS NULL))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        use SeriesPoints as T;
        manager
            .alter_table(
                Table::alter()
                    .table(T::Table)
                    .add_column(finite(T::Open, -f64::MAX))
                    .add_column(finite(T::High, -f64::MAX))
                    .add_column(finite(T::Low, -f64::MAX))
                    .add_column(finite(T::Volume, 0.0))
                    .take(),
            )
            .await?;
        manager.get_connection().execute_unprepared(OHLC_UP).await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        use SeriesPoints as T;
        // The columns' checks (and `series_points_ohlc`) go with them.
        manager
            .alter_table(
                Table::alter()
                    .table(T::Table)
                    .drop_column(T::Open)
                    .drop_column(T::High)
                    .drop_column(T::Low)
                    .drop_column(T::Volume)
                    .take(),
            )
            .await
    }
}
