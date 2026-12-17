//! Tag CRUD and the soft references: what a write keeps, what a filter
//! accepts, how reads resolve stored arrays.

use std::collections::HashSet;

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, TagModel};
use super::soft::{Lookup, TagRef, Warning, normalize, split};
use super::{DEFAULT_COLOR, DESCRIPTION_MAX_BYTES, NAME_MAX, SLUG_MAX, Tag, TagInput, color};
use crate::domain::repo::{Lock, lock};
use crate::error::AppError;
use crate::space::slug;

/// Every tag of the space, by slug.
pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<Tag>, AppError> {
    Ok(repo::list(db, space_id)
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
) -> Result<(TagModel, bool), AppError> {
    slug::shape(slug, 1, SLUG_MAX).map_err(|reason| AppError::field("slug", reason))?;
    let name = crate::extract::text("name", &input.name, NAME_MAX)?;
    let description = input.description.as_deref().unwrap_or_default().trim();
    if description.len() > DESCRIPTION_MAX_BYTES {
        return Err(AppError::field("description", "too_long"));
    }
    let color = input.color.as_deref().map(color).transpose()?;
    let txn = db.begin().await?;
    lock(&txn, space_id, Lock::Tags).await?;
    let existing = repo::find(&txn, space_id, slug).await?;
    let now = Utc::now();
    let created = existing.is_none();
    let saved = match existing {
        Some(t) => repo::update(&txn, t, name, description.to_string(), color, now).await?,
        None => {
            let t = TagModel {
                space_id,
                slug: slug.to_string(),
                name,
                description: description.to_string(),
                color: color.unwrap_or_else(|| DEFAULT_COLOR.into()),
                created_at: now,
                updated_at: now,
            };
            repo::insert(&txn, t).await?
        }
    };
    txn.commit().await?;
    Ok((saved, created))
}

/// Deletes the tag; the arrays naming it stay as they are (reads skip it).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    slug::shape(slug, 1, SLUG_MAX).map_err(|_| AppError::NotFound)?;
    let txn = db.begin().await?;
    lock(&txn, space_id, Lock::Tags).await?;
    if repo::delete(&txn, space_id, slug).await? == 0 {
        return Err(AppError::NotFound);
    }
    txn.commit().await?;
    Ok(())
}

/// The tags of a write as stored, and the warnings for the dropped ones.
pub async fn keep(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: &[String],
) -> Result<(Vec<String>, Vec<Warning>), AppError> {
    let candidates = normalize(raw)?;
    if candidates.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let known: HashSet<String> = repo::among(db, space_id, Some(&candidates))
        .await?
        .into_iter()
        .map(|t| t.slug)
        .collect();
    split(candidates, &known)
}

/// [`keep`] for an optional `tags` (omitted: `None`, nothing to change).
pub async fn keep_some(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: Option<&[String]>,
) -> Result<(Option<Vec<String>>, Vec<Warning>), AppError> {
    match raw {
        Some(r) => {
            let (kept, warnings) = keep(db, space_id, r).await?;
            Ok((Some(kept), warnings))
        }
        None => Ok((None, Vec::new())),
    }
}

/// The slug of a `tag` filter; one that does not exist in the space → 422
/// `tag unknown` (as a `topic` filter).
pub async fn filter(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: &str,
) -> Result<String, AppError> {
    let t = raw.trim().to_lowercase();
    let found = repo::find(db, space_id, &t).await?;
    found
        .map(|t| t.slug)
        .ok_or_else(|| AppError::field("tag", "unknown"))
}

/// Every tag of the space, to resolve stored arrays.
pub async fn lookup(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Lookup, AppError> {
    Ok(Lookup::new(repo::among(db, space_id, None).await?))
}

/// The tags among `slugs`.
pub async fn lookup_of(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slugs: &[String],
) -> Result<Lookup, AppError> {
    if slugs.is_empty() {
        return Ok(Lookup::default());
    }
    Ok(Lookup::new(repo::among(db, space_id, Some(slugs)).await?))
}

/// The existing tags of one record's `slugs`.
pub async fn refs(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slugs: &[String],
) -> Result<Vec<TagRef>, AppError> {
    Ok(lookup_of(db, space_id, slugs).await?.refs(slugs))
}
