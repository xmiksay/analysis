//! Phase 10: time series.
//!
//! - `series`: a space-global time series, `slug` unique per space (the topic
//!   slug shape), `name` (1–200), `unit` (free text, one line, ≤ 40),
//!   `description` (markdown, ≤ 2000 chars), `point_count` (kept by the point
//!   writes under the series row's lock: the 1 000 000 cap without a count),
//!   timestamps; `(space_id, id)` unique for the scoped keys. ≤ 1000 per
//!   space (an app rule).
//! - `series_topics`: M:N to topics, cascading from both sides.
//! - `series_points`: `(space_id, series_id, ts)` key, `value` a finite
//!   `double precision` (NaN and ±infinity lie outside the `BETWEEN`),
//!   cascading with the series.

use sea_orm_migration::prelude::*;

use super::ddl::{cascade, chars_between, index, matches, scoped_fk, space_fk, stamp, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261228_000001_series"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Series {
    Table,
    Id,
    SpaceId,
    Slug,
    Name,
    Unit,
    Description,
    PointCount,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum SeriesTopics {
    Table,
    SpaceId,
    SeriesId,
    TopicId,
}

#[derive(DeriveIden, Clone, Copy)]
enum SeriesPoints {
    Table,
    SpaceId,
    SeriesId,
    Ts,
    Value,
}

#[derive(DeriveIden, Clone, Copy)]
enum Topics {
    Table,
}

/// The topic / analysis slug shape: `[a-z0-9-]`, 1–80, no edge hyphen.
const SLUG: &str = "^[a-z0-9]([a-z0-9-]{0,78}[a-z0-9])?$";
/// One line: no line break.
const ONE_LINE: &str = "^[^\\n\\r]*$";

fn series() -> TableCreateStatement {
    use Series as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Slug).check(matches(T::Slug, SLUG)))
        .col(text(T::Name).check(chars_between(T::Name, 1, 200)))
        .col(
            text(T::Unit)
                .default("")
                .check(chars_between(T::Unit, 0, 40).and(matches(T::Unit, ONE_LINE))),
        )
        .col(
            text(T::Description)
                .default("")
                .check(chars_between(T::Description, 0, 2000)),
        )
        .col(
            ColumnDef::new(T::PointCount)
                .big_integer()
                .not_null()
                .default(0)
                .check(Expr::col(T::PointCount).gte(0)),
        )
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .index(&mut Index::create().unique().col(T::SpaceId).col(T::Id).take())
        .index(&mut Index::create().unique().col(T::SpaceId).col(T::Slug).take())
        .foreign_key(&mut space_fk())
        .take()
}

fn topics() -> TableCreateStatement {
    use SeriesTopics as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(uuid(T::SeriesId))
        .col(uuid(T::TopicId))
        .primary_key(
            Index::create()
                .col(T::SpaceId)
                .col(T::SeriesId)
                .col(T::TopicId),
        )
        .foreign_key(&mut cascade(scoped_fk(T::SeriesId, Series::Table)))
        .foreign_key(&mut cascade(scoped_fk(T::TopicId, Topics::Table)))
        .take()
}

fn points() -> TableCreateStatement {
    use SeriesPoints as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(uuid(T::SeriesId))
        .col(ColumnDef::new(T::Ts).timestamp_with_time_zone().not_null())
        .col(
            ColumnDef::new(T::Value)
                .double()
                .not_null()
                .check(Expr::col(T::Value).between(-f64::MAX, f64::MAX)),
        )
        .primary_key(Index::create().col(T::SpaceId).col(T::SeriesId).col(T::Ts))
        .foreign_key(&mut cascade(scoped_fk(T::SeriesId, Series::Table)))
        .take()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(series()).await?;
        manager.create_table(topics()).await?;
        manager.create_table(points()).await?;
        manager
            .create_index(
                index("series_topics_topic", SeriesTopics::Table)
                    .col(SeriesTopics::SpaceId)
                    .col(SeriesTopics::TopicId)
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        for table in [
            SeriesPoints::Table.into_iden(),
            SeriesTopics::Table.into_iden(),
            Series::Table.into_iden(),
        ] {
            manager
                .drop_table(Table::drop().table(table).to_owned())
                .await?;
        }
        Ok(())
    }
}
