//! Phase 8 (media): stored blobs and article images kept in the storage.
//!
//! - `blobs`: one row per stored object of a space, `(space_id, sha256)` key
//!   (the object `{space_id}/blobs/{sha256}`), `size`, `content_type`,
//!   `created_at`. Rows reference it (media now, attachments later); the GC
//!   deletes a row nothing references once it is 24 h old, and an object
//!   without a row.
//! - `media`: the store queue and its result — `store_status` (`NULL`: not
//!   to be stored; `pending | stored | failed`), `store_lease_until` (the
//!   worker's lease), `store_error` (≤ 1024 bytes), `blob_sha256` (→ `blobs`,
//!   set exactly when `stored`) and `stored_at`; the partial indexes
//!   `media_store_pending (created_at) WHERE store_status = 'pending'` (the
//!   claim) and `media_blob (space_id, blob_sha256)` (the GC's and the foreign
//!   key's lookups).
//! - `sources.images` gains `store`.
//! - `jobs`: one lease row per background job of the instance (`gc`):
//!   `lease_until`, `last_run_at` (the last completed run), so one replica
//!   runs it once a day.

use sea_orm_migration::prelude::*;

use super::ddl::{bytes_at_most, index, matches, now, one_of, space_fk, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261225_000001_blobs"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Blobs {
    Table,
    SpaceId,
    Sha256,
    Size,
    ContentType,
    CreatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum Media {
    Table,
    SpaceId,
    StoreStatus,
    StoreLeaseUntil,
    StoreError,
    BlobSha256,
    StoredAt,
    CreatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum Jobs {
    Table,
    Name,
    LeaseUntil,
    LastRunAt,
}

const SHA256: &str = "^[0-9a-f]{64}$";

fn blobs() -> TableCreateStatement {
    use Blobs as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(text(T::Sha256).check(matches(T::Sha256, SHA256)))
        .col(
            ColumnDef::new(T::Size)
                .big_integer()
                .not_null()
                .check(Expr::col(T::Size).gte(0)),
        )
        .col(text(T::ContentType).check(bytes_at_most(T::ContentType, 255)))
        .col(stamp(T::CreatedAt))
        .primary_key(Index::create().col(T::SpaceId).col(T::Sha256))
        .foreign_key(&mut space_fk())
        .take()
}

fn jobs() -> TableCreateStatement {
    use Jobs as T;
    Table::create()
        .table(T::Table)
        .col(text(T::Name).primary_key().check(one_of(T::Name, &["gc"])))
        .col(
            ColumnDef::new(T::LeaseUntil)
                .timestamp_with_time_zone()
                .not_null()
                .default(now()),
        )
        .col(ColumnDef::new(T::LastRunAt).timestamp_with_time_zone())
        .take()
}

fn media_columns() -> TableAlterStatement {
    use Media as T;
    let stamp = |c| ColumnDef::new(c).timestamp_with_time_zone().take();
    Table::alter()
        .table(T::Table)
        .add_column(
            ColumnDef::new(T::StoreStatus)
                .text()
                .check(one_of(T::StoreStatus, &["pending", "stored", "failed"])),
        )
        .add_column(stamp(T::StoreLeaseUntil))
        .add_column(
            ColumnDef::new(T::StoreError)
                .text()
                .check(bytes_at_most(T::StoreError, 1024)),
        )
        .add_column(
            ColumnDef::new(T::BlobSha256)
                .text()
                .check(matches(T::BlobSha256, SHA256)),
        )
        .add_column(stamp(T::StoredAt))
        .take()
}

/// `(space_id, blob_sha256) → blobs`: a stored image's blob is never
/// collected (`NO ACTION`; `NULL` is not checked).
fn media_blob_fk() -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .name("media_space_id_blob_sha256_fkey")
        .from(Media::Table, (Media::SpaceId, Media::BlobSha256))
        .to(Blobs::Table, (Blobs::SpaceId, Blobs::Sha256))
        .take()
}

// The schema builder has no `ADD CONSTRAINT … CHECK` on an existing table, nor
// a way to replace a column's check.
const MEDIA_STORED_CHECK: &str = "ALTER TABLE media ADD CONSTRAINT media_check \
     CHECK ((blob_sha256 IS NOT NULL) = (store_status IS NOT DISTINCT FROM 'stored'))";
const IMAGES_WITH_STORE: &str = "ALTER TABLE sources DROP CONSTRAINT sources_images_check, \
     ADD CONSTRAINT sources_images_check CHECK (images IN ('link', 'proxy', 'store'))";
const IMAGES_WITHOUT_STORE: &str = "UPDATE sources SET images = 'proxy' WHERE images = 'store'; \
     ALTER TABLE sources DROP CONSTRAINT sources_images_check, \
     ADD CONSTRAINT sources_images_check CHECK (images IN ('link', 'proxy'))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(blobs()).await?;
        manager.alter_table(media_columns()).await?;
        manager.create_foreign_key(media_blob_fk()).await?;
        let db = manager.get_connection();
        db.execute_unprepared(MEDIA_STORED_CHECK).await?;
        for idx in [
            index("media_store_pending", Media::Table)
                .col(Media::CreatedAt)
                .and_where(Expr::col(Media::StoreStatus).eq("pending"))
                .take(),
            index("media_blob", Media::Table)
                .col(Media::SpaceId)
                .col(Media::BlobSha256)
                .and_where(Expr::col(Media::BlobSha256).is_not_null())
                .take(),
        ] {
            manager.create_index(idx).await?;
        }
        db.execute_unprepared(IMAGES_WITH_STORE).await?;
        manager.create_table(jobs()).await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Jobs::Table).take())
            .await?;
        let db = manager.get_connection();
        db.execute_unprepared(IMAGES_WITHOUT_STORE).await?;
        // Dropping the columns drops their indexes and constraints.
        manager
            .alter_table(
                Table::alter()
                    .table(Media::Table)
                    .drop_column(Media::StoreStatus)
                    .drop_column(Media::StoreLeaseUntil)
                    .drop_column(Media::StoreError)
                    .drop_column(Media::BlobSha256)
                    .drop_column(Media::StoredAt)
                    .take(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(Blobs::Table).take())
            .await
    }
}
