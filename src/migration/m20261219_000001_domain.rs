//! Phase 3 domain: tags, topics (tree), source relevance (space defaults +
//! topic overrides), news (manual for now; feeds come in phase 4), analyses (+
//! topics, sources, news links, supersede), overview pages and reviews (+
//! versions), and the full-text search over them.
//!
//! Every table carries `space_id`; a cross-row reference is a composite
//! `(space_id, id)` foreign key, so a row can never point into another space.
//! Enumerations are `text` + `CHECK` (as `users.role`).
//!
//! Tags are soft references: `tags text[]` of slugs on topics, news, analyses
//! and pages, no foreign key. Writers keep only slugs that exist in `tags` at
//! save time; deleting a tag leaves the arrays alone and readers resolve them
//! against `tags`.
//!
//! Search: `fts_doc` is an IMMUTABLE wrapper of `to_tsvector('simple',
//! public.unaccent(…))` with a weight, usable in the stored generated `tsv`
//! columns; queries use `websearch_to_tsquery('simple', fts_unaccent(q))`. The
//! functions reference only `public.unaccent` and the catalog, never this
//! schema, so they behave the same whatever the `search_path`. The text search
//! configuration `fts_headline` (simple + unaccent) is only for `ts_headline`:
//! it matches unaccented query lexemes against the original text, so a snippet
//! keeps its diacritics and still highlights them.

use sea_orm_migration::prelude::*;

use super::ddl::index;
use super::domain_idens::*;
use super::domain_tables::*;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261219_000001_domain"
    }
}

/// Raw SQL: the builder has no statements for SQL functions or text search
/// configurations. `array_to_string` is only STABLE in general; for `text[]` its
/// result is fixed, so the wrapper may be IMMUTABLE (as generated columns need).
const FUNCTIONS: &str = r#"
CREATE FUNCTION fts_unaccent(text) RETURNS text
    LANGUAGE sql IMMUTABLE PARALLEL SAFE STRICT
    AS $$ SELECT public.unaccent('public.unaccent'::regdictionary, $1) $$;
CREATE FUNCTION fts_doc(text, "char") RETURNS tsvector
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    AS $$ SELECT setweight(to_tsvector('simple'::regconfig,
        public.unaccent('public.unaccent'::regdictionary, coalesce($1, ''))), $2) $$;
CREATE FUNCTION fts_doc(text[], "char") RETURNS tsvector
    LANGUAGE sql IMMUTABLE PARALLEL SAFE
    AS $$ SELECT setweight(to_tsvector('simple'::regconfig,
        public.unaccent('public.unaccent'::regdictionary, coalesce(array_to_string($1, ' '), ''))), $2) $$;
CREATE TEXT SEARCH CONFIGURATION fts_headline (COPY = simple);
ALTER TEXT SEARCH CONFIGURATION fts_headline
    ALTER MAPPING FOR hword, hword_part, word WITH public.unaccent, simple;
"#;

/// Raw SQL: the counterpart of [`FUNCTIONS`].
const DROP_FUNCTIONS: &str = r#"
DROP TEXT SEARCH CONFIGURATION fts_headline;
DROP FUNCTION fts_doc(text[], "char");
DROP FUNCTION fts_doc(text, "char");
DROP FUNCTION fts_unaccent(text);
"#;

/// Raw SQL: the builder has no column list for `ON DELETE SET NULL (col)` (a plain
/// `SET NULL` would also clear the NOT NULL `space_id`).
const SUPERSEDES_FK: &str = "ALTER TABLE analyses ADD FOREIGN KEY (space_id, supersedes_id)
    REFERENCES analyses (space_id, id) ON DELETE SET NULL (supersedes_id)";

/// Raw SQL: the builder cannot make a foreign key DEFERRABLE. A page and its first
/// version are written in one transaction, each pointing at the other.
const VERSION_FK: &str = "ALTER TABLE pages ADD FOREIGN KEY (space_id, version_id)
    REFERENCES page_versions (space_id, id) DEFERRABLE INITIALLY DEFERRED";

fn tables() -> [TableCreateStatement; 12] {
    use {AnalysisNews as AN, AnalysisTopics as AT, NewsTopics as NT};
    [
        tags(),
        topics(),
        source_relevance(),
        topic_source_relevance(),
        news(),
        link(
            NT::Table,
            NT::NewsId,
            News::Table,
            NT::TopicId,
            Topics::Table,
        ),
        analyses(),
        link(
            AT::Table,
            AT::AnalysisId,
            Analyses::Table,
            AT::TopicId,
            Topics::Table,
        ),
        analysis_sources(),
        link(
            AN::Table,
            AN::AnalysisId,
            Analyses::Table,
            AN::NewsId,
            News::Table,
        ),
        pages(),
        page_versions(),
    ]
}

