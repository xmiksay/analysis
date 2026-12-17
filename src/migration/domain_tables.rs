//! The tables of `m20261219_000001_domain` (frozen with it).
//!
//! Constraint names are left to Postgres' defaults (`{table}_pkey`,
//! `{table}_{cols}_key`, `{table}_{cols}_fkey`, `{table}_{col}_check`,
//! `{table}_check` for the one table-level check).

use sea_orm_migration::prelude::*;

use super::ddl::{
    bytes_at_most, chars_between, lowercase, matches, one_of, scoped_fk, space_fk, stamp, text,
    text_array, uuid,
};
use super::domain_idens::*;

const SLUG: &str = "^[a-z0-9]([a-z0-9-]{0,78}[a-z0-9])?$";
const RELEVANCE: &[&str] = &["ignore", "low", "normal", "high", "primary"];
/// A text body (analysis, page, version): 200 KiB.
const BODY_MAX: u32 = 204_800;

/// The stored full-text document of a row (`fts_doc` is created by the migration).
fn tsv<C: IntoIden>(col: C, doc: &str) -> ColumnDef {
    ColumnDef::new(col)
        .custom(Alias::new("tsvector"))
        .generated(Expr::cust(doc), true)
        .take()
}

fn slug<C: IntoIden + Copy + 'static>(col: C) -> ColumnDef {
    text(col).check(matches(col, SLUG)).take()
}

fn title<C: IntoIden + Copy + 'static>(col: C, max: u32) -> ColumnDef {
    text(col).check(chars_between(col, 1, max)).take()
}

fn body<C: IntoIden + Copy + 'static>(col: C) -> ColumnDef {
    text(col).check(bytes_at_most(col, BODY_MAX)).take()
}

fn empty_text<C: IntoIden>(col: C) -> ColumnDef {
    text(col).default("").take()
}

fn domain<C: IntoIden + Copy + 'static>(col: C) -> ColumnDef {
    text(col)
        .check(lowercase(col).and(chars_between(col, 1, 253)))
        .take()
}

/// `UNIQUE (space_id, id)`: the target of every scoped foreign key.
fn scoped_key<S: IntoIden, I: IntoIden>(space_id: S, id: I) -> IndexCreateStatement {
    Index::create().unique().col(space_id).col(id).take()
}

fn cascade(mut fk: ForeignKeyCreateStatement) -> ForeignKeyCreateStatement {
    fk.on_delete(ForeignKeyAction::Cascade).take()
}

/// A link table `(space_id, a, b)`, keyed `(a, b)`, cascading from both sides.
pub fn link<T, A, B, RA, RB>(table: T, a: A, a_ref: RA, b: B, b_ref: RB) -> TableCreateStatement
where
    T: IntoIden + 'static,
    A: IntoIden + Copy + 'static,
    B: IntoIden + Copy + 'static,
    RA: IntoIden + 'static,
    RB: IntoIden + 'static,
{
    Table::create()
        .table(table)
        .col(uuid(Alias::new("space_id")))
        .col(uuid(a))
        .col(uuid(b))
        .primary_key(Index::create().col(a).col(b))
        .foreign_key(&mut cascade(scoped_fk(a, a_ref)))
        .foreign_key(&mut cascade(scoped_fk(b, b_ref)))
        .take()
}

/// Space-global tags. A slug is immutable (no rename); the description tells the
/// agent when to use the tag.
pub fn tags() -> TableCreateStatement {
    use Tags as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(text(T::Slug).check(matches(T::Slug, "^[a-z0-9]([a-z0-9-]{0,38}[a-z0-9])?$")))
        .col(title(T::Name, 80))
        .col(empty_text(T::Description).check(bytes_at_most(T::Description, 4096)))
        .col(text(T::Color).check(matches(T::Color, "^#[0-9a-f]{6}$")))
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .primary_key(Index::create().col(T::SpaceId).col(T::Slug))
        .foreign_key(&mut space_fk())
        .take()
}

