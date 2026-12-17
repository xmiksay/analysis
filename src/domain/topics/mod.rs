//! Topics: a tree per space (`parent_id`), unique slug per space, upserted by
//! slug. A topic with subtopics cannot be deleted; deleting one removes its
//! links (news, analyses), overrides and overview pages / review, never the
//! linked news or analyses.

pub mod routes;
pub mod tree;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::tags::{self, Lookup, TagRef, Warning};
use crate::domain::{sql, validate};
use crate::entity::topic;
use crate::error::AppError;
use tree::Tree;

#[derive(Debug, Deserialize, ToSchema)]
pub struct TopicInput {
    pub title: String,
    /// Markdown.
    #[serde(default)]
    pub description: Option<String>,
    /// Slug of the parent topic; omitted / `null`: a root topic.
    #[serde(default)]
    pub parent: Option<String>,
    /// Order among its siblings; omitted: kept (0 for a new topic).
    #[serde(default)]
    pub position: Option<i32>,
    /// Tag slugs (≤ 100 sent, ≤ 20 kept; unknown ones dropped with a warning);
    /// omitted: kept (none for a new topic).
    #[serde(default)]
    pub tags: Option<Vec<String>>,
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
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Every topic of the space, ordered by position, then title.
pub async fn all(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<topic::Model>, AppError> {
    Ok(topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .order_by_asc(topic::Column::Position)
        .order_by_asc(topic::Column::Title)
        .all(db)
        .await?)
}

/// The views of `models`, parent slugs resolved within `all`, tags within `tags`.
pub fn views(models: &[topic::Model], all: &[topic::Model], tags: &Lookup) -> Vec<Topic> {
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
            created_at: t.created_at,
            updated_at: t.updated_at,
        })
        .collect()
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<topic::Model, AppError> {
    let slug = validate::path_slug(slug)?;
    topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::Slug.eq(slug))
        .one(db)
        .await?
        .ok_or(AppError::NotFound)
}

/// The topics named by `slugs` (deduplicated, in order); any unknown → 422
/// `unknown` on `field`.
pub async fn by_slugs(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    field: &str,
    slugs: &[String],
) -> Result<Vec<topic::Model>, AppError> {
    let found = topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::Slug.is_in(slugs.iter().map(String::as_str)))
        .all(db)
        .await?;
    let mut out: Vec<topic::Model> = Vec::new();
    for s in slugs {
        let t = found
            .iter()
            .find(|t| &t.slug == s)
            .ok_or_else(|| AppError::field(field, "unknown"))?;
        if !out.iter().any(|o| o.id == t.id) {
            out.push(t.clone());
        }
    }
    Ok(out)
}

/// Creates or replaces the topic `slug`; `true` when it was created, and the
/// warnings for the dropped tags.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: TopicInput,
) -> Result<(topic::Model, bool, Vec<Warning>), AppError> {
    let slug = validate::slug("slug", slug)?;
    let title = crate::extract::text("title", &input.title, validate::TITLE_MAX)?;
    let description = validate::optional(
        "description",
        input.description.as_deref(),
        validate::DESCRIPTION_MAX,
    )?;
    let txn = db.begin().await?;
    sql::lock(&txn, space_id, "topics").await?;
    let topics = all(&txn, space_id).await?;
    let existing = topics.iter().find(|t| t.slug == slug).cloned();
    let parent_id = match input.parent.as_deref() {
        None => None,
        Some(p) if p == slug => return Err(AppError::Conflict("topic_cycle")),
        Some(p) => {
            let parent = topics
                .iter()
                .find(|t| t.slug == p)
                .ok_or_else(|| AppError::field("parent", "unknown"))?;
            let tree = Tree::new(topics.iter().map(|t| (t.id, t.parent_id)));
            tree.check_parent(existing.as_ref().map(|e| e.id), parent.id)?;
            Some(parent.id)
        }
    };
    let (tags, warnings) = tags::keep_some(&txn, space_id, input.tags.as_deref()).await?;
    let now = Utc::now();
    let created = existing.is_none();
    let saved = match existing {
        Some(e) => {
            let mut am: topic::ActiveModel = e.into();
            if let Some(t) = tags {
                am.tags = Set(t);
            }
            am.parent_id = Set(parent_id);
            am.title = Set(title);
            am.description = Set(description);
            if let Some(p) = input.position {
                am.position = Set(p);
            }
            am.updated_at = Set(now);
            am.update(&txn).await?
        }
        None => {
            topic::ActiveModel {
                id: Set(Uuid::new_v4()),
                space_id: Set(space_id),
                parent_id: Set(parent_id),
                slug: Set(slug),
                title: Set(title),
                description: Set(description),
                position: Set(input.position.unwrap_or(0)),
                tags: Set(tags.unwrap_or_default()),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&txn)
            .await?
        }
    };
    txn.commit().await?;
    Ok((saved, created, warnings))
}

/// Deletes a topic without subtopics (409 `topic_has_children` otherwise).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    let txn = db.begin().await?;
    sql::lock(&txn, space_id, "topics").await?;
    let t = find(&txn, space_id, slug).await?;
    let children = topic::Entity::find()
        .filter(topic::Column::SpaceId.eq(space_id))
        .filter(topic::Column::ParentId.eq(t.id))
        .one(&txn)
        .await?;
    if children.is_some() {
        return Err(AppError::Conflict("topic_has_children"));
    }
    topic::Entity::delete_by_id(t.id).exec(&txn).await?;
    txn.commit().await?;
    Ok(())
}
