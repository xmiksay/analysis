//! Phase 14 B: feed tokens.
//!
//! - `feed_tokens`: a member's named read-only credential of the space's
//!   digest feeds (`/feeds/{space}/…`), never of `/api`. `prefix` identifies it
//!   (unique, the lookup key), only the SHA-256 `token_digest` of the secret is
//!   stored. `(space_id, user_id)` references the member's user row `ON DELETE
//!   CASCADE`: a token dies with its member (removal deletes the user).

use sea_orm_migration::prelude::*;

use super::ddl::{chars_between, index, space_fk, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270107_000001_feed_tokens"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum FeedTokens {
    Table,
    Id,
    SpaceId,
    UserId,
    Name,
    Prefix,
    TokenDigest,
    CreatedAt,
    LastUsedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum Users {
    Table,
    SpaceId,
    Id,
}

fn feed_tokens() -> TableCreateStatement {
    use FeedTokens as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(uuid(T::UserId))
        .col(text(T::Name).check(chars_between(T::Name, 1, 100)))
        .col(text(T::Prefix).unique_key())
        .col(
            ColumnDef::new(T::TokenDigest)
                .binary()
                .not_null()
                .unique_key(),
        )
        .col(stamp(T::CreatedAt))
        .col(ColumnDef::new(T::LastUsedAt).timestamp_with_time_zone())
        .foreign_key(&mut space_fk())
        .foreign_key(
            ForeignKey::create()
                .from(T::Table, (T::SpaceId, T::UserId))
                .to(Users::Table, (Users::SpaceId, Users::Id))
                .on_delete(ForeignKeyAction::Cascade),
        )
        .take()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(feed_tokens()).await?;
        // The member's list, and the cascade of a removed member.
        manager
            .create_index(
                index("feed_tokens_user", FeedTokens::Table)
                    .col(FeedTokens::SpaceId)
                    .col(FeedTokens::UserId)
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(FeedTokens::Table).take())
            .await
    }
}
