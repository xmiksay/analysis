//! Phase 9: shares (public read-only snapshots) and their documents.
//!
//! - `shares`: a frozen markdown snapshot of an analysis, news item, overview
//!   page or review (`kind` + `origin`, the record's key), its title, the
//!   news item's source URL, the snapshot time, an optional expiry, the last
//!   public use and the creator (user / token id + label, no foreign key: like
//!   attachments); `token` (43 base64url characters, unique) opens it on the
//!   base host. Indexes: the list order, the shares of one record, the expiry
//!   purge.
//! - `share_images`: the snapshot's frozen images, one blob each, cascading
//!   with the share.
//! - `share_documents`: a generated document of the share per `format`
//!   (`pdf` now; a free-form key, so another format needs no migration), one
//!   blob, cascading with the share.

use sea_orm_migration::prelude::*;

use super::ddl::{
    bytes_at_most, cascade, chars_between, index, matches, one_of, scoped_fk, space_fk, stamp,
    text, uuid,
};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261227_000001_shares"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Shares {
    Table,
    Id,
    SpaceId,
    Token,
    Kind,
    Origin,
    Title,
    Markdown,
    SourceUrl,
    SnapshotAt,
    ExpiresAt,
    LastUsedAt,
    CreatedByUserId,
    CreatedByTokenId,
    CreatedByLabel,
    CreatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum ShareImages {
    Table,
    SpaceId,
    ShareId,
    Sha256,
}

#[derive(DeriveIden, Clone, Copy)]
enum ShareDocuments {
    Table,
    SpaceId,
    ShareId,
    Format,
    Sha256,
    CreatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum Blobs {
    Table,
    SpaceId,
    Sha256,
}

const SHA256: &str = "^[0-9a-f]{64}$";
/// 32 random bytes, base64url without padding.
const TOKEN: &str = "^[A-Za-z0-9_-]{43}$";
const FORMAT: &str = "^[a-z0-9]{1,16}$";
/// 2 MiB of snapshot markdown.
const MARKDOWN_MAX: u32 = 2 * 1024 * 1024;

fn blob_fk<T: IntoIden + Copy + 'static>(table: T, space: T, sha: T) -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from(table, (space, sha))
        .to(Blobs::Table, (Blobs::SpaceId, Blobs::Sha256))
        .take()
}

fn shares() -> TableCreateStatement {
    use Shares as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Token).unique_key().check(matches(T::Token, TOKEN)))
        .col(text(T::Kind).check(one_of(
            T::Kind,
            &["analysis", "news", "overview_page", "review"],
        )))
        .col(text(T::Origin).check(chars_between(T::Origin, 1, 200)))
        .col(text(T::Title).check(chars_between(T::Title, 1, 500)))
        .col(text(T::Markdown).check(bytes_at_most(T::Markdown, MARKDOWN_MAX)))
        .col(
            ColumnDef::new(T::SourceUrl)
                .text()
                .check(bytes_at_most(T::SourceUrl, 2048)),
        )
        .col(stamp(T::SnapshotAt))
        .col(ColumnDef::new(T::ExpiresAt).timestamp_with_time_zone())
        .col(ColumnDef::new(T::LastUsedAt).timestamp_with_time_zone())
        .col(ColumnDef::new(T::CreatedByUserId).uuid())
        .col(ColumnDef::new(T::CreatedByTokenId).uuid())
        .col(text(T::CreatedByLabel).check(chars_between(T::CreatedByLabel, 1, 300)))
        .col(stamp(T::CreatedAt))
        .index(&mut Index::create().unique().col(T::SpaceId).col(T::Id).take())
        .foreign_key(&mut space_fk())
        .take()
}

fn images() -> TableCreateStatement {
    use ShareImages as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(uuid(T::ShareId))
        .col(text(T::Sha256).check(matches(T::Sha256, SHA256)))
        .primary_key(
            Index::create()
                .col(T::SpaceId)
                .col(T::ShareId)
                .col(T::Sha256),
        )
        .foreign_key(&mut cascade(scoped_fk(T::ShareId, Shares::Table)))
        .foreign_key(&mut blob_fk(T::Table, T::SpaceId, T::Sha256))
        .take()
}

fn documents() -> TableCreateStatement {
    use ShareDocuments as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(uuid(T::ShareId))
        .col(text(T::Format).check(matches(T::Format, FORMAT)))
        .col(text(T::Sha256).check(matches(T::Sha256, SHA256)))
        .col(stamp(T::CreatedAt))
        .primary_key(
            Index::create()
                .col(T::SpaceId)
                .col(T::ShareId)
                .col(T::Format),
        )
        .foreign_key(&mut cascade(scoped_fk(T::ShareId, Shares::Table)))
        .foreign_key(&mut blob_fk(T::Table, T::SpaceId, T::Sha256))
        .take()
}

fn indexes() -> Vec<IndexCreateStatement> {
    use Shares as T;
    vec![
        index("shares_space_created", T::Table)
            .col(T::SpaceId)
            .col((T::CreatedAt, IndexOrder::Desc))
            .take(),
        index("shares_origin", T::Table)
            .col(T::SpaceId)
            .col(T::Kind)
            .col(T::Origin)
            .take(),
        index("shares_expires", T::Table)
            .col(T::ExpiresAt)
            .and_where(Expr::col(T::ExpiresAt).is_not_null())
            .take(),
        index("share_images_blob", ShareImages::Table)
            .col(ShareImages::SpaceId)
            .col(ShareImages::Sha256)
            .take(),
        index("share_documents_blob", ShareDocuments::Table)
            .col(ShareDocuments::SpaceId)
            .col(ShareDocuments::Sha256)
            .take(),
    ]
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(shares()).await?;
        manager.create_table(images()).await?;
        manager.create_table(documents()).await?;
        for idx in indexes() {
            manager.create_index(idx).await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in [
            ShareDocuments::Table.into_iden(),
            ShareImages::Table.into_iden(),
            Shares::Table.into_iden(),
        ] {
            manager
                .drop_table(Table::drop().table(table).to_owned())
                .await?;
        }
        Ok(())
    }
}
