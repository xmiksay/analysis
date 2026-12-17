//! Space-global tags and the soft references to them. Topics, news, analyses
//! and pages carry `tags text[]` of slugs without a foreign key: a write keeps
//! only the slugs that exist at save time (the others are dropped with a
//! [`Warning`]), deleting a tag leaves the arrays alone, and every read
//! resolves them against `tags` (a deleted tag disappears; re-creating the
//! slug brings it back).

pub mod routes;
mod soft;

pub use soft::{Lookup, Saved, TagRef, Warning, filter, keep, keep_some, live_slugs, refs};

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QueryOrder, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::sql;
use crate::entity::tag;
use crate::error::AppError;
use crate::space::slug;

/// Tag slugs: `[a-z0-9-]`, 1–40, no edge hyphen.
pub const SLUG_MAX: usize = 40;
pub const NAME_MAX: usize = 80;
/// Descriptions (bytes; also a DB check).
pub const DESCRIPTION_MAX_BYTES: usize = 4096;
/// The color of a tag created without one.
pub const DEFAULT_COLOR: &str = "#64748b";

#[derive(Debug, Deserialize, ToSchema)]
pub struct TagInput {
    /// 1–80 characters.
    pub name: String,
    /// Markdown, ≤ 4 KiB: tells the agent when to use the tag. Omitted: empty.
    #[serde(default)]
    pub description: Option<String>,
    /// `#rrggbb` (stored lowercase); omitted: kept (`#64748b` for a new tag).
    #[serde(default)]
    pub color: Option<String>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Tag {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub color: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<tag::Model> for Tag {
    fn from(t: tag::Model) -> Self {
        Self {
            slug: t.slug,
            name: t.name,
            description: t.description,
            color: t.color,
            created_at: t.created_at,
            updated_at: t.updated_at,
        }
    }
}

/// `#rrggbb`, lowercased; else 422 `color invalid`.
pub fn color(raw: &str) -> Result<String, AppError> {
    let c = raw.trim().to_lowercase();
    let ok = c.len() == 7 && c.starts_with('#') && c.bytes().skip(1).all(|b| b.is_ascii_hexdigit());
    if !ok {
        return Err(AppError::field("color", "invalid"));
    }
    Ok(c)
}

/// Every tag of the space, by slug.
pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<Tag>, AppError> {
    Ok(tag::Entity::find()
        .filter(tag::Column::SpaceId.eq(space_id))
        .order_by_asc(tag::Column::Slug)
        .all(db)
        .await?
        .into_iter()
        .map(Tag::from)
        .collect())
}

/// Creates or replaces tag `slug` (the slug itself never changes); `true` when created.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: TagInput,
) -> Result<(tag::Model, bool), AppError> {
    slug::shape(slug, 1, SLUG_MAX).map_err(|reason| AppError::field("slug", reason))?;
    let name = crate::extract::text("name", &input.name, NAME_MAX)?;
    let description = input.description.as_deref().unwrap_or_default().trim();
    if description.len() > DESCRIPTION_MAX_BYTES {
        return Err(AppError::field("description", "too_long"));
    }
    let color = input.color.as_deref().map(color).transpose()?;
    let txn = db.begin().await?;
    // Tag writes take only this lock: content writers never wait for it.
    sql::lock(&txn, space_id, "tags").await?;
    let existing = tag::Entity::find_by_id((space_id, slug.to_string()))
        .one(&txn)
        .await?;
    let now = Utc::now();
    let created = existing.is_none();
    let mut am = match existing {
        Some(t) => t.into(),
        None => tag::ActiveModel {
            space_id: Set(space_id),
            slug: Set(slug.to_string()),
            color: Set(DEFAULT_COLOR.into()),
            created_at: Set(now),
            ..Default::default()
        },
    };
    am.name = Set(name);
    am.description = Set(description.to_string());
    if let Some(c) = color {
        am.color = Set(c);
    }
    am.updated_at = Set(now);
    let saved = if created {
        am.insert(&txn).await?
    } else {
        am.update(&txn).await?
    };
    txn.commit().await?;
    Ok((saved, created))
}

/// Deletes the tag; the arrays naming it stay as they are (reads skip it).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    slug::shape(slug, 1, SLUG_MAX).map_err(|_| AppError::NotFound)?;
    let res = tag::Entity::delete_by_id((space_id, slug.to_string()))
        .exec(db)
        .await?;
    if res.rows_affected == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(e: AppError) -> String {
        match e {
            AppError::Validation(f) => f.into_values().next().unwrap_or_default(),
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn colors() {
        assert_eq!(color(" #A1b2C3 ").expect("ok"), "#a1b2c3");
        for bad in ["a1b2c3", "#a1b2c", "#a1b2c3d", "#g1b2c3", ""] {
            assert_eq!(reason(color(bad).expect_err(bad)), "invalid", "{bad}");
        }
    }
}
