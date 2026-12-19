//! Phase 8 part B: attachments.
//!
//! - `attachments`: a file of a space (≤ 50 MiB), deduplicated by SHA-256
//!   (`UNIQUE (space_id, sha256)`); `blob_sha256` (→ `blobs`, `NO ACTION`)
//!   is the stored file, `NULL` exactly when `file_deleted_at` is set ("keep
//!   only the markdown"); metadata, soft `tags`, the source (`upload | url |
//!   fetch`) and origin URL, the PDF extraction (`extract_status`, its lease,
//!   attempts and error, `markdown` ≤ 1 MiB), the creator (user / token id + label, no
//!   foreign key: like page versions) and a generated `tsv` (title A,
//!   description B, markdown C). Indexes: the extraction claim, the list
//!   order, tags and `tsv` (GIN), the blob reference.
//! - `attachment_figures`: the figures of an extracted PDF, one blob each,
//!   cascading with the attachment.
//! - `news.article_attachment` (→ `attachments`, `ON DELETE SET NULL
//!   (article_attachment)`) and `news.article_source` `pdf`: a fetched PDF.
//! - `links`: `attachment` as a source (`from_kind`, the generated
//!   `attachment_id` cascading with it) and as a target (`to_kind`).

use sea_orm_migration::prelude::*;

use super::ddl::{
    bytes_at_most, cascade, chars_between, index, matches, one_of, scoped_fk, space_fk, stamp,
    text, text_array, uuid,
};

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261226_000001_attachments"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Attachments {
    Table,
    Id,
    SpaceId,
    Title,
    Description,
    Filename,
    ContentType,
    Size,
    Sha256,
    BlobSha256,
    Tags,
    Source,
    OriginUrl,
    ExtractStatus,
    ExtractError,
    ExtractLeaseUntil,
    ExtractAttempts,
    Markdown,
    FileDeletedAt,
    CreatedByUserId,
    CreatedByTokenId,
    CreatedByLabel,
    CreatedAt,
    UpdatedAt,
    Tsv,
}

#[derive(DeriveIden, Clone, Copy)]
enum AttachmentFigures {
    Table,
    SpaceId,
    AttachmentId,
    Sha256,
}

#[derive(DeriveIden, Clone, Copy)]
enum Blobs {
    Table,
    SpaceId,
    Sha256,
}

#[derive(DeriveIden, Clone, Copy)]
enum News {
    Table,
    SpaceId,
    ArticleAttachment,
}

#[derive(DeriveIden, Clone, Copy)]
enum Links {
    Table,
    SpaceId,
    AttachmentId,
}

const SHA256: &str = "^[0-9a-f]{64}$";
/// 50 MiB.
const FILE_MAX: i64 = 50 * 1024 * 1024;
/// 1 MiB of extracted markdown.
const MARKDOWN_MAX: u32 = 1024 * 1024;

