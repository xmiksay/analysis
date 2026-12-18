//! Data access of `skills`.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, Set,
};
use uuid::Uuid;

use super::{SkillFields, SkillSummary};
use crate::entity::skill::{self, Column};

/// A `skills` row.
pub type SkillModel = skill::Model;

fn of_space(space_id: Uuid) -> sea_orm::Select<skill::Entity> {
    skill::Entity::find().filter(Column::SpaceId.eq(space_id))
}

/// One page of the skills by slug, without bodies, and their number.
pub async fn page(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    limit: u64,
    offset: u64,
) -> Result<(Vec<SkillSummary>, u64), DbErr> {
    let total = of_space(space_id).count(db).await?;
    let items = of_space(space_id)
        .select_only()
        .columns([
            Column::Slug,
            Column::Name,
            Column::Description,
            Column::UpdatedAt,
        ])
        .order_by_asc(Column::Slug)
        .limit(limit)
        .offset(offset)
        .into_model::<SkillSummary>()
        .all(db)
        .await?;
    Ok((items, total))
}

pub async fn count(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    of_space(space_id).count(db).await
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<SkillModel>, DbErr> {
    skill::Entity::find_by_id((space_id, slug.to_string()))
        .one(db)
        .await
}

/// The skill, its row locked (`FOR NO KEY UPDATE`) until the transaction ends.
pub async fn find_for_update(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<SkillModel>, DbErr> {
    skill::Entity::find_by_id((space_id, slug.to_string()))
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

pub async fn insert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    f: SkillFields,
    now: DateTime<Utc>,
) -> Result<SkillModel, DbErr> {
    skill::ActiveModel {
        space_id: Set(space_id),
        slug: Set(slug.to_string()),
        name: Set(f.name),
        description: Set(f.description),
        body: Set(f.body),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
}

/// Stores the merged fields of `s`.
pub async fn update(
    db: &impl ConnectionTrait,
    s: SkillModel,
    f: SkillFields,
    now: DateTime<Utc>,
) -> Result<SkillModel, DbErr> {
    let mut am: skill::ActiveModel = s.into();
    am.name = Set(f.name);
    am.description = Set(f.description);
    am.body = Set(f.body);
    am.updated_at = Set(now);
    am.update(db).await
}

/// Deletes the skill; the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, slug: &str) -> Result<u64, DbErr> {
    Ok(skill::Entity::delete_by_id((space_id, slug.to_string()))
        .exec(db)
        .await?
        .rows_affected)
}
