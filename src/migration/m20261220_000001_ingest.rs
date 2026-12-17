//! Phase 4 ingest: the `feeds` table (per space, polled by the feed worker),
//! the `news.feed_id` foreign key, the per-feed GUID dedup key and the article
//! fetcher's lease column.
//!
//! - `feeds`: URL unique per space, poll interval 5–1440 minutes, conditional
//!   GET state (`etag`, `last_modified`), the schedule (`next_poll_at`), the
//!   lease of a poll in progress (`poll_lease_until`) and the error state.
//! - `news (space_id, feed_id) → feeds` with `ON DELETE SET NULL (feed_id)`:
//!   deleting a feed keeps its news.
//! - `news_feed_guid`: one item per `(space, feed, guid)` (partial: feed items
//!   with an id only); the canonical URL stays unique per space as before.
//! - `news.article_lease_until`: a worker that claimed a `pending` article holds
//!   it until then; a crashed worker's rows become claimable again after it.
//! - `feeds.articles` (`auto` / `feed` / `fetch`) and `news.article_source`
//!   (`html` / `markdown` / `feed`): the feed content used as the article.

use sea_orm_migration::prelude::*;

use super::ddl::{bytes_at_most, chars_between, index, one_of, space_fk, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261220_000001_ingest"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Feeds {
    Table,
    Id,
    SpaceId,
    Url,
    Title,
    PollIntervalMinutes,
    Enabled,
    Articles,
    Etag,
    LastModified,
    LastPolledAt,
    NextPollAt,
    PollLeaseUntil,
    LastError,
    LastErrorAt,
    ConsecutiveFailures,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum News {
    Table,
    SpaceId,
    FeedId,
    Guid,
    ArticleStatus,
    ArticleLeaseUntil,
    ArticleSource,
    CreatedAt,
}

/// Raw SQL: the builder has no column list for `ON DELETE SET NULL (col)` (a plain
/// `SET NULL` would also clear the NOT NULL `space_id`).
const FEED_FK: &str = "ALTER TABLE news ADD FOREIGN KEY (space_id, feed_id)
    REFERENCES feeds (space_id, id) ON DELETE SET NULL (feed_id)";

/// Raw SQL: the counterpart of [`FEED_FK`] (Postgres' default constraint name).
const DROP_FEED_FK: &str = "ALTER TABLE news DROP CONSTRAINT news_space_id_feed_id_fkey";

fn feeds() -> TableCreateStatement {
    use Feeds as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Url).check(bytes_at_most(T::Url, 2048)))
        .col(
            text(T::Title)
                .default("")
                .check(chars_between(T::Title, 0, 500)),
        )
        .col(
            ColumnDef::new(T::PollIntervalMinutes)
                .integer()
                .not_null()
                .default(60)
                .check(Expr::col(T::PollIntervalMinutes).between(5, 1440)),
        )
        .col(
            ColumnDef::new(T::Enabled)
                .boolean()
                .not_null()
                .default(true),
        )
        .col(
            text(T::Articles)
                .default("auto")
                .check(one_of(T::Articles, &["auto", "feed", "fetch"])),
        )
        .col(
            ColumnDef::new(T::Etag)
                .text()
                .check(bytes_at_most(T::Etag, 1024)),
        )
        .col(
            ColumnDef::new(T::LastModified)
                .text()
                .check(bytes_at_most(T::LastModified, 1024)),
        )
        .col(ColumnDef::new(T::LastPolledAt).timestamp_with_time_zone())
        .col(stamp(T::NextPollAt))
        .col(ColumnDef::new(T::PollLeaseUntil).timestamp_with_time_zone())
        .col(
            ColumnDef::new(T::LastError)
                .text()
                .check(bytes_at_most(T::LastError, 1024)),
        )
        .col(ColumnDef::new(T::LastErrorAt).timestamp_with_time_zone())
        .col(
            ColumnDef::new(T::ConsecutiveFailures)
                .integer()
                .not_null()
                .default(0)
                .check(Expr::col(T::ConsecutiveFailures).gte(0)),
        )
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .index(Index::create().unique().col(T::SpaceId).col(T::Url))
        // The target of `news (space_id, feed_id)`.
        .index(Index::create().unique().col(T::SpaceId).col(T::Id))
        .foreign_key(&mut space_fk())
        .take()
}

fn indexes() -> [IndexCreateStatement; 3] {
    [
        // The poller's claim: enabled feeds by due time, across spaces.
        index("feeds_due", Feeds::Table)
            .col(Feeds::NextPollAt)
            .and_where(Expr::col(Feeds::Enabled).into())
            .take(),
        index("news_feed_guid", News::Table)
            .col(News::SpaceId)
            .col(News::FeedId)
            .col(News::Guid)
            .unique()
            .and_where(
                Expr::col(News::FeedId)
                    .is_not_null()
                    .and(Expr::col(News::Guid).is_not_null()),
            )
            .take(),
        // The article fetcher's claim: pending items, oldest first.
        index("news_article_pending", News::Table)
            .col(News::CreatedAt)
            .and_where(Expr::col(News::ArticleStatus).eq("pending"))
            .take(),
    ]
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(feeds()).await?;
        manager
            .alter_table(
                Table::alter()
                    .table(News::Table)
                    .add_column(ColumnDef::new(News::ArticleLeaseUntil).timestamp_with_time_zone())
                    .add_column(
                        ColumnDef::new(News::ArticleSource)
                            .text()
                            .check(one_of(News::ArticleSource, &["html", "markdown", "feed"])),
                    )
                    .take(),
            )
            .await?;
        manager.get_connection().execute_unprepared(FEED_FK).await?;
        for index in indexes() {
            manager.create_index(index).await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for name in ["news_article_pending", "news_feed_guid"] {
            manager
                .drop_index(Index::drop().name(name).table(News::Table).to_owned())
                .await?;
        }
        manager
            .get_connection()
            .execute_unprepared(DROP_FEED_FK)
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(News::Table)
                    .drop_column(News::ArticleLeaseUntil)
                    .drop_column(News::ArticleSource)
                    .take(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(Feeds::Table).take())
            .await
    }
}