fn attachments() -> TableCreateStatement {
    use Attachments as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::Id).primary_key())
        .col(uuid(T::SpaceId))
        .col(text(T::Title).check(chars_between(T::Title, 1, 200)))
        .col(
            text(T::Description)
                .default("")
                .check(chars_between(T::Description, 0, 20_000)),
        )
        .col(text(T::Filename).check(chars_between(T::Filename, 1, 255)))
        .col(text(T::ContentType).check(bytes_at_most(T::ContentType, 255)))
        .col(
            ColumnDef::new(T::Size)
                .big_integer()
                .not_null()
                .check(Expr::col(T::Size).between(0, FILE_MAX)),
        )
        .col(text(T::Sha256).check(matches(T::Sha256, SHA256)))
        .col(ColumnDef::new(T::BlobSha256).text())
        .col(text_array(T::Tags, 20))
        .col(text(T::Source).check(one_of(T::Source, &["upload", "url", "fetch"])))
        .col(
            ColumnDef::new(T::OriginUrl)
                .text()
                .check(bytes_at_most(T::OriginUrl, 2048)),
        )
        .col(text(T::ExtractStatus).default("none").check(one_of(
            T::ExtractStatus,
            &["pending", "ok", "failed", "none"],
        )))
        .col(
            ColumnDef::new(T::ExtractError)
                .text()
                .check(bytes_at_most(T::ExtractError, 1024)),
        )
        .col(ColumnDef::new(T::ExtractLeaseUntil).timestamp_with_time_zone())
        .col(
            ColumnDef::new(T::ExtractAttempts)
                .small_integer()
                .not_null()
                .default(0)
                .check(Expr::col(T::ExtractAttempts).gte(0)),
        )
        .col(
            ColumnDef::new(T::Markdown)
                .text()
                .check(bytes_at_most(T::Markdown, MARKDOWN_MAX)),
        )
        .col(ColumnDef::new(T::FileDeletedAt).timestamp_with_time_zone())
        .col(ColumnDef::new(T::CreatedByUserId).uuid())
        .col(ColumnDef::new(T::CreatedByTokenId).uuid())
        .col(text(T::CreatedByLabel).check(chars_between(T::CreatedByLabel, 1, 300)))
        .col(stamp(T::CreatedAt))
        .col(stamp(T::UpdatedAt))
        .col(
            ColumnDef::new(T::Tsv)
                .custom(Alias::new("tsvector"))
                .generated(
                    // The markdown is cut for the index: a tsvector is limited to 1 MB.
                    Expr::cust(
                        "fts_doc(title, 'A') || fts_doc(description, 'B') \
                         || fts_doc(left(markdown, 200000), 'C')",
                    ),
                    true,
                ),
        )
        // The file present exactly while it is not deleted, and it is the
        // attachment's own bytes.
        .check(Expr::cust(
            "(blob_sha256 IS NULL) = (file_deleted_at IS NOT NULL) \
             AND (blob_sha256 IS NULL OR blob_sha256 = sha256)",
        ))
        .index(&mut Index::create().unique().col(T::SpaceId).col(T::Id).take())
        .index(
            &mut Index::create()
                .unique()
                .col(T::SpaceId)
                .col(T::Sha256)
                .take(),
        )
        .foreign_key(&mut space_fk())
        .foreign_key(
            &mut ForeignKey::create()
                .from(T::Table, (T::SpaceId, T::BlobSha256))
                .to(Blobs::Table, (Blobs::SpaceId, Blobs::Sha256))
                .take(),
        )
        .take()
}

fn figures() -> TableCreateStatement {
    use AttachmentFigures as T;
    Table::create()
        .table(T::Table)
        .col(uuid(T::SpaceId))
        .col(uuid(T::AttachmentId))
        .col(text(T::Sha256).check(matches(T::Sha256, SHA256)))
        .primary_key(
            Index::create()
                .col(T::SpaceId)
                .col(T::AttachmentId)
                .col(T::Sha256),
        )
        .foreign_key(&mut cascade(scoped_fk(T::AttachmentId, Attachments::Table)))
        .foreign_key(
            &mut ForeignKey::create()
                .from(T::Table, (T::SpaceId, T::Sha256))
                .to(Blobs::Table, (Blobs::SpaceId, Blobs::Sha256))
                .take(),
        )
        .take()
}

fn indexes() -> Vec<IndexCreateStatement> {
    use Attachments as T;
    vec![
        index("attachments_extract_pending", T::Table)
            .col(T::CreatedAt)
            .and_where(Expr::col(T::ExtractStatus).eq("pending"))
            .take(),
        index("attachments_space_created", T::Table)
            .col(T::SpaceId)
            .col((T::CreatedAt, IndexOrder::Desc))
            .take(),
        index("attachments_blob", T::Table)
            .col(T::SpaceId)
            .col(T::BlobSha256)
            .and_where(Expr::col(T::BlobSha256).is_not_null())
            .take(),
        index("attachments_tags", T::Table)
            .col(T::Tags)
            .full_text()
            .take(),
        index("attachments_tsv", T::Table)
            .col(T::Tsv)
            .full_text()
            .take(),
        index("attachment_figures_blob", AttachmentFigures::Table)
            .col(AttachmentFigures::SpaceId)
            .col(AttachmentFigures::Sha256)
            .take(),
        index("news_article_attachment", News::Table)
            .col(News::SpaceId)
            .col(News::ArticleAttachment)
            .and_where(Expr::col(News::ArticleAttachment).is_not_null())
            .take(),
        index("links_attachment", Links::Table)
            .col(Links::SpaceId)
            .col(Links::AttachmentId)
            .and_where(Expr::col(Links::AttachmentId).is_not_null())
            .take(),
    ]
}

