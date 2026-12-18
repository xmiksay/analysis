//! Phase 4b sources: one space-global record per source domain (exact match,
//! normalized: lowercase, punycode, no `www.`), its relevance and what the
//! article fetcher does for that site. `source_relevance` becomes `sources`
//! (its rows keep their relevance, the new columns take their defaults);
//! the topic overrides (`topic_source_relevance`) are dropped. The index
//! `news_space_domain` serves a domain-wide refetch.
//!
//! - `include` / `exclude`: CSS selectors (≤ 20 each; each ≤ 200 characters and
//!   parsed by the API, not checked here).
//! - `try_md_variant`: request the page's `.md` URL first.
//! - `user_agent` (≤ 200) / `accept_language` (≤ 100): printable ASCII header values.
//! - `fetch_articles`: `false` → articles of the site are never fetched (nor
//!   with `relevance = ignore`, an app rule).

use sea_orm_migration::prelude::*;

use super::ddl::{chars_between, index, matches, stamp, text_array};
use super::domain_tables::topic_source_relevance;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261221_000001_sources"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Sources {
    Table,
    Include,
    Exclude,
    TryMdVariant,
    UserAgent,
    AcceptLanguage,
    FetchArticles,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum SourceRelevance {
    Table,
}

#[derive(DeriveIden, Clone, Copy)]
enum News {
    Table,
    SpaceId,
    Domain,
}

#[derive(DeriveIden, Clone, Copy)]
enum TopicSourceRelevance {
    Table,
    SpaceId,
    TopicId,
}

const NEWS_SPACE_DOMAIN: &str = "news_space_domain";

/// Printable ASCII (a header value without controls).
const PRINTABLE: &str = "^[ -~]+$";

/// Raw SQL: the builder cannot rename constraints. These get the default names
/// of a table created as `sources` — all of them on Postgres 17 (production,
/// CI); on 18 the named NOT NULL constraints keep `source_relevance_*_not_null`.
const RENAME_CONSTRAINTS: &str = "ALTER TABLE sources
        RENAME CONSTRAINT source_relevance_pkey TO sources_pkey;
    ALTER TABLE sources
        RENAME CONSTRAINT source_relevance_space_id_fkey TO sources_space_id_fkey;
    ALTER TABLE sources
        RENAME CONSTRAINT source_relevance_domain_check TO sources_domain_check;
    ALTER TABLE sources
        RENAME CONSTRAINT source_relevance_relevance_check TO sources_relevance_check";

/// Raw SQL: the counterpart of [`RENAME_CONSTRAINTS`].
const RESTORE_CONSTRAINTS: &str = "ALTER TABLE source_relevance
        RENAME CONSTRAINT sources_pkey TO source_relevance_pkey;
    ALTER TABLE source_relevance
        RENAME CONSTRAINT sources_space_id_fkey TO source_relevance_space_id_fkey;
    ALTER TABLE source_relevance
        RENAME CONSTRAINT sources_domain_check TO source_relevance_domain_check;
    ALTER TABLE source_relevance
        RENAME CONSTRAINT sources_relevance_check TO source_relevance_relevance_check";

fn header<C: IntoIden + Copy + 'static>(col: C, max: u32) -> ColumnDef {
    ColumnDef::new(col)
        .text()
        .check(chars_between(col, 1, max).and(matches(col, PRINTABLE)))
        .take()
}

fn flag<C: IntoIden>(col: C, default: bool) -> ColumnDef {
    ColumnDef::new(col)
        .boolean()
        .not_null()
        .default(default)
        .take()
}

fn add_settings() -> TableAlterStatement {
    use Sources as T;
    Table::alter()
        .table(T::Table)
        .add_column(text_array(T::Include, 20))
        .add_column(text_array(T::Exclude, 20))
        .add_column(flag(T::TryMdVariant, false))
        .add_column(header(T::UserAgent, 200))
        .add_column(header(T::AcceptLanguage, 100))
        .add_column(flag(T::FetchArticles, true))
        .add_column(stamp(T::CreatedAt))
        .take()
}

fn drop_settings() -> TableAlterStatement {
    use Sources as T;
    let mut alter = Table::alter().table(T::Table).take();
    for col in [
        T::Include,
        T::Exclude,
        T::TryMdVariant,
        T::UserAgent,
        T::AcceptLanguage,
        T::FetchArticles,
        T::CreatedAt,
    ] {
        alter.drop_column(col);
    }
    alter
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(TopicSourceRelevance::Table).take())
            .await?;
        manager
            .rename_table(
                Table::rename()
                    .table(SourceRelevance::Table, Sources::Table)
                    .take(),
            )
            .await?;
        manager
            .get_connection()
            .execute_unprepared(RENAME_CONSTRAINTS)
            .await?;
        manager.alter_table(add_settings()).await?;
        // A kept row was "created" when it was last set.
        let stamps = Query::update()
            .table(Sources::Table)
            .value(Sources::CreatedAt, Expr::col(Sources::UpdatedAt))
            .to_owned();
        manager.exec_stmt(stamps).await?;
        manager
            .create_index(
                index(NEWS_SPACE_DOMAIN, News::Table)
                    .col(News::SpaceId)
                    .col(News::Domain)
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_index(
                Index::drop()
                    .name(NEWS_SPACE_DOMAIN)
                    .table(News::Table)
                    .to_owned(),
            )
            .await?;
        manager.alter_table(drop_settings()).await?;
        manager
            .rename_table(
                Table::rename()
                    .table(Sources::Table, SourceRelevance::Table)
                    .take(),
            )
            .await?;
        manager
            .get_connection()
            .execute_unprepared(RESTORE_CONSTRAINTS)
            .await?;
        manager.create_table(topic_source_relevance()).await?;
        use TopicSourceRelevance as T;
        manager
            .create_index(
                index("topic_source_relevance_space", T::Table)
                    .col(T::SpaceId)
                    .col(T::TopicId)
                    .take(),
            )
            .await
    }
}
