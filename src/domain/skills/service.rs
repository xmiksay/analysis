//! Skill reads and writes: the list (no bodies), one skill, upsert by slug
//! (merged over the stored skill), delete.

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, SkillModel};
use super::{MAX_SKILLS, Skill, SkillInput, SkillSummary};
use crate::domain::paging::{Page, Paged};
use crate::domain::validate;
use crate::error::AppError;
use crate::space;

/// One page of the skills by slug, without bodies.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    page: Page,
) -> Result<Paged<SkillSummary>, AppError> {
    let (items, total) = repo::page(db, space_id, page.limit, page.offset).await?;
    Ok(Paged { items, total })
}

/// The skill of a path slug, or 404.
pub async fn get(db: &impl ConnectionTrait, space_id: Uuid, slug: &str) -> Result<Skill, AppError> {
    let slug = validate::path_slug(slug)?;
    let s = repo::find(db, space_id, slug).await?;
    s.map(Skill::from).ok_or(AppError::NotFound)
}

/// Creates the skill `slug` or changes the fields sent (merged over the
/// stored skill); `true` when created. An existing skill is changed under its
/// row lock; a new one is created under the space row's lock, which makes the
/// count of [`MAX_SKILLS`] per space (`422 too_many_skills`) exact.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: SkillInput,
) -> Result<(SkillModel, bool), AppError> {
    let slug = validate::slug("slug", slug)?;
    let now = Utc::now();
    let txn = db.begin().await?;
    let mut existing = repo::find_for_update(&txn, space_id, &slug).await?;
    if existing.is_none() {
        space::service::lock(&txn, space_id).await?;
        existing = repo::find_for_update(&txn, space_id, &slug).await?;
    }
    let fields = input.merge(existing.as_ref())?;
    let saved = match existing {
        Some(s) => (repo::update(&txn, s, fields, now).await?, false),
        None => {
            if repo::count(&txn, space_id).await? >= MAX_SKILLS {
                return Err(AppError::Unprocessable("too_many_skills"));
            }
            (
                repo::insert(&txn, space_id, &slug, fields, now).await?,
                true,
            )
        }
    };
    txn.commit().await?;
    Ok(saved)
}

/// Deletes the skill (a malformed slug or none: 404).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    let slug = validate::path_slug(slug)?;
    if repo::delete(db, space_id, slug).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}
