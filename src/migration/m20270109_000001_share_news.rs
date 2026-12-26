//! Phase 15: `spaces.share_news` — the space shares its triaged news with the
//! spaces that follow it (and on its public pages when public); default off.

use sea_orm_migration::prelude::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270109_000001_share_news"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Spaces {
    Table,
    ShareNews,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Spaces::Table)
                    .add_column(
                        ColumnDef::new(Spaces::ShareNews)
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
                    .table(Spaces::Table)
                    .drop_column(Spaces::ShareNews)
                    .take(),
            )
            .await
    }
}
