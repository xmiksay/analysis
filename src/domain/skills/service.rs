//! Skill reads and writes: the list (no bodies), one skill, upsert by slug
//! (merged over the stored skill; a version per changed text), its versions,
//! the restore of one, delete.

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, SkillModel, SkillVersionModel};
use super::{
    MAX_SKILLS, Skill, SkillInput, SkillSummary, SkillVersionSummary, SkillVersionView, author,
};
use crate::domain::pages::service::actor;
use crate::domain::paging::{Page, Paged};
use crate::domain::validate;
use crate::error::AppError;
use crate::space;
use crate::space::scope::SpaceScope;

/// One page of the skills by slug, without bodies.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    page: Page,
) -> Result<Paged<SkillSummary>, AppError> {
    let (items, total) = repo::page(db, space_id, page.limit, page.offset).await?;
    Ok(Paged { items, total })
}

/// The stored skill of a path slug, or 404.
async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<SkillModel, AppError> {
    let slug = validate::path_slug(slug)?;
    repo::find(db, space_id, slug)
        .await?
        .ok_or(AppError::NotFound)
}

/// The skill of a path slug, or 404.
pub async fn get(db: &impl ConnectionTrait, space_id: Uuid, slug: &str) -> Result<Skill, AppError> {
    let s = find(db, space_id, slug).await?;
    view(db, s).await
}

async fn view(db: &impl ConnectionTrait, s: SkillModel) -> Result<Skill, AppError> {
    // The deferred foreign key keeps the current version while the skill
    // exists: a missing one means the skill was deleted since it was read.
    let v = repo::version(db, s.space_id, &s.slug, s.version_id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(Skill {
        slug: s.slug,
        name: s.name,
        description: s.description,
        body: s.body,
        version_id: s.version_id,
        author: author(&v),
        created_at: s.created_at,
        updated_at: s.updated_at,
    })
}

/// Creates the skill `slug` or changes the fields sent (merged over the
/// stored skill); `true` when created. An existing skill is changed under its
/// row lock (so its versions stay sequential); a new one is created under the
/// space row's lock, which makes the count of [`MAX_SKILLS`] per space (`422
/// too_many_skills`) exact.
pub async fn upsert(
    db: &DatabaseConnection,
    scope: &SpaceScope,
    slug: &str,
    input: SkillInput,
) -> Result<(Skill, bool), AppError> {
    let space_id = scope.space_id;
    let slug = validate::slug("slug", slug)?;
    let txn = db.begin().await?;
    let mut existing = repo::find_for_update(&txn, space_id, &slug).await?;
    if existing.is_none() {
        space::service::lock(&txn, space_id).await?;
        existing = repo::find_for_update(&txn, space_id, &slug).await?;
    }
    let created = existing.is_none();
    let saved = write(&txn, scope, &slug, existing, input).await?;
    let skill = view(&txn, saved).await?;
    txn.commit().await?;
    Ok((skill, created))
}

/// Writes version `id`'s text as the skill's current one, through the write
/// of [`upsert`] (a new version by the caller; none when it is the current
/// text). An unknown skill or version is a 404.
pub async fn restore(
    db: &DatabaseConnection,
    scope: &SpaceScope,
    slug: &str,
    id: Uuid,
) -> Result<Skill, AppError> {
    let space_id = scope.space_id;
    let slug = validate::path_slug(slug)?;
    let txn = db.begin().await?;
    let s = repo::find_for_update(&txn, space_id, slug)
        .await?
        .ok_or(AppError::NotFound)?;
    let v = repo::version(&txn, space_id, slug, id)
        .await?
        .ok_or(AppError::NotFound)?;
    let saved = write(&txn, scope, slug, Some(s), SkillInput::of_version(&v)).await?;
    let skill = view(&txn, saved).await?;
    txn.commit().await?;
    Ok(skill)
}

/// The write of a skill whose row the caller locked (or, `None`, the space
/// row): merged, validated, and a version stored when the text changed.
async fn write(
    txn: &impl ConnectionTrait,
    scope: &SpaceScope,
    slug: &str,
    existing: Option<SkillModel>,
    input: SkillInput,
) -> Result<SkillModel, AppError> {
    let space_id = scope.space_id;
    let fields = input.merge(existing.as_ref())?;
    let now = Utc::now();
    let changed = existing.as_ref().is_none_or(|s| !fields.same_as(s));
    let version_id = changed.then(Uuid::new_v4);
    let saved = match existing {
        Some(s) => repo::update(txn, s, fields, version_id, now).await?,
        None => {
            if repo::count(txn, space_id).await? >= MAX_SKILLS {
                return Err(AppError::Unprocessable("too_many_skills"));
            }
            let id = version_id.unwrap_or_else(Uuid::new_v4);
            repo::insert(txn, space_id, slug, fields, id, now).await?
        }
    };
    if let Some(id) = version_id {
        let (author_user_id, author_token_id, author_label) = actor(txn, scope).await?;
        let v = SkillVersionModel {
            id,
            space_id,
            skill_slug: saved.slug.clone(),
            name: saved.name.clone(),
            description: saved.description.clone(),
            body: saved.body.clone(),
            author_user_id,
            author_token_id,
            author_label,
            created_at: now,
        };
        repo::insert_version(txn, v).await?;
    }
    Ok(saved)
}

/// The skill's versions, newest first, without descriptions and bodies.
pub async fn versions(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    page: Page,
) -> Result<Paged<SkillVersionSummary>, AppError> {
    let s = find(db, space_id, slug).await?;
    let (rows, total) = repo::versions(db, space_id, &s.slug, page.limit, page.offset).await?;
    let items = rows
        .into_iter()
        .map(|v| SkillVersionSummary {
            id: v.id,
            author: author(&v),
            current: v.id == s.version_id,
            name: v.name,
            created_at: v.created_at,
        })
        .collect();
    Ok(Paged { items, total })
}

/// One version of the skill with its text, or 404.
pub async fn version(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    id: Uuid,
) -> Result<SkillVersionView, AppError> {
    let s = find(db, space_id, slug).await?;
    let v = repo::version(db, space_id, &s.slug, id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(SkillVersionView {
        id: v.id,
        author: author(&v),
        current: v.id == s.version_id,
        name: v.name,
        description: v.description,
        body: v.body,
        created_at: v.created_at,
    })
}

/// Deletes the skill with its versions (a malformed slug or none: 404).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    let slug = validate::path_slug(slug)?;
    if repo::delete(db, space_id, slug).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}
