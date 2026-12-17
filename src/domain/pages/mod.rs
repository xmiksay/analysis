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
use crate::domain::tags::TagRef;
use crate::domain::validate;
use crate::error::AppError;
use repo::VersionModel;

/// Which page of a topic.
#[derive(Clone, Debug)]
pub enum Target {
    /// An overview page by slug.
    Page(String),
    Review,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PageInput {
    pub title: String,
    #[serde(default)]
    pub summary: Option<String>,
    /// Markdown, ≤ 200 KiB.
    pub body: String,
    /// Order among the topic's pages; omitted: kept (a new page goes last:
    /// the highest position + 1, 0 for the first).
    #[serde(default)]
    pub position: Option<i32>,
    /// Tag slugs (≤ 100 sent, ≤ 20 kept; unknown ones dropped with a warning);
    /// omitted: kept (none for a new page).
    #[serde(default)]
    pub tags: Option<Vec<String>>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReviewInput {
    #[serde(default)]
    pub summary: Option<String>,
    /// Markdown, ≤ 200 KiB.
    pub body: String,
    /// Tag slugs, as for a page; omitted: kept.
    #[serde(default)]
    pub tags: Option<Vec<String>>,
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

/// A validated page / review write.
pub struct Write {
    pub title: Option<String>,
    pub position: Option<i32>,
    pub summary: String,
    pub body: String,
    /// Raw tag slugs; `None`: kept.
    pub tags: Option<Vec<String>>,
}

impl Write {
    pub fn page(input: PageInput) -> Result<Self, AppError> {
        Ok(Self {
            title: Some(crate::extract::text(
                "title",
                &input.title,
                validate::TITLE_MAX,
            )?),
            position: input.position,
            summary: validate::optional(
                "summary",
                input.summary.as_deref(),
                validate::SUMMARY_MAX,
            )?,
            body: validate::body("body", &input.body)?,
            tags: input.tags,
        })
    }

    pub fn review(input: ReviewInput) -> Result<Self, AppError> {
        Ok(Self {
            title: None,
            position: None,
            summary: validate::optional(
                "summary",
                input.summary.as_deref(),
                validate::SUMMARY_MAX,
            )?,
            body: validate::body("body", &input.body)?,
            tags: input.tags,
        })
    }
}
