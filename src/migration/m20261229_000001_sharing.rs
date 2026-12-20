//! Phase 11: public and shared spaces.
//!
//! - `spaces.visibility` (`private | public`, default `private`), `spaces.indexable`
//!   (default `false`: the public pages are `noindex`) and `spaces.description`
//!   (≤ 500 chars, the public directory's line).
//! - `space_grants`: the publisher's read grant to a reader space,
//!   `(publisher_space_id, reader_space_id)` key, `created_at`, `created_by` (a
//!   user of the publisher, no foreign key: the history outlives them); both
//!   spaces cascade; never a space to itself (a check).
//! - `space_follows`: the reader's accepted follow of a publisher,
//!   `(reader_space_id, publisher_space_id)` key, `created_at`, `created_by` (a
//!   user of the reader); both spaces cascade; never itself. Valid while a grant
//!   exists or the publisher is public (the app deletes the others in the
//!   transaction that ends them).
//! - `links.to_space`: the target space of a cross-space link (`/@{space}/…`),
//!   `''` for the record's own space; part of the key (raw SQL: the builder
//!   cannot replace a primary key).

use sea_orm_migration::prelude::*;

use super::ddl::{chars_between, index, one_of, stamp, uuid};
use super::m20261218_000001_auth_spaces::Spaces as SpaceTable;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261229_000001_sharing"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Spaces {
    Table,
    Visibility,
    Indexable,
    Description,
}

#[derive(DeriveIden, Clone, Copy)]
enum SpaceGrants {
    Table,
    PublisherSpaceId,
    ReaderSpaceId,
    CreatedAt,
    CreatedBy,
}

#[derive(DeriveIden, Clone, Copy)]
enum SpaceFollows {
    Table,
    ReaderSpaceId,
    PublisherSpaceId,
    CreatedAt,
    CreatedBy,
}

/// `FOREIGN KEY (col) REFERENCES spaces (id) ON DELETE CASCADE`.
fn space_ref<C: IntoIden>(col: C) -> ForeignKeyCreateStatement {
    ForeignKey::create()
        .from_col(col)
        .to_tbl(SpaceTable::Table)
        .to_col(SpaceTable::Id)
        .on_delete(ForeignKeyAction::Cascade)
        .take()
}

fn grants() -> TableCreateStatement {
    use SpaceGrants as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::PublisherSpaceId))
        .col(uuid(T::ReaderSpaceId))
        .col(stamp(T::CreatedAt))
        .col(ColumnDef::new(T::CreatedBy).uuid().null())
        .primary_key(
            Index::create()
                .col(T::PublisherSpaceId)
                .col(T::ReaderSpaceId),
        )
        .check(Expr::col(T::PublisherSpaceId).ne(Expr::col(T::ReaderSpaceId)))
        .foreign_key(&mut space_ref(T::PublisherSpaceId))
        .foreign_key(&mut space_ref(T::ReaderSpaceId))
        .take()
}

fn follows() -> TableCreateStatement {
    use SpaceFollows as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::ReaderSpaceId))
        .col(uuid(T::PublisherSpaceId))
        .col(stamp(T::CreatedAt))
        .col(ColumnDef::new(T::CreatedBy).uuid().null())
        .primary_key(
            Index::create()
                .col(T::ReaderSpaceId)
                .col(T::PublisherSpaceId),
        )
        .check(Expr::col(T::ReaderSpaceId).ne(Expr::col(T::PublisherSpaceId)))
        .foreign_key(&mut space_ref(T::ReaderSpaceId))
        .foreign_key(&mut space_ref(T::PublisherSpaceId))
        .take()
}

/// The space slug shape (3–40, `[a-z0-9-]`, no edge hyphen) or `''` (own space).
const LINKS_UP: &str = "ALTER TABLE links \
       ADD COLUMN to_space text NOT NULL DEFAULT '' \
         CHECK (to_space = '' OR to_space ~ '^[a-z0-9][a-z0-9-]{1,38}[a-z0-9]$'), \
       DROP CONSTRAINT links_pkey, \
       ADD PRIMARY KEY (space_id, from_kind, from_id, to_space, to_kind, to_key)";
const LINKS_DOWN: &str = "DELETE FROM links WHERE to_space <> ''; \
     ALTER TABLE links DROP CONSTRAINT links_pkey, \
       ADD PRIMARY KEY (space_id, from_kind, from_id, to_kind, to_key), \
       DROP COLUMN to_space";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Spaces::Table)
                    .add_column(
                        ColumnDef::new(Spaces::Visibility)
                            .text()
                            .not_null()
                            .default("private")
                            .check(one_of(Spaces::Visibility, &["private", "public"])),
                    )
                    .add_column(
                        ColumnDef::new(Spaces::Indexable)
                            .boolean()
                            .not_null()
                            .default(false),
                    )
                    .add_column(
                        ColumnDef::new(Spaces::Description)
                            .text()
                            .not_null()
                            .default("")
                            .check(chars_between(Spaces::Description, 0, 500)),
                    )
                    .take(),
            )
            .await?;
        manager.create_table(grants()).await?;
        manager.create_table(follows()).await?;
        // The reader's side of each: its offers, and the cascade of its delete.
        manager
            .create_index(
                index("space_grants_reader", SpaceGrants::Table)
                    .col(SpaceGrants::ReaderSpaceId)
                    .take(),
            )
            .await?;
        manager
            .create_index(
                index("space_follows_publisher", SpaceFollows::Table)
                    .col(SpaceFollows::PublisherSpaceId)
                    .take(),
            )
            .await?;
        // The public directory.
        manager
            .create_index(
                index("spaces_public", Spaces::Table)
                    .col(Spaces::Visibility)
                    .and_where(Expr::col(Spaces::Visibility).eq("public"))
                    .take(),
            )
            .await?;
        manager
            .get_connection()
            .execute_unprepared(LINKS_UP)
            .await?;
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(LINKS_DOWN)
            .await?;
        for table in [
            SpaceFollows::Table.into_iden(),
            SpaceGrants::Table.into_iden(),
        ] {
            manager
                .drop_table(Table::drop().table(table).to_owned())
                .await?;
        }
        manager
            .drop_index(Index::drop().name("spaces_public").to_owned())
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Spaces::Table)
                    .drop_column(Spaces::Visibility)
                    .drop_column(Spaces::Indexable)
                    .drop_column(Spaces::Description)
                    .take(),
            )
            .await
    }
}