pub fn topics() -> TableCreateStatement {
    use Topics as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(ColumnDef::new(T::ParentId).uuid())
        .col(slug(T::Slug))
        .col(title(T::Title, 200))
        .col(empty_text(T::Description))
        .col(ColumnDef::new(T::Position).integer().not_null().default(0))
        .col(text_array(T::Tags, 20))
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .index(Index::create().unique().col(T::SpaceId).col(T::Slug))
        .index(&mut scoped_key(T::SpaceId, T::Id))
        .foreign_key(&mut space_fk())
        // NO ACTION: a topic with children cannot be deleted (the app answers 409 first).
        .foreign_key(&mut scoped_fk(T::ParentId, T::Table))
        .check(Expr::col(T::ParentId).ne(Expr::col(T::Id)))
        .take()
}

pub fn source_relevance() -> TableCreateStatement {
    use SourceRelevance as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(domain(T::Domain))
        .col(text(T::Relevance).check(one_of(T::Relevance, RELEVANCE)))
        .col(stamp(T::UpdatedAt))
        .primary_key(Index::create().col(T::SpaceId).col(T::Domain))
        .foreign_key(&mut space_fk())
        .take()
}

pub fn topic_source_relevance() -> TableCreateStatement {
    use TopicSourceRelevance as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(uuid(T::TopicId))
        .col(domain(T::Domain))
        .col(text(T::Relevance).check(one_of(T::Relevance, RELEVANCE)))
        .col(stamp(T::UpdatedAt))
        .primary_key(Index::create().col(T::TopicId).col(T::Domain))
        .foreign_key(&mut cascade(scoped_fk(T::TopicId, Topics::Table)))
        .take()
}

/// `feed_id`: the feed of phase 4 (no foreign key until that table exists); NULL =
/// manual. URLs are capped (also by the API): the unique btree key must stay small.
pub fn news() -> TableCreateStatement {
    use News as T;
    let states = ["new", "triaged", "ignored", "analyzed"];
    let article_states = ["pending", "ok", "failed", "none"];
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(ColumnDef::new(T::FeedId).uuid())
        .col(
            ColumnDef::new(T::Guid)
                .text()
                .check(bytes_at_most(T::Guid, 1024)),
        )
        .col(text(T::Url).check(bytes_at_most(T::Url, 2048)))
        .col(text(T::CanonicalUrl).check(bytes_at_most(T::CanonicalUrl, 2048)))
        .col(text(T::Domain))
        .col(title(T::Title, 500))
        .col(empty_text(T::Summary))
        .col(ColumnDef::new(T::PublishedAt).timestamp_with_time_zone())
        .col(
            text(T::Status)
                .default("new")
                .check(one_of(T::Status, &states)),
        )
        .col(ColumnDef::new(T::ArticleMarkdown).text())
        .col(
            text(T::ArticleStatus)
                .default("none")
                .check(one_of(T::ArticleStatus, &article_states)),
        )
        .col(ColumnDef::new(T::ArticleError).text())
        .col(text_array(T::Tags, 20))
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        // The article is cut for the index: a tsvector is limited to 1 MB.
        .col(tsv(
            T::Tsv,
            "fts_doc(title, 'A') || fts_doc(summary, 'B') \
             || fts_doc(left(article_markdown, 200000), 'C')",
        ))
        .index(
            Index::create()
                .unique()
                .col(T::SpaceId)
                .col(T::CanonicalUrl),
        )
        .index(&mut scoped_key(T::SpaceId, T::Id))
        .foreign_key(&mut space_fk())
        .take()
}