fn on<T: IntoIden + 'static, C: IntoIden + 'static>(
    name: &str,
    table: T,
    cols: impl IntoIterator<Item = C>,
) -> IndexCreateStatement {
    let mut index = index(name, table);
    for col in cols {
        index.col(col);
    }
    index
}

fn gin<T: IntoIden + 'static, C: IntoIden + 'static>(
    name: &str,
    table: T,
    col: C,
) -> IndexCreateStatement {
    index(name, table).col(col).full_text().take()
}

fn indexes() -> Vec<IndexCreateStatement> {
    use {AnalysisNews as AN, AnalysisTopics as AT, NewsTopics as NT, PageVersions as PV};
    let published = Func::coalesce([
        Expr::col(News::PublishedAt).into(),
        Expr::col(News::CreatedAt).into(),
    ]);
    vec![
        on(
            "topics_parent",
            Topics::Table,
            [Topics::SpaceId, Topics::ParentId],
        ),
        gin("topics_tags", Topics::Table, Topics::Tags),
        on(
            "topic_source_relevance_space",
            TopicSourceRelevance::Table,
            [TopicSourceRelevance::SpaceId, TopicSourceRelevance::TopicId],
        ),
        on(
            "news_space_status",
            News::Table,
            [News::SpaceId, News::Status],
        ),
        on("news_space_time", News::Table, [News::SpaceId])
            .col((published, IndexOrder::Desc))
            .take(),
        gin("news_tsv", News::Table, News::Tsv),
        gin("news_tags", News::Table, News::Tags),
        on("news_topics_topic", NT::Table, [NT::SpaceId, NT::TopicId]),
        on(
            "analyses_space_updated",
            Analyses::Table,
            [Analyses::SpaceId],
        )
        .col((Analyses::UpdatedAt, IndexOrder::Desc))
        .take(),
        on(
            "analyses_supersedes",
            Analyses::Table,
            [Analyses::SpaceId, Analyses::SupersedesId],
        ),
        gin("analyses_tags", Analyses::Table, Analyses::Tags),
        gin("analyses_tsv", Analyses::Table, Analyses::Tsv),
        on(
            "analysis_topics_topic",
            AT::Table,
            [AT::SpaceId, AT::TopicId],
        ),
        on("analysis_news_news", AN::Table, [AN::SpaceId, AN::NewsId]),
        on("pages_one_review", Pages::Table, [Pages::TopicId])
            .unique()
            .and_where(Expr::col(Pages::Kind).eq("review"))
            .take(),
        on(
            "pages_space_topic",
            Pages::Table,
            [Pages::SpaceId, Pages::TopicId],
        ),
        gin("pages_tsv", Pages::Table, Pages::Tsv),
        gin("pages_tags", Pages::Table, Pages::Tags),
        on("page_versions_page", PV::Table, [PV::PageId])
            .col((PV::CreatedAt, IndexOrder::Desc))
            .take(),
    ]
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(FUNCTIONS).await?;
        for table in tables() {
            manager.create_table(table).await?;
        }
        db.execute_unprepared(SUPERSEDES_FK).await?;
        db.execute_unprepared(VERSION_FK).await?;
        for index in indexes() {
            manager.create_index(index).await?;
        }
        Ok(())
    }

    // Dropping a table drops its indexes and foreign keys; `page_versions` goes first
    // with CASCADE because of the cyclic page <-> version keys.
    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .drop_table(Table::drop().table(PageVersions::Table).cascade().take())
            .await?;
        let tables: [DynIden; 11] = [
            Pages::Table.into_iden(),
            AnalysisNews::Table.into_iden(),
            AnalysisSources::Table.into_iden(),
            AnalysisTopics::Table.into_iden(),
            Analyses::Table.into_iden(),
            NewsTopics::Table.into_iden(),
            News::Table.into_iden(),
            TopicSourceRelevance::Table.into_iden(),
            SourceRelevance::Table.into_iden(),
            Topics::Table.into_iden(),
            Tags::Table.into_iden(),
        ];
        for table in tables {
            manager
                .drop_table(Table::drop().table(table).take())
                .await?;
        }
        manager
            .get_connection()
            .execute_unprepared(DROP_FUNCTIONS)
            .await
            .map(drop)
    }
}
