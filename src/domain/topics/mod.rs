//! Topics: a tree per space (`parent_id`), unique slug per space, upserted by
//! slug. A topic with subtopics cannot be deleted; deleting one removes its
//! links (news, analyses) and overview pages / review, never the linked news
//! or analyses.

pub mod repo;
pub mod routes;
pub mod service;
pub mod tree;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::links::{Backlink, CrossLink};
use crate::domain::series::SeriesRef;
use crate::domain::tags::{Lookup, TagRef};
use crate::patch::Patch;
use repo::TopicModel;

/// Topics per space (`422 too_many_topics` beyond it).
pub const MAX_TOPICS: usize = 1000;

/// A partial write: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TopicInput {
    /// ≤ 200 characters; required for a new topic (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub title: Patch<String>,
    /// Markdown (`null`: empty).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub description: Patch<String>,
    /// Slug of the parent topic (`null`: a root topic; a new one without it too).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub parent: Patch<String>,
    /// Order among its siblings (0 for a new topic; `null`: 0).
    #[serde(default)]
    #[schema(value_type = Option<i32>)]
    pub position: Patch<i32>,
    /// Tag slugs (≤ 100 sent, ≤ 20 kept; unknown ones dropped with a warning;
    /// `null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub tags: Patch<Vec<String>>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Topic {
    pub id: Uuid,
    pub slug: String,
    pub parent_id: Option<Uuid>,
    /// Slug of the parent.
    pub parent: Option<String>,
    pub title: String,
    pub description: String,
    pub position: i32,
    /// The existing tags, in stored order.
    pub tags: Vec<TagRef>,
    /// Slugs of the linked time series, alphabetical.
    pub series: Vec<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The views of `models`, parent slugs resolved within `all`, tags within
/// `tags`, series slugs from `series` (per topic id).
pub fn views(
    models: &[TopicModel],
    all: &[TopicModel],
    tags: &Lookup,
    series: &HashMap<Uuid, Vec<String>>,
) -> Vec<Topic> {
    let slugs: HashMap<Uuid, &str> = all.iter().map(|t| (t.id, t.slug.as_str())).collect();
    models
        .iter()
        .map(|t| Topic {
            id: t.id,
            slug: t.slug.clone(),
            parent_id: t.parent_id,
            parent: t
                .parent_id
                .and_then(|p| slugs.get(&p).map(|s| (*s).to_string())),
            title: t.title.clone(),
            description: t.description.clone(),
            position: t.position,
            tags: tags.refs(&t.tags),
            series: series.get(&t.id).cloned().unwrap_or_default(),
            created_at: t.created_at,
            updated_at: t.updated_at,
        })
        .collect()
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PageSummary {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub position: i32,
    pub tags: Vec<TagRef>,
    /// When the current version was written.
    pub updated_at: DateTime<Utc>,
    pub stale: bool,
    pub newer_analyses: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReviewState {
    /// `false`: never written (then stale as soon as an active analysis exists).
    pub exists: bool,
    pub summary: Option<String>,
    /// Empty when never written.
    pub tags: Vec<TagRef>,
    pub updated_at: Option<DateTime<Utc>>,
    pub stale: bool,
    pub newer_analyses: i64,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct TopicDetail {
    pub topic: Topic,
    /// Slugs of the direct subtopics.
    pub children: Vec<String>,
    /// Overview pages by position.
    pub pages: Vec<PageSummary>,
    pub review: ReviewState,
    /// The time series linked to the topic itself, by slug.
    pub series: Vec<SeriesRef>,
    /// The records whose current text links to `/topics/{slug}` (not to its
    /// pages or review): by kind, title, key; at most 100.
    pub backlinks: Vec<Backlink>,
    /// Every such record.
    pub backlinks_total: u64,
    /// The description's links to other spaces' records and whether this
    /// space may open them now.
    pub cross_links: Vec<CrossLink>,
}
