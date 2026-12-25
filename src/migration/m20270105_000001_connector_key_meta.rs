//! `connector_keys` metadata for the UI (the key itself stays write-only): the
//! last 4 characters of the key and who set it. All nullable: a key stored
//! before this migration has none of them.

use sea_orm_migration::prelude::*;

use super::ddl::chars_between;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270105_000001_connector_key_meta"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum ConnectorKeys {
    Table,
    Last4,
    SetByUserId,
    SetByTokenId,
    SetByLabel,
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        use ConnectorKeys as K;
        manager
            .alter_table(
                Table::alter()
                    .table(K::Table)
                    .add_column(ColumnDef::new(K::Last4).text().check(chars_between(
                        K::Last4,
                        4,
                        4,
                    )))
                    .add_column(ColumnDef::new(K::SetByUserId).uuid())
                    .add_column(ColumnDef::new(K::SetByTokenId).uuid())
                    .add_column(ColumnDef::new(K::SetByLabel).text())
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        use ConnectorKeys as K;
        manager
            .alter_table(
                Table::alter()
                    .table(K::Table)
                    .drop_column(K::Last4)
                    .drop_column(K::SetByUserId)
                    .drop_column(K::SetByTokenId)
                    .drop_column(K::SetByLabel)
                    .take(),
            )
            .await
    }
}
