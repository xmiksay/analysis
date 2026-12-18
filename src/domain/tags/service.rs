//! Tag CRUD and the soft references: what a write keeps, what a filter
//! accepts, how reads resolve stored arrays.

use std::collections::HashSet;

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, TagModel};
use super::soft::{Lookup, TagRef, Warning, normalize, split};
use super::{SLUG_MAX, Tag, TagInput};
use crate::domain::UPSERT_ATTEMPTS;
use crate::error::AppError;
use crate::patch::Patch;
use crate::space::slug;

/// Every tag of the space, by slug.
pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<Tag>, AppError> {
    Ok(repo::list(db, space_id)
        .await?
        .into_iter()
        .map(Tag::from)
        .collect())
}

/// Creates tag `slug` or changes the fields sent (merged over the row locked
/// by key; the slug itself never changes); `true` when created.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: TagInput,
) -> Result<(TagModel, bool), AppError> {
    slug::shape(slug, 1, SLUG_MAX).map_err(|reason| AppError::field("slug", reason))?;
    let txn = db.begin().await?;
    for _ in 0..UPSERT_ATTEMPTS {
        let now = Utc::now();
        if let Some(t) = repo::find_for_update(&txn, space_id, slug).await? {
            let fields = input.merge(Some(&t))?;
            let t = repo::update(&txn, t, fields, now).await?;
            txn.commit().await?;
            return Ok((t, false));
        }
        let f = input.merge(None)?;
        let new = TagModel {
            space_id,
            slug: slug.to_string(),
            name: f.name,
            description: f.description,
            color: f.color,
            created_at: now,
            updated_at: now,
        };
        // `None`: inserted concurrently meanwhile; the next round updates it.
        if let Some(t) = repo::insert_new(&txn, new).await? {
            txn.commit().await?;
            return Ok((t, true));
        }
    }
    Err(AppError::Conflict("conflict"))
}

/// Deletes the tag; the arrays naming it stay as they are (reads skip it).
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    slug::shape(slug, 1, SLUG_MAX).map_err(|_| AppError::NotFound)?;
    if repo::delete(db, space_id, slug).await? == 0 {
        return Err(AppError::NotFound);
    }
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

/// The tags of a partial write: [`keep`] for the ones sent, none for `null`,
/// `current` (none for a new record) when omitted.
pub async fn merge(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    patch: &Patch<Vec<String>>,
    current: Option<&[String]>,
) -> Result<(Vec<String>, Vec<Warning>), AppError> {
    match patch {
        Patch::Value(raw) => keep(db, space_id, raw).await,
        Patch::Null => Ok((Vec::new(), Vec::new())),
        Patch::Missing => Ok((
            current.map(<[String]>::to_vec).unwrap_or_default(),
            Vec::new(),
        )),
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
