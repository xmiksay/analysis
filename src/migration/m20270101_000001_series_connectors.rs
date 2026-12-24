//! Phase 12 A: series connectors and their sync.
//!
//! - `series` gets its connector — `connector_kind` (one of the named
//!   kinds), `connector_params` (a JSON object), `connector_transform`
//!   (`none` / `yoy_pct`), all three or none, `connector_version` (moved by
//!   every change: a run of an older connector writes nothing) — and the sync state:
//!   `sync_due_at` (`NULL` without a connector), `sync_backfill` (the due
//!   run fetches 10 years), `sync_lease_until` (a run in progress), the last
//!   run's `synced_at`, `sync_error` (`NULL`: success) and `synced_points`.
//! - `connector_keys`: a space's API key per keyed provider, encrypted like
//!   the OIDC secret (set over the CLI only), cascading with the space.

use sea_orm_migration::prelude::*;

use super::ddl::{chars_between, index, one_of, space_fk, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270101_000001_series_connectors"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Series {
    Table,
    ConnectorKind,
    ConnectorParams,
    ConnectorTransform,
    ConnectorVersion,
    SyncDueAt,
    SyncBackfill,
    SyncLeaseUntil,
    SyncedAt,
    SyncError,
    SyncedPoints,
}

#[derive(DeriveIden, Clone, Copy)]
enum ConnectorKeys {
    Table,
    SpaceId,
    Provider,
    Secret,
    CreatedAt,
    UpdatedAt,
}

const KINDS: &[&str] = &[
    "cnb_fx",
    "cnb_repo",
    "cnb_pribor",
    "csu_cpi",
    "ecb",
    "fred",
    "arad",
    "tiingo",
    "twelvedata",
];
const PROVIDERS: &[&str] = &["fred", "arad", "tiingo", "twelvedata"];

fn timestamp(col: Series) -> ColumnDef {
    ColumnDef::new(col).timestamp_with_time_zone().null().take()
}

// Raw SQL: the schema builder cannot add a table check to an existing table,
// nor call `jsonb_typeof` in a column check.
const CONNECTOR_UP: &str = "ALTER TABLE series ADD CONSTRAINT series_connector CHECK (\
     (connector_kind IS NULL) = (connector_params IS NULL) \
     AND (connector_kind IS NULL) = (connector_transform IS NULL) \
     AND (connector_params IS NULL OR jsonb_typeof(connector_params) = 'object'))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        use Series as T;
        manager
            .alter_table(
                Table::alter()
                    .table(T::Table)
                    .add_column(
                        ColumnDef::new(T::ConnectorKind)
                            .text()
                            .null()
                            .check(one_of(T::ConnectorKind, KINDS)),
                    )
                    .add_column(ColumnDef::new(T::ConnectorParams).json_binary().null())
                    .add_column(
                        ColumnDef::new(T::ConnectorTransform)
                            .text()
                            .null()
                            .check(one_of(T::ConnectorTransform, &["none", "yoy_pct"])),
                    )
                    .add_column(
                        ColumnDef::new(T::ConnectorVersion)
                            .integer()
                            .not_null()
                            .default(0),
                    )
                    .add_column(timestamp(T::SyncDueAt))
                    .add_column(
                        ColumnDef::new(T::SyncBackfill)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .add_column(timestamp(T::SyncLeaseUntil))
                    .add_column(timestamp(T::SyncedAt))
                    .add_column(
                        ColumnDef::new(T::SyncError)
                            .text()
                            .null()
                            .check(chars_between(T::SyncError, 1, 500)),
                    )
                    .add_column(
                        ColumnDef::new(T::SyncedPoints)
                            .integer()
                            .null()
                            .check(Expr::col(T::SyncedPoints).gte(0)),
                    )
                    .take(),
            )
            .await?;
        let conn = manager.get_connection();
        conn.execute_unprepared(CONNECTOR_UP).await?;
        manager
            .create_index(
                index("series_sync_due", T::Table)
                    .col(T::ConnectorKind)
                    .col(T::SyncDueAt)
                    .take(),
            )
            .await?;
        use ConnectorKeys as K;
        manager
            .create_table(
                Table::create()
                    .table(K::Table)
                    .col(uuid(K::SpaceId))
                    .col(text(K::Provider).check(one_of(K::Provider, PROVIDERS)))
                    .col(ColumnDef::new(K::Secret).binary().not_null())
                    .col(stamp(K::CreatedAt))
                    .col(stamp(K::UpdatedAt))
                    .primary_key(Index::create().col(K::SpaceId).col(K::Provider))
                    .foreign_key(&mut space_fk())
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        use Series as T;
        manager
            .drop_table(Table::drop().table(ConnectorKeys::Table).take())
            .await?;
        // The index and the checks (`series_connector` too) go with the columns.
        manager
            .alter_table(
                Table::alter()
                    .table(T::Table)
                    .drop_column(T::ConnectorKind)
                    .drop_column(T::ConnectorParams)
                    .drop_column(T::ConnectorTransform)
                    .drop_column(T::ConnectorVersion)
                    .drop_column(T::SyncDueAt)
                    .drop_column(T::SyncBackfill)
                    .drop_column(T::SyncLeaseUntil)
                    .drop_column(T::SyncedAt)
                    .drop_column(T::SyncError)
                    .drop_column(T::SyncedPoints)
                    .take(),
            )
            .await
    }
}
