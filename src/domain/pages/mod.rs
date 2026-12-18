//! Overview pages (per topic, unique slug per topic) and the topic's review,
//! both versioned in one pair of tables: `pages` holds the current text, each
//! write with a changed summary or body adds a `page_versions` row (an
//! unchanged one only updates the title / position).

pub mod repo;
pub mod routes;
pub mod service;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::kinds::PageKind;
use crate::domain::links::LinkInfo;
use crate::domain::tags::TagRef;
use crate::domain::validate;
use crate::error::AppError;
use crate::patch::Patch;
use repo::{PageModel, VersionModel};

/// Which page of a topic.
#[derive(Clone, Debug)]
pub enum Target {
    /// An overview page by slug.
    Page(String),
    Review,
}

/// A partial write: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PageInput {
    /// ≤ 200 characters; required for a new page (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub title: Patch<String>,
    /// `null`: empty.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub summary: Patch<String>,
    /// Markdown, ≤ 200 KiB, not blank; required for a new page (`null`: 422
    /// `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub body: Patch<String>,
    /// Order among the topic's pages; a new page and `null` go last (the
    /// highest position of the topic's other pages + 1, 0 for the first).
    #[serde(default)]
    #[schema(value_type = Option<i32>)]
    pub position: Patch<i32>,
    /// Tag slugs (≤ 100 sent, ≤ 20 kept; unknown ones dropped with a warning;
    /// `null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub tags: Patch<Vec<String>>,
}

/// A partial write of the review, as [`PageInput`].
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ReviewInput {
    /// `null`: empty.
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub summary: Patch<String>,
    /// Markdown, ≤ 200 KiB, not blank; required for the first write (`null`:
    /// 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub body: Patch<String>,
    /// Tag slugs, as for a page (`null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub tags: Patch<Vec<String>>,
}

/// Who wrote a version: a user or an API token, with its label at the time.
#[derive(Debug, Serialize, ToSchema)]
pub struct Author {
    pub user_id: Option<Uuid>,
    pub token_id: Option<Uuid>,
    pub label: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PageView {
    pub topic: String,
    pub kind: PageKind,
    /// `null` for the review.
    pub slug: Option<String>,
    pub title: Option<String>,
    pub position: i32,
    pub summary: String,
    pub body: String,
    pub version_id: Uuid,
    pub version_at: DateTime<Utc>,
    pub author: Author,
    /// The existing tags, in stored order (of the page, not the version).
    pub tags: Vec<TagRef>,
    pub stale: bool,
    pub newer_analyses: i64,
    #[serde(flatten)]
    pub links: LinkInfo,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionSummary {
    pub id: Uuid,
    pub summary: String,
    pub created_at: DateTime<Utc>,
    pub author: Author,
    pub current: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionView {
    pub id: Uuid,
    pub summary: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub author: Author,
    pub current: bool,
}

fn author(v: &VersionModel) -> Author {
    Author {
        user_id: v.author_user_id,
        token_id: v.author_token_id,
        label: v.author_label.clone(),
    }
}

/// A page / review write, merged over the stored page by the service.
#[derive(Clone, Debug, Default)]
pub struct Write {
    /// Pages only (always omitted for the review).
    pub title: Patch<String>,
    /// Pages only.
    pub position: Patch<i32>,
    pub summary: Patch<String>,
    pub body: Patch<String>,
    pub tags: Patch<Vec<String>>,
}

impl From<PageInput> for Write {
    fn from(i: PageInput) -> Self {
        Self {
            title: i.title,
            position: i.position,
            summary: i.summary,
            body: i.body,
            tags: i.tags,
        }
    }
}

impl From<ReviewInput> for Write {
    fn from(i: ReviewInput) -> Self {
        Self {
            summary: i.summary,
            body: i.body,
            tags: i.tags,
            ..Self::default()
        }
    }
}

/// The texts of a write merged over `current` (`None`: a new page), validated:
/// `(title, summary, body)`; the title only for an overview page.
pub fn merge_texts(
    w: &Write,
    kind: PageKind,
    current: Option<&PageModel>,
) -> Result<(Option<String>, String, String), AppError> {
    let title = match kind {
        PageKind::Page => {
            let t = w
                .title
                .clone()
                .required("title", current.and_then(|p| p.title.clone()))?;
            Some(crate::extract::text("title", &t, validate::TITLE_MAX)?)
        }
        PageKind::Review => None,
    };
    let summary = w
        .summary
        .clone()
        .or_empty(current.map(|p| p.summary.clone()));
    let summary = validate::optional("summary", Some(&summary), validate::SUMMARY_MAX)?;
    let body = w
        .body
        .clone()
        .required("body", current.map(|p| p.body.clone()))?;
    let body = validate::body("body", &body)?;
    Ok((title, summary, body))
}
