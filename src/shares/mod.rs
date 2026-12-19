//! Shares (phase 9): a frozen markdown snapshot of an analysis, news item,
//! overview page or review, opened without login by its token on the base
//! host (`/s/{token}`, [`public`]) — the data are public (news) or analyses
//! of them, so the token is stored readable and the link can be shown any
//! time. The snapshot's internal links become text and its images are frozen
//! into blobs referenced by the share ([`snapshot`], [`service::freeze`]);
//! its PDF is rendered through mdcast on the first download and kept as a
//! blob until the share is refreshed, revoked or expires. Members also
//! export the current version of a record as a PDF directly (not stored).

pub mod html;
pub mod public;
pub mod repo;
pub mod routes;
pub mod service;
pub mod snapshot;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::domain::kinds::{LinkTo, ShareKind};
use crate::domain::links::Target;
use crate::domain::pages::Author;
use crate::patch::Patch;
use repo::ShareModel;

/// Shares per space.
pub const MAX_SHARES: u64 = 1000;
/// Images frozen per snapshot; the rest are dropped with a warning.
pub const MAX_IMAGES: usize = 100;
/// Bytes of the images frozen per snapshot (and read per PDF); the images
/// past it are dropped with `too_many_images`.
pub const MAX_IMAGE_BYTES: usize = 50 * 1024 * 1024;
/// The document format of the PDF (`share_documents.format`).
pub const PDF: &str = "pdf";

/// `POST /api/shares`.
#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct NewShare {
    pub kind: ShareKind,
    /// The record: analysis slug, news id, `{topic}/{page}` of an overview
    /// page, the topic slug of a review.
    pub key: String,
    /// In the future; `null` / omitted: never expires.
    #[serde(default)]
    pub expires_at: Option<DateTime<Utc>>,
}

/// `PUT /api/shares/{id}`: a merge (omitted: kept).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ShareInput {
    /// In the future; `null`: never expires.
    #[serde(default)]
    #[schema(value_type = Option<DateTime<Utc>>)]
    pub expires_at: Patch<DateTime<Utc>>,
}

#[derive(Debug, Default, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SharesQuery {
    /// Only shares of this kind (with `key`: of one record).
    pub kind: Option<ShareKind>,
    pub key: Option<String>,
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

/// `GET /api/export/pdf`.
#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ExportQuery {
    pub kind: ShareKind,
    /// As [`NewShare::key`].
    pub key: String,
}

/// A share as listed.
#[derive(Debug, Serialize, ToSchema)]
pub struct ShareSummary {
    pub id: Uuid,
    /// Opens the share (stored readable: the link can be shown any time).
    pub token: String,
    /// The public page: `{base origin}/s/{token}`.
    pub url: String,
    pub kind: ShareKind,
    /// The record's key (as [`NewShare::key`]).
    pub key: String,
    /// The record's path in the app (it may have been deleted since).
    pub origin_path: String,
    pub title: String,
    /// A news item's original URL.
    pub source_url: Option<String>,
    pub snapshot_at: DateTime<Utc>,
    /// `null`: never expires. An expired share answers 404 and is deleted by the hourly cleanup.
    pub expires_at: Option<DateTime<Utc>>,
    /// The last public view or download (updated at most once a minute).
    pub last_used_at: Option<DateTime<Utc>>,
    pub created_by: Author,
    pub created_at: DateTime<Utc>,
}

/// A share with its snapshot.
#[derive(Debug, Serialize, ToSchema)]
pub struct ShareView {
    #[serde(flatten)]
    pub share: ShareSummary,
    /// The frozen markdown (images as `img/{sha256}.{ext}`, served at
    /// `/s/{token}/img/{sha256}`).
    pub markdown: String,
}

/// Why a snapshot left something out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ShareWarningCode {
    /// The image could not be read or fetched; its alt text was kept.
    ImageUnavailable,
    /// Not an image of the space (an external or other URL); its alt text was kept.
    ImageExternal,
    /// Over 100 images or 50 MiB of them: the rest were left out.
    TooManyImages,
    /// No blob storage: images cannot be frozen.
    StorageNotConfigured,
    /// A chart or mermaid block could not be drawn; its message is in the text instead.
    RenderFailed,
}

/// One image left out of a snapshot.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ShareWarning {
    pub code: ShareWarningCode,
    /// The image's source as written (at most 300 characters).
    pub value: String,
}

impl ShareWarning {
    pub fn new(code: ShareWarningCode, value: &str) -> Self {
        Self {
            code,
            value: value.chars().take(300).collect(),
        }
    }
}

/// A snapshot taken (create, refresh) and what it left out.
#[derive(Debug, Serialize, ToSchema)]
pub struct ShareSaved {
    pub share: ShareView,
    pub warnings: Vec<ShareWarning>,
}

/// The link kind of a share kind.
fn link_kind(kind: ShareKind) -> LinkTo {
    match kind {
        ShareKind::Analysis => LinkTo::Analysis,
        ShareKind::News => LinkTo::News,
        ShareKind::OverviewPage => LinkTo::OverviewPage,
        ShareKind::Review => LinkTo::Review,
    }
}

/// The public page of `token` on the base origin `base`.
pub fn share_url(base: &str, token: &str) -> String {
    format!("{base}/s/{token}")
}

impl ShareSummary {
    pub fn new(s: &ShareModel, base: &str) -> Self {
        Self {
            id: s.id,
            token: s.token.clone(),
            url: share_url(base, &s.token),
            kind: s.kind,
            key: s.origin.clone(),
            origin_path: Target::new(link_kind(s.kind), s.origin.clone()).path(),
            title: s.title.clone(),
            source_url: s.source_url.clone(),
            snapshot_at: s.snapshot_at,
            expires_at: s.expires_at,
            last_used_at: s.last_used_at,
            created_by: Author {
                user_id: s.created_by_user_id,
                token_id: s.created_by_token_id,
                label: s.created_by_label.clone(),
            },
            created_at: s.created_at,
        }
    }
}

impl ShareView {
    pub fn new(s: ShareModel, base: &str) -> Self {
        Self {
            share: ShareSummary::new(&s, base),
            markdown: s.markdown,
        }
    }
}
