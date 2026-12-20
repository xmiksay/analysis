//! Attachments keep markdown, not original documents (#13).
//!
//! - Extractions still `pending` (the asynchronous worker is gone): `failed`
//!   with `processing interrupted`, the news items awaiting them too; the
//!   file stays (a legacy PDF).
//! - Every `ok` extraction drops its file, like "keep only the markdown" did:
//!   `blob_sha256` released (the GC frees the blob), `file_deleted_at` set.
//! - The queue's columns (`extract_lease_until`, `extract_attempts`) and its
//!   index go; `extract_status` no longer takes `pending`.
//! - `news.article_attempts`: the article fetcher's claims of a `pending`
//!   article without a recorded result (it now extracts fetched PDFs in
//!   process; one that kills the process fails after a few claims).
//!
//! Other files (images, ZIPs, plain files never extracted, failed PDFs) stay
//! as they are. `down()` restores the schema, not the dropped files.

use sea_orm_migration::prelude::*;

use super::ddl::index;

pub struct Migration;

impl MigrationName for Migration {
    fn name(&self) -> &str {
        "m20261230_000001_markdown_only"
    }
}

#[derive(DeriveIden, Clone, Copy)]
enum Attachments {
    Table,
    ExtractStatus,
    ExtractLeaseUntil,
    ExtractAttempts,
    CreatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
enum News {
    Table,
    ArticleAttempts,
}

// Raw SQL: data updates (one joined to the other through a CTE), and the
// builder has no way to replace a column's check.
const UP: &str = "WITH failed AS (UPDATE attachments SET extract_status = 'failed', \
       extract_error = 'processing interrupted', updated_at = now() \
       WHERE extract_status = 'pending' RETURNING space_id, id) \
     UPDATE news n SET article_status = 'failed', article_error = 'processing interrupted', \
       article_source = 'pdf', updated_at = now() FROM failed f \
       WHERE n.space_id = f.space_id AND n.article_attachment = f.id \
       AND n.article_status = 'pending'; \
     UPDATE attachments SET blob_sha256 = NULL, file_deleted_at = now(), updated_at = now() \
       WHERE extract_status = 'ok' AND blob_sha256 IS NOT NULL; \
     ALTER TABLE attachments DROP CONSTRAINT attachments_extract_status_check, \
       ADD CONSTRAINT attachments_extract_status_check \
       CHECK (extract_status IN ('ok', 'failed', 'none'))";
const DOWN: &str = "ALTER TABLE attachments DROP CONSTRAINT attachments_extract_status_check, \
       ADD CONSTRAINT attachments_extract_status_check \
       CHECK (extract_status IN ('pending', 'ok', 'failed', 'none'))";

fn pending_index() -> IndexCreateStatement {
    index("attachments_extract_pending", Attachments::Table)
        .col(Attachments::CreatedAt)
        .and_where(Expr::col(Attachments::ExtractStatus).eq("pending"))
        .take()
}

#[async_trait::async_trait]
impl MigrationTrait for Migration {
    async fn up(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager.get_connection().execute_unprepared(UP).await?;
        manager
            .drop_index(
                Index::drop()
                    .name("attachments_extract_pending")
                    .table(Attachments::Table)
                    .to_owned(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Attachments::Table)
                    .drop_column(Attachments::ExtractLeaseUntil)
                    .drop_column(Attachments::ExtractAttempts)
                    .take(),
            )
            .await?;
        manager
            .alter_table(
                Table::alter()
                    .table(News::Table)
                    .add_column(
                        ColumnDef::new(News::ArticleAttempts)
                            .small_integer()
                            .not_null()
                            .default(0)
                            .check(Expr::col(News::ArticleAttempts).gte(0)),
                    )
                    .take(),
            )
            .await
    }

    async fn down(&self, manager: &SchemaManager) -> Result<(), DbErr> {
        manager
            .alter_table(
                Table::alter()
                    .table(News::Table)
                    .drop_column(News::ArticleAttempts)
                    .take(),
            )
            .await?;
        manager.get_connection().execute_unprepared(DOWN).await?;
        manager
            .alter_table(
                Table::alter()
                    .table(Attachments::Table)
                    .add_column(
                        ColumnDef::new(Attachments::ExtractLeaseUntil).timestamp_with_time_zone(),
                    )
                    .add_column(
                        ColumnDef::new(Attachments::ExtractAttempts)
                            .small_integer()
                            .not_null()
                            .default(0)
                            .check(Expr::col(Attachments::ExtractAttempts).gte(0)),
                    )
                    .take(),
            )
            .await?;
        manager.create_index(pending_index()).await
    }
}
