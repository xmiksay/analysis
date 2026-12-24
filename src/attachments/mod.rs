//! Attachments: documents and images of a space (phase 8 part B, #13),
//! ≤ 50 MiB sent, ≤ 1000 per space, deduplicated by SHA-256 per space.
//! Uploaded, downloaded from a URL, or fetched as a news item's article (a
//! PDF). Typed by their bytes ([`file::kind`]), never by a client's claim:
//! a PDF, text / markdown or HTML document is extracted at once
//! ([`extract`], [`pdf`]: pdf2md) and only its `markdown` kept (a PDF's
//! figures as blobs, served at [`figure_path`]), never the bytes; a raster
//! image is stored as a blob (`crate::blobs`). Files stored before (#13)
//! that are neither stay as read-only legacy. Records link to one with
//! `/attachments/{id}`; its description links like any record text.

pub mod extract;
pub mod file;
pub mod pdf;
pub mod repo;
pub mod routes;
pub mod service;
pub mod temp;
pub mod window;

use chrono::{DateTime, Utc};
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::domain::authors::Author;
use crate::domain::kinds::{AttachmentSource, ExtractStatus};
use crate::domain::links::LinkInfo;
use crate::domain::tags::TagRef;
use crate::patch::Patch;

/// The largest file (50 MiB).
pub const FILE_MAX_BYTES: usize = crate::ingest::fetch::PDF_MAX_BYTES;
/// Attachments per space.
pub const MAX_ATTACHMENTS: u64 = 1000;
/// The code of a file write without a blob storage (409).
pub const STORAGE_NOT_CONFIGURED: &str = "storage_not_configured";

/// Where a figure of an extracted PDF is served.
pub fn figure_path(id: Uuid, sha256: &str) -> String {
    format!("/api/attachments/{id}/figures/{sha256}")
}

/// A partial write of an attachment's metadata (the file never changes).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct AttachmentInput {
    /// ≤ 200 characters (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub title: Patch<String>,
    /// Markdown, ≤ 20 000 characters (`null`: empty). Its record links count.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub description: Patch<String>,
    /// Tag slugs (unknown ones dropped with a warning; `null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub tags: Patch<Vec<String>>,
}

/// `POST /api/attachments/from-url`: the server downloads the file.
#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct FromUrlInput {
    /// http(s), ≤ 2048 bytes; fetched through the egress rule (60 s, 50 MiB).
    pub url: String,
    /// Default: the URL's file name.
    pub title: Option<String>,
    pub description: Option<String>,
    pub tags: Option<Vec<String>>,
}

/// The multipart body of `POST /api/attachments` (documentation only).
#[derive(ToSchema)]
pub struct UploadForm {
    /// The file (≤ 50 MiB): a PDF, text / markdown, HTML or a raster image;
    /// its part's file name is kept (`.html` / `.htm` / `.xhtml` mark HTML).
    #[schema(value_type = String, format = Binary)]
    pub file: Vec<u8>,
    /// Default: the file name.
    pub title: Option<String>,
    pub description: Option<String>,
    /// One part per tag slug.
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct AttachmentsQuery {
    /// Full text over the title, description and extracted markdown.
    pub q: Option<String>,
    pub tag: Option<String>,
    /// A prefix of the detected type: `application/pdf`, `image/`.
    pub content_type: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct AttachmentView {
    pub id: Uuid,
    pub title: String,
    /// Markdown.
    pub description: String,
    pub filename: String,
    /// Detected from the bytes.
    pub content_type: String,
    pub size: i64,
    pub sha256: String,
    pub source: AttachmentSource,
    /// The URL it was downloaded / fetched from.
    pub origin_url: Option<String>,
    /// Documents `ok`; images `none`; legacy: `failed` (a PDF) or `none`.
    pub extract_status: ExtractStatus,
    pub extract_error: Option<String>,
    /// The extracted text of a document (safe markdown; a PDF's figures as
    /// `/api/attachments/{id}/figures/{sha256}` images);
    /// with `limit` / `offset` only that window of it.
    pub markdown: Option<String>,
    /// Characters of the whole markdown (`null`: none).
    pub markdown_total: Option<u64>,
    /// Where the next window of the markdown starts (`offset`); `null` at its end.
    pub next_offset: Option<u64>,
    /// Set when the file is not stored (every document; legacy ones: when
    /// it was dropped): `GET …/file` answers 410. `null`: downloadable.
    pub file_deleted_at: Option<DateTime<Utc>>,
    /// The existing tags, in stored order.
    pub tags: Vec<TagRef>,
    /// Who added it (the article fetcher: label `article fetcher`).
    pub created_by: Author,
    #[serde(flatten)]
    pub links: LinkInfo,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A list item: no description or markdown, tags as slugs.
#[derive(Debug, Serialize, ToSchema, FromQueryResult)]
pub struct AttachmentSummary {
    pub id: Uuid,
    pub title: String,
    pub filename: String,
    pub content_type: String,
    pub size: i64,
    pub source: AttachmentSource,
    pub extract_status: ExtractStatus,
    pub file_deleted_at: Option<DateTime<Utc>>,
    pub tags: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