// Raw SQL: the builder has no column list for `ON DELETE SET NULL (col)` (a
// plain `SET NULL` would also clear the NOT NULL `space_id`), and no way to
// replace a column's check.
const NEWS_UP: &str = "ALTER TABLE news ADD FOREIGN KEY (space_id, article_attachment) \
       REFERENCES attachments (space_id, id) ON DELETE SET NULL (article_attachment); \
     ALTER TABLE news DROP CONSTRAINT news_article_source_check, \
       ADD CONSTRAINT news_article_source_check \
       CHECK (article_source IN ('html', 'markdown', 'feed', 'pdf'))";
const NEWS_DOWN: &str = "UPDATE news SET article_source = NULL WHERE article_source = 'pdf'; \
     ALTER TABLE news DROP CONSTRAINT news_article_source_check, \
       ADD CONSTRAINT news_article_source_check \
       CHECK (article_source IN ('html', 'markdown', 'feed'))";
const LINKS_UP: &str = "ALTER TABLE links DROP CONSTRAINT links_from_kind_check, \
       ADD CONSTRAINT links_from_kind_check CHECK (from_kind IN \
         ('analysis', 'overview_page', 'review', 'news', 'attachment')), \
       DROP CONSTRAINT links_to_kind_check, \
       ADD CONSTRAINT links_to_kind_check CHECK (to_kind IN \
         ('analysis', 'news', 'topic', 'overview_page', 'review', 'attachment'))";
const LINKS_DOWN: &str = "DELETE FROM links \
       WHERE from_kind = 'attachment' OR to_kind = 'attachment'; \
     ALTER TABLE links DROP CONSTRAINT links_from_kind_check, \
       ADD CONSTRAINT links_from_kind_check CHECK (from_kind IN \
         ('analysis', 'overview_page', 'review', 'news')), \
       DROP CONSTRAINT links_to_kind_check, \
       ADD CONSTRAINT links_to_kind_check CHECK (to_kind IN \
         ('analysis', 'news', 'topic', 'overview_page', 'review'))";

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.create_table(attachments()).await?;
        manager.create_table(figures()).await?;
        manager
            .alter_table(
                Table::alter()
                    .table(News::Table)
                    .add_column(ColumnDef::new(News::ArticleAttachment).uuid())
                    .take(),
            )
            .await?;
        let db = manager.get_connection();
        db.execute_unprepared(NEWS_UP).await?;
        db.execute_unprepared(LINKS_UP).await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Links::Table)
                    .add_column(ColumnDef::new(Links::AttachmentId).uuid().generated(
                        Expr::cust("CASE WHEN from_kind IN ('attachment') THEN from_id END"),
                        true,
                    ))
                    .add_foreign_key(
                        TableForeignKey::new()
                            .from_tbl(Links::Table)
                            .from_col(Links::SpaceId)
                            .from_col(Links::AttachmentId)
                            .to_tbl(Attachments::Table)
                            .to_col(Attachments::SpaceId)
                            .to_col(Attachments::Id)
                            .on_delete(ForeignKeyAction::Cascade),
                    )
                    .take(),
            )
            .await?;
        for idx in indexes() {
            manager.create_index(idx).await?;
        }
        Ok(())
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        let db = manager.get_connection();
        db.execute_unprepared(LINKS_DOWN).await?;
        db.execute_unprepared(NEWS_DOWN).await?;
        // Dropping the columns drops their indexes and foreign keys.
        manager
            .alter_table(
                Table::alter()
                    .table(Links::Table)
                    .drop_column(Links::AttachmentId)
                    .take(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(News::Table)
                    .drop_column(News::ArticleAttachment)
                    .take(),
            )
            .await?;
        for t in [
            AttachmentFigures::Table.into_iden(),
            Attachments::Table.into_iden(),
        ] {
            manager.drop_table(Table::drop().table(t).take()).await?;
        }
        Ok(())
    }
}
