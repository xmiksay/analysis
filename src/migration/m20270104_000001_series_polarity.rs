//! `series.polarity`: whether a rise of the series is good (`up_good`), bad
//! (`up_bad`) or neither (`neutral`, the default) from the space's viewpoint.

use sea_orm_migration::prelude::*;

use super::ddl::one_of;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270104_000001_series_polarity"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Series {
    Table,
    Polarity,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Series::Table)
                    .add_column(
                        ColumnDef::new(Series::Polarity)
                            .text()
                            .not_null()
                            .default("neutral")
                            .check(one_of(Series::Polarity, &["up_good", "up_bad", "neutral"])),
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
                    .drop_column(Series::Polarity)
                    .take(),
            )
            .await
    }
}
