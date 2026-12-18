use sea_orm::entity::prelude::*;

use crate::domain::kinds::{AttachmentSource, ExtractStatus};

/// A file of a space (the generated `tsv` column is not mapped).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "attachments")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    pub title: String,
    /// Markdown.
    pub description: String,
    pub filename: String,
    /// Detected from the bytes.
    pub content_type: String,
    pub size: i64,
    /// SHA-256 of the bytes (unique per space).
    pub sha256: String,
    /// The stored file (`blobs`); `None` once deleted (`file_deleted_at`).
    pub blob_sha256: Option<String>,
    /// Tag slugs (soft references).
    pub tags: Vec<String>,
    pub source: AttachmentSource,
    pub origin_url: Option<String>,
    pub extract_status: ExtractStatus,
    pub extract_error: Option<String>,
    /// The extraction worker's lease of a `pending` row.
    pub extract_lease_until: Option<DateTimeUtc>,
    /// Claims of the pending extraction without a recorded result.
    pub extract_attempts: i16,
    /// The extracted text (PDFs).
    pub markdown: Option<String>,
    pub file_deleted_at: Option<DateTimeUtc>,
    pub created_by_user_id: Option<Uuid>,
    pub created_by_token_id: Option<Uuid>,
    pub created_by_label: String,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
