//! Data access of `tags`, and the SQL that resolves stored tag arrays.

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder,
    Set,
};
use uuid::Uuid;

use crate::entity::tag;

/// A `tags` row.
pub type TagModel = tag::Model;

/// Every tag of the space, by slug.
pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<TagModel>, DbErr> {
    tag::Entity::find()
        .filter(tag::Column::SpaceId.eq(space_id))
        .order_by_asc(tag::Column::Slug)
        .all(db)
        .await
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<TagModel>, DbErr> {
    tag::Entity::find_by_id((space_id, slug.to_string()))
        .one(db)
        .await
}

/// The tags of the space, only those among `slugs` when given (unordered).
pub async fn among(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slugs: Option<&[String]>,
) -> Result<Vec<TagModel>, DbErr> {
    let mut q = tag::Entity::find().filter(tag::Column::SpaceId.eq(space_id));
    if let Some(s) = slugs {
        q = q.filter(tag::Column::Slug.is_in(s.iter().map(String::as_str)));
    }
    q.all(db).await
}

pub async fn insert(db: &impl ConnectionTrait, t: TagModel) -> Result<TagModel, DbErr> {
    tag::ActiveModel {
        space_id: Set(t.space_id),
        slug: Set(t.slug),
        name: Set(t.name),
        description: Set(t.description),
        color: Set(t.color),
        created_at: Set(t.created_at),
        updated_at: Set(t.updated_at),
    }
    .insert(db)
    .await
}

/// Replaces the name and description of `t` (and its color when given).
pub async fn update(
    db: &impl ConnectionTrait,
    t: TagModel,
    name: String,
    description: String,
    color: Option<String>,
    now: DateTime<Utc>,
) -> Result<TagModel, DbErr> {
    let mut am: tag::ActiveModel = t.into();
    am.name = Set(name);
    am.description = Set(description);
    if let Some(c) = color {
        am.color = Set(c);
    }
    am.updated_at = Set(now);
    am.update(db).await
}

/// Deletes the tag; the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, slug: &str) -> Result<u64, DbErr> {
    Ok(tag::Entity::delete_by_id((space_id, slug.to_string()))
        .exec(db)
        .await?
        .rows_affected)
}

/// SQL: the slugs of the array `col` that still exist in space `space` (a
/// placeholder), in stored order.
pub fn live_slugs(col: &str, space: &str) -> String {
    format!(
        "ARRAY(SELECT x.slug FROM unnest({col}) WITH ORDINALITY x(slug, i) \
         JOIN tags g ON g.space_id = {space} AND g.slug = x.slug ORDER BY x.i)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_slugs_sql() {
        let s = live_slugs("a.tags", "$1");
        assert!(s.contains("unnest(a.tags) WITH ORDINALITY"), "{s}");
        assert!(s.contains("g.space_id = $1"), "{s}");
    }
}
