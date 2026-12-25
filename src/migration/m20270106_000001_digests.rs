//! Phase 14 A: run digests.
//!
//! - `digests`: one per routine run of a space, keyed by `run` (the run's
//!   start, whole seconds: `UNIQUE (space_id, run)`), with `title` (one line),
//!   `summary` (≤ 300 characters), `body` (markdown, ≤ 200 KiB), the structured
//!   links — `pages` (`[{topic, page, version_id}]`, `page` `null` for a review),
//!   `analyses` and `series` (slugs) — and `markets`, the snapshot of the pinned
//!   series frozen at the write, and `refs`: what its texts show of the space
//!   (image paths, chart blocks), so a shared image or chart is checked by a
//!   GIN lookup instead of a scan of every body. A generated `tsv` (title A,
//!   summary B, body C) with its GIN index; the list reads
//!   `UNIQUE (space_id, run)` backwards.
//! - `links`: `digest` as a source (`from_kind`, the generated `digest_id`
//!   cascading with it) and as a target, and `series` as a target (`to_kind`).

use sea_orm_migration::prelude::*;

use super::ddl::{
    bytes_at_most, chars_between, index, matches, space_fk, stamp, text, text_array, uuid,
};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20270106_000001_digests"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Digests {
    Table,
    Id,
    SpaceId,
    Run,
    Title,
    Summary,
    Body,
    Pages,
    Analyses,
    Series,
    Markets,
    Refs,
    CreatedAt,
    UpdatedAt,
    Tsv,
}

#[derive(DeriveIden, Clone, Copy)]
enum Links {
    Table,
    SpaceId,
    DigestId,
}

const BODY_MAX: u32 = 204_800;
/// One line: no line break.
const ONE_LINE: &str = "^[^\\n\\r]*$";
/// Structured links of one digest.
const PAGES_MAX: u32 = 100;
const ANALYSES_MAX: u32 = 200;
const SERIES_MAX: u32 = 200;

/// `jsonb NOT NULL` holding a JSON value of `kind` (`array`, `object`).
fn json(col: Digests, kind: &str) -> ColumnDef {
    ColumnDef::new(col)
        .json_binary()
        .not_null()
        .check(Expr::cust(format!(
            "jsonb_typeof({}) = '{kind}'",
            col.to_string()
        )))
        .take()
}

fn digests() -> TableCreateStatement {
    use Digests as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(ColumnDef::new(T::Run).timestamp_with_time_zone().not_null())
        .col(text(T::Title).check(chars_between(T::Title, 1, 200).and(matches(T::Title, ONE_LINE))))
        .col(text(T::Summary).check(chars_between(T::Summary, 0, 300)))
        .col(text(T::Body).check(bytes_at_most(T::Body, BODY_MAX)))
        .col(json(T::Pages, "array").check(Expr::cust(format!(
            "jsonb_array_length(pages) <= {PAGES_MAX}"
        ))))
        .col(text_array(T::Analyses, ANALYSES_MAX))
        .col(text_array(T::Series, SERIES_MAX))
        .col(json(T::Markets, "object"))
        .col(
            ColumnDef::new(T::Refs)
                .array(ColumnType::Text)
                .not_null()
                .default(Expr::cust("'{}'")),
        )
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .col(
            ColumnDef::new(T::Tsv)
                .custom(Alias::new("tsvector"))
                .generated(
                    Expr::cust(
                        "fts_doc(title, 'A') || fts_doc(summary, 'B') || fts_doc(body, 'C')",
                    ),
                    true,
                ),
        )
        .index(Index::create().unique().col(T::SpaceId).col(T::Id))
        .index(Index::create().unique().col(T::SpaceId).col(T::Run))
        .foreign_key(&mut space_fk())
        .take()
}

// Raw SQL: the builder cannot replace a column's check.
const LINKS_UP: &str = "ALTER TABLE links DROP CONSTRAINT links_from_kind_check, \
       ADD CONSTRAINT links_from_kind_check CHECK (from_kind IN \
         ('analysis', 'overview_page', 'review', 'news', 'attachment', 'digest')), \
       DROP CONSTRAINT links_to_kind_check, \
       ADD CONSTRAINT links_to_kind_check CHECK (to_kind IN \
         ('analysis', 'news', 'topic', 'overview_page', 'review', 'attachment', 'series', \
          'digest'))";
const LINKS_DOWN: &str = "DELETE FROM links \
       WHERE from_kind = 'digest' OR to_kind IN ('series', 'digest'); \
     ALTER TABLE links DROP CONSTRAINT links_from_kind_check, \
       ADD CONSTRAINT links_from_kind_check CHECK (from_kind IN \
         ('analysis', 'overview_page', 'review', 'news', 'attachment')), \
       DROP CONSTRAINT links_to_kind_check, \
       ADD CONSTRAINT links_to_kind_check CHECK (to_kind IN \
         ('analysis', 'news', 'topic', 'overview_page', 'review', 'attachment'))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(digests()).await?;
        manager
            .create_index(
                index("digests_tsv", Digests::Table)
                    .col(Digests::Tsv)
                    .full_text()
                    .take(),
            )
            .await?;
        manager
            .create_index(
                index("digests_refs", Digests::Table)
                    .col(Digests::Refs)
                    .full_text()
                    .take(),
            )
            .await?;
        manager
            .get_connection()
            .execute_unprepared(LINKS_UP)
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Links::Table)
                    .add_column(ColumnDef::new(Links::DigestId).uuid().generated(
                        Expr::cust("CASE WHEN from_kind IN ('digest') THEN from_id END"),
                        true,
                    ))
                    .add_foreign_key(
                        TableForeignKey::new()
                            .from_tbl(Links::Table)
                            .from_col(Links::SpaceId)
                            .from_col(Links::DigestId)
                            .to_tbl(Digests::Table)
                            .to_col(Digests::SpaceId)
                            .to_col(Digests::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .take(),
            )
            .await?;
        manager
            .create_index(
                index("links_digest", Links::Table)
                    .col(Links::SpaceId)
                    .col(Links::DigestId)
                    .and_where(Expr::col(Links::DigestId).is_not_null())
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .get_connection()
            .execute_unprepared(LINKS_DOWN)
            .await?;
        // Dropping the column drops its index and foreign key.
        manager
            .alter_table(
                Table::alter()
                    .table(Links::Table)
                    .drop_column(Links::DigestId)
                    .take(),
            )
            .await?;
        manager
            .drop_table(Table::drop().table(Digests::Table).take())
            .await
    }
}
