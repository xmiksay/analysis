//! Phase 6 (UI): the internal links of the records' markdown.
//!
//! `links`: one row per source record and distinct target — `from_kind`
//! (`analysis | overview_page | review | news`) + `from_id` (the row), `to_kind`
//! (`analysis | news | topic | overview_page | review`) + `to_key` (slug, news
//! id, `{topic}/{page}`, a review's topic slug). Targets are keys, not foreign
//! keys: a link to a missing record is kept and resolves once it exists.
//! Sources cascade: the stored generated columns `analysis_id`, `page_id`
//! (pages and reviews) and `news_id` carry `from_id` for their kind only (else
//! `NULL`, which a foreign key does not check), each a scoped foreign key
//! `ON DELETE CASCADE` with a partial index for the cascade's lookup.
//! `links_target (space_id, to_kind, to_key)` serves the backlinks.

use sea_orm_migration::prelude::*;

use super::ddl::{chars_between, index, one_of, scoped_fk, space_fk, text, uuid};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261224_000001_links"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Links {
    Table,
    SpaceId,
    FromKind,
    FromId,
    ToKind,
    ToKey,
    AnalysisId,
    PageId,
    NewsId,
}

#[derive(DeriveIden, Clone, Copy)]
enum Analyses {
    Table,
}

#[derive(DeriveIden, Clone, Copy)]
enum Pages {
    Table,
}

#[derive(DeriveIden, Clone, Copy)]
enum News {
    Table,
}

/// `uuid GENERATED ALWAYS AS (CASE WHEN from_kind IN (…) THEN from_id END) STORED`.
fn source_id(col: Links, kinds: &str) -> ColumnDef {
    ColumnDef::new(col)
        .uuid()
        .generated(
            Expr::cust(format!("CASE WHEN from_kind IN ({kinds}) THEN from_id END")),
            true,
        )
        .take()
}

fn cascade(mut fk: ForeignKeyCreateStatement) -> ForeignKeyCreateStatement {
    fk.on_delete(ForeignKeyAction::Cascade).take()
}

fn links() -> TableCreateStatement {
    use Links as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(text(T::FromKind).check(one_of(
            T::FromKind,
            &["analysis", "overview_page", "review", "news"],
        )))
        .col(uuid(T::FromId))
        .col(text(T::ToKind).check(one_of(
            T::ToKind,
            &["analysis", "news", "topic", "overview_page", "review"],
        )))
        // The longest key: `{topic}/{page}`, two slugs of ≤ 80.
        .col(text(T::ToKey).check(chars_between(T::ToKey, 1, 161)))
        .col(source_id(T::AnalysisId, "'analysis'"))
        .col(source_id(T::PageId, "'overview_page', 'review'"))
        .col(source_id(T::NewsId, "'news'"))
        .primary_key(
            Index::create()
                .col(T::SpaceId)
                .col(T::FromKind)
                .col(T::FromId)
                .col(T::ToKind)
                .col(T::ToKey),
        )
        .foreign_key(&mut space_fk())
        .foreign_key(&mut cascade(scoped_fk(T::AnalysisId, Analyses::Table)))
        .foreign_key(&mut cascade(scoped_fk(T::PageId, Pages::Table)))
        .foreign_key(&mut cascade(scoped_fk(T::NewsId, News::Table)))
        .take()
}

/// A partial index `(space_id, col) WHERE col IS NOT NULL`: the cascade's
/// `DELETE … WHERE space_id = $1 AND col = $2`.
fn source_index(name: &str, col: Links) -> IndexCreateStatement {
    index(name, Links::Table)
        .col(Links::SpaceId)
        .col(col)
        .and_where(Expr::col(col).is_not_null())
        .take()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(links()).await?;
        for idx in [
            index("links_target", Links::Table)
                .col(Links::SpaceId)
                .col(Links::ToKind)
                .col(Links::ToKey)
                .take(),
            source_index("links_analysis", Links::AnalysisId),
            source_index("links_page", Links::PageId),
            source_index("links_news", Links::NewsId),
        ] {
            manager.create_index(idx).await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(Links::Table).take())
            .await
    }
}
