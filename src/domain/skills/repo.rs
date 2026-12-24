//! Data access of `skills` and `skill_versions`.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult, JoinType,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, RelationDef, Set,
};
use uuid::Uuid;

use super::{SkillFields, SkillSummary};
use crate::entity::skill::{self, Column};
use crate::entity::skill_version;

/// A `skills` row.
pub type SkillModel = skill::Model;
/// A `skill_versions` row.
pub type SkillVersionModel = skill_version::Model;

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

/// A skill with its current version's author.
#[derive(Debug, FromQueryResult)]
pub struct SkillRow {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub body: String,
    pub version_id: Uuid,
    pub author_user_id: Option<Uuid>,
    pub author_token_id: Option<Uuid>,
    pub author_label: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// `skills (space_id, version_id) → skill_versions (space_id, id)`.
fn current_version() -> RelationDef {
    skill::Entity::belongs_to(skill_version::Entity)
        .from((Column::SpaceId, Column::VersionId))
        .to((skill_version::Column::SpaceId, skill_version::Column::Id))
        .into()
}

/// The skill with its current version's author, in one query.
pub async fn find_with_author(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<SkillRow>, DbErr> {
    use skill_version::Column as V;
    skill::Entity::find_by_id((space_id, slug.to_string()))
        .join(JoinType::InnerJoin, current_version())
        .column_as(V::AuthorUserId, "author_user_id")
        .column_as(V::AuthorTokenId, "author_token_id")
        .column_as(V::AuthorLabel, "author_label")
        .into_model::<SkillRow>()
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
    version_id: Uuid,
    now: DateTime<Utc>,
) -> Result<SkillModel, DbErr> {
    skill::ActiveModel {
        space_id: Set(space_id),
        slug: Set(slug.to_string()),
        name: Set(f.name),
        description: Set(f.description),
        body: Set(f.body),
        version_id: Set(version_id),
        created_at: Set(now),
        updated_at: Set(now),
    }
    .insert(db)
    .await
}

/// Stores the merged fields of `s` and, when they changed, its new current
/// version (`None`: the text is unchanged, only `updated_at` moves).
pub async fn update(
    db: &impl ConnectionTrait,
    s: SkillModel,
    f: SkillFields,
    version_id: Option<Uuid>,
    now: DateTime<Utc>,
) -> Result<SkillModel, DbErr> {
    let mut am: skill::ActiveModel = s.into();
    am.name = Set(f.name);
    am.description = Set(f.description);
    am.body = Set(f.body);
    if let Some(v) = version_id {
        am.version_id = Set(v);
    }
    am.updated_at = Set(now);
    am.update(db).await
}

/// Deletes the skill (its versions cascade); the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, slug: &str) -> Result<u64, DbErr> {
    Ok(skill::Entity::delete_by_id((space_id, slug.to_string()))
        .exec(db)
        .await?
        .rows_affected)
}

pub async fn insert_version(db: &impl ConnectionTrait, v: SkillVersionModel) -> Result<(), DbErr> {
    skill_version::ActiveModel {
        id: Set(v.id),
        space_id: Set(v.space_id),
        skill_slug: Set(v.skill_slug),
        name: Set(v.name),
        description: Set(v.description),
        body: Set(v.body),
        author_user_id: Set(v.author_user_id),
        author_token_id: Set(v.author_token_id),
        author_label: Set(v.author_label),
        created_at: Set(v.created_at),
    }
    .insert(db)
    .await
    .map(drop)
}

fn versions_of(space_id: Uuid, slug: &str) -> sea_orm::Select<skill_version::Entity> {
    skill_version::Entity::find()
        .filter(skill_version::Column::SpaceId.eq(space_id))
        .filter(skill_version::Column::SkillSlug.eq(slug))
}

/// Version `id` of the skill `slug`.
pub async fn version(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    id: Uuid,
) -> Result<Option<SkillVersionModel>, DbErr> {
    versions_of(space_id, slug)
        .filter(skill_version::Column::Id.eq(id))
        .one(db)
        .await
}

/// One page of the skill's versions, newest first, and their number.
pub async fn versions(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    limit: u64,
    offset: u64,
) -> Result<(Vec<SkillVersionModel>, u64), DbErr> {
    let total = versions_of(space_id, slug).count(db).await?;
    let items = versions_of(space_id, slug)
        .order_by_desc(skill_version::Column::CreatedAt)
        .order_by_desc(skill_version::Column::Id)
        .limit(limit)
        .offset(offset)
        .all(db)
        .await?;
    Ok((items, total))
}