/// `supersedes_id`'s foreign key is added by the migration (raw SQL).
pub fn analyses() -> TableCreateStatement {
    use Analyses as T;
    let states = ["active", "superseded", "retracted"];
    let relevance = ["low", "normal", "high", "critical"];
    let impact = ["positive", "negative", "neutral", "mixed"];
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(slug(T::Slug))
        .col(title(T::Title, 200))
        .col(empty_text(T::Summary))
        .col(body(T::Body))
        .col(
            text(T::Status)
                .default("active")
                .check(one_of(T::Status, &states)),
        )
        .col(ColumnDef::new(T::SupersedesId).uuid())
        .col(text(T::Relevance).check(one_of(T::Relevance, &relevance)))
        .col(text(T::Impact).check(one_of(T::Impact, &impact)))
        .col(text(T::Confidence).check(one_of(T::Confidence, &["low", "medium", "high"])))
        .col(text_array(T::Tags, 20))
        // Free-form descriptors for search (tags are filters, not indexed text).
        .col(text_array(T::Keywords, 30))
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .col(tsv(
            T::Tsv,
            "fts_doc(title, 'A') || fts_doc(summary, 'B') || fts_doc(keywords, 'B') \
             || fts_doc(body, 'C')",
        ))
        .index(Index::create().unique().col(T::SpaceId).col(T::Slug))
        .index(&mut scoped_key(T::SpaceId, T::Id))
        .foreign_key(&mut space_fk())
        .check(Expr::col(T::SupersedesId).ne(Expr::col(T::Id)))
        .take()
}

pub fn analysis_sources() -> TableCreateStatement {
    use AnalysisSources as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(uuid(T::AnalysisId))
        .col(ColumnDef::new(T::Position).integer().not_null())
        .col(text(T::Url).check(bytes_at_most(T::Url, 2048)))
        .col(text(T::Domain))
        .col(empty_text(T::Title))
        .col(ColumnDef::new(T::PublishedAt).timestamp_with_time_zone())
        .primary_key(Index::create().col(T::AnalysisId).col(T::Position))
        .foreign_key(&mut cascade(scoped_fk(T::AnalysisId, Analyses::Table)))
        .take()
}

/// An overview page (kind `page`: slug + title) or the topic's review (kind `review`:
/// one per topic, no slug / title). The row holds the current version's text (indexed
/// for search) and its id / time; `page_versions` keeps the history. `version_id`'s
/// foreign key is added by the migration (raw SQL).
pub fn pages() -> TableCreateStatement {
    use Pages as T;
    let is_page = Expr::col(T::Kind).eq("page");
    let named = Expr::col(T::Slug)
        .is_not_null()
        .and(Expr::col(T::Title).is_not_null());
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(uuid(T::TopicId))
        .col(text(T::Kind).check(one_of(T::Kind, &["page", "review"])))
        .col(ColumnDef::new(T::Slug).text().check(matches(T::Slug, SLUG)))
        .col(
            ColumnDef::new(T::Title)
                .text()
                .check(chars_between(T::Title, 1, 200)),
        )
        .col(ColumnDef::new(T::Position).integer().not_null().default(0))
        .col(empty_text(T::Summary))
        .col(body(T::Body))
        .col(uuid(T::VersionId))
        .col(
            ColumnDef::new(T::VersionAt)
                .timestamp_with_time_zone()
                .not_null(),
        )
        // On the page, not per version: a retag is not a new version.
        .col(text_array(T::Tags, 20))
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .col(tsv(
            T::Tsv,
            "fts_doc(title, 'A') || fts_doc(summary, 'B') || fts_doc(body, 'C')",
        ))
        .index(Index::create().unique().col(T::TopicId).col(T::Slug))
        .index(&mut scoped_key(T::SpaceId, T::Id))
        .foreign_key(&mut cascade(scoped_fk(T::TopicId, Topics::Table)))
        .check(Expr::expr(is_page).eq(named))
        .take()
}

/// author: the user or API token that wrote it (no foreign key: the history outlives
/// them) and its display label at that time.
pub fn page_versions() -> TableCreateStatement {
    use PageVersions as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(uuid(T::PageId))
        .col(empty_text(T::Summary))
        .col(body(T::Body))
        .col(ColumnDef::new(T::AuthorUserId).uuid())
        .col(ColumnDef::new(T::AuthorTokenId).uuid())
        .col(text(T::AuthorLabel))
        .col(stamp(T::CreatedAt))
        .index(&mut scoped_key(T::SpaceId, T::Id))
        .foreign_key(&mut cascade(scoped_fk(T::PageId, Pages::Table)))
        .take()
}
