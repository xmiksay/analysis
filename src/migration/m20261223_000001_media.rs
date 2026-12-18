//! Phase 6 (UI): the images of articles, served through `/api/media/{key}`.
//!
//! - `media`: one row per image URL of a space, registered when an article is
//!   stored (ingest or a manual write); `key` (the public id) = the first 16
//!   hex digits of SHA-256(url) + the URL path's image extension, if any;
//!   `url` ≤ 2048 bytes (longer image URLs stay links). Unique per space by
//!   `url` and by `key`. Rows outlive the news items (an image URL is shared
//!   by articles); nothing but the URL is stored (no bytes).
//! - `sources.images` (`link` | `proxy`, default `proxy`): what becomes of the
//!   images of the source's articles.

use sea_orm_migration::prelude::*;

use super::ddl::{bytes_at_most, matches, one_of, space_fk, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261223_000001_media"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Media {
    Table,
    Id,
    SpaceId,
    Key,
    Url,
    CreatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum Sources {
    Table,
    Images,
}

const KEY: &str = "^[0-9a-f]{16}(\\.(png|jpg|jpeg|gif|webp|avif))?$";

fn media() -> TableCreateStatement {
    use Media as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Key).check(matches(T::Key, KEY)))
        .col(text(T::Url).check(bytes_at_most(T::Url, 2048)))
        .col(stamp(T::CreatedAt))
        .index(Index::create().unique().col(T::SpaceId).col(T::Key))
        .index(Index::create().unique().col(T::SpaceId).col(T::Url))
        .foreign_key(&mut space_fk())
        .take()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(media()).await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Sources::Table)
                    .add_column(
                        text(Sources::Images)
                            .default("proxy")
                            .check(one_of(Sources::Images, &["link", "proxy"])),
                    )
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(Sources::Table)
                    .drop_column(Sources::Images)
                    .take(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(Media::Table).take())
            .await
    }
}
