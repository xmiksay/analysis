//! Phase 12 C: `series.pinned` — the series shown on the dashboard's markets
//! widget (and its `pinned` snapshot filter).

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270102_000001_series_pinned"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Series {
    Table,
    Pinned,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Series::Table)
                    .add_column(
                        ColumnDef::new(Series::Pinned)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Series::Table)
                    .drop_column(Series::Pinned)
                    .take(),
            )
            .await
    }
}
