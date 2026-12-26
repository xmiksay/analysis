//! The trust rules: visibility and indexing, grants (publisher → reader) and
//! follows (reader → publisher), with their caps. A follow is valid while a
//! grant backs it or the publisher is public; the write that ends that
//! (revoking the grant, the publisher turning private) deletes the follow
//! in its transaction. Lock order: the spaces rows, in id order (a follow
//! takes both of its spaces, the others only their own), then the grant /
//! follow rows.

use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, PeerRow};
use super::{
    DESCRIPTION_MAX, DirectoryEntry, FollowVia, FollowView, FollowerView, GrantView, MAX_FOLLOWS,
    MAX_GRANTS, OfferView, PublicSpace, SharingInput, SpaceRef,
};
use crate::error::AppError;
use crate::patch::Patch;
use crate::space;
use crate::space::repo::{SpaceModel, SpaceUpdate};
use crate::space::visibility::Visibility;

fn space_ref(r: &PeerRow) -> SpaceRef {
    SpaceRef {
        slug: r.slug.clone(),
        name: r.name.clone(),
    }
}

fn via(granted: bool) -> FollowVia {
    if granted {
        FollowVia::Grant
    } else {
        FollowVia::Public
    }
}

/// Changes the fields sent (a merge) under the space row's lock; turning
/// private deletes the follows without a grant in the same transaction.
pub async fn update(
    db: &DatabaseConnection,
    space_id: Uuid,
    input: SharingInput,
) -> Result<SpaceModel, AppError> {
    let description = match input.description {
        Patch::Missing => None,
        Patch::Null => Some(String::new()),
        Patch::Value(raw) => Some(one_line(&raw)?),
    };
    let visibility = match input.visibility {
        Patch::Missing => None,
        p => Some(p.or_empty(None)),
    };
    let indexable = match input.indexable {
        Patch::Missing => None,
        p => Some(p.or_empty(None)),
    };
    let share_news = match input.share_news {
        Patch::Missing => None,
        p => Some(p.or_empty(None)),
    };
    let txn = db.begin().await?;
    space::service::lock(&txn, space_id).await?;
    let update = SpaceUpdate {
        visibility,
        indexable,
        description,
        share_news,
        ..SpaceUpdate::default()
    };
    let saved = space::repo::update(&txn, space_id, update).await?;
    if saved.visibility == Visibility::Private {
        let ended = repo::delete_ungranted_follows(&txn, space_id).await?;
        if ended > 0 {
            tracing::info!(space = %saved.slug, ended, "private again: follows without a grant ended");
        }
    }
    txn.commit().await?;
    Ok(saved)
}

/// A description: one line (breaks become spaces), trimmed, ≤ 500 chars.
fn one_line(raw: &str) -> Result<String, AppError> {
    let line = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() > DESCRIPTION_MAX {
        return Err(AppError::field("description", "too_long"));
    }
    Ok(line)
}

/// The other space of a grant / follow by slug: unknown or itself → 422 on `field`.
async fn other(
    db: &impl ConnectionTrait,
    me: Uuid,
    field: &str,
    slug: &str,
) -> Result<SpaceModel, AppError> {
    let s = space::service::by_slug(db, slug.trim())
        .await?
        .ok_or_else(|| AppError::field(field, "unknown"))?;
    if s.id == me {
        return Err(AppError::field(field, "self"));
    }
    Ok(s)
}

fn grant_view(r: &PeerRow) -> GrantView {
    GrantView {
        reader: r.slug.clone(),
        name: r.flag.then(|| r.name.clone()),
        followed: r.flag,
        created_at: r.created_at,
    }
}

pub async fn grants(
    db: &impl ConnectionTrait,
    publisher: Uuid,
) -> Result<Vec<GrantView>, AppError> {
    Ok(repo::grants(db, publisher)
        .await?
        .iter()
        .map(grant_view)
        .collect())
}

/// Grants read to the space `reader` (422 `reader` `unknown` / `self`, `422
/// too_many_grants` past [`MAX_GRANTS`]); `true` when it is new.
pub async fn grant(
    db: &DatabaseConnection,
    publisher: Uuid,
    reader: &str,
    by: Uuid,
) -> Result<(GrantView, bool), AppError> {
    let txn = db.begin().await?;
    space::service::lock(&txn, publisher).await?;
    let r = other(&txn, publisher, "reader", reader).await?;
    let exists = repo::has_grant(&txn, publisher, r.id).await?;
    if !exists && repo::grant_count(&txn, publisher).await? >= MAX_GRANTS {
        return Err(AppError::Unprocessable("too_many_grants"));
    }
    let created = repo::insert_grant(&txn, publisher, r.id, Some(by)).await?;
    let view = repo::grants(&txn, publisher)
        .await?
        .into_iter()
        .find(|g| g.id == r.id)
        .map(|g| grant_view(&g))
        .ok_or_else(|| anyhow::anyhow!("the grant just written"))?;
    txn.commit().await?;
    Ok((view, created))
}

/// Revokes the grant to `reader` (none: 404) and ends its follow.
pub async fn revoke(
    db: &DatabaseConnection,
    publisher: Uuid,
    reader: &str,
) -> Result<(), AppError> {
    let txn = db.begin().await?;
    space::service::lock(&txn, publisher).await?;
    let r = space::service::by_slug(&txn, reader)
        .await?
        .ok_or(AppError::NotFound)?;
    if !repo::delete_grant(&txn, publisher, r.id).await? {
        return Err(AppError::NotFound);
    }
    repo::delete_follow(&txn, r.id, publisher).await?;
    txn.commit().await?;
    Ok(())
}

pub async fn offers(db: &impl ConnectionTrait, reader: Uuid) -> Result<Vec<OfferView>, AppError> {
    Ok(repo::offers(db, reader)
        .await?
        .iter()
        .map(|r| OfferView {
            publisher: space_ref(r),
            description: r.description.clone(),
            created_at: r.created_at,
        })
        .collect())
}

/// The public spaces but `me`, each with whether `me` follows it.
pub async fn directory(
    db: &impl ConnectionTrait,
    me: Uuid,
) -> Result<Vec<DirectoryEntry>, AppError> {
    Ok(repo::public_spaces(db, Some(me))
        .await?
        .iter()
        .map(|r| DirectoryEntry {
            space: space_ref(r),
            description: r.description.clone(),
            followed: r.flag,
        })
        .collect())
}

/// The public spaces for the base host's landing page.
pub async fn public_spaces(
    db: &impl ConnectionTrait,
    base_url: &str,
) -> Result<Vec<PublicSpace>, AppError> {
    Ok(repo::public_spaces(db, None)
        .await?
        .into_iter()
        .map(|r| PublicSpace {
            url: format!("{base_url}/p/{}/", r.slug),
            slug: r.slug,
            name: r.name,
            description: r.description,
        })
        .collect())
}

pub async fn follows(db: &impl ConnectionTrait, reader: Uuid) -> Result<Vec<FollowView>, AppError> {
    Ok(repo::followed(db, reader)
        .await?
        .iter()
        .map(|r| FollowView {
            publisher: space_ref(r),
            description: r.description.clone(),
            via: via(r.flag),
            created_at: r.created_at,
        })
        .collect())
}

/// Every space that follows `publisher` (granted or public).
pub async fn followers(
    db: &impl ConnectionTrait,
    publisher: Uuid,
) -> Result<Vec<FollowerView>, AppError> {
    Ok(repo::followers(db, publisher)
        .await?
        .iter()
        .map(|r| FollowerView {
            reader: space_ref(r),
            via: via(r.flag),
            created_at: r.created_at,
        })
        .collect())
}

/// Follows `publisher`: it granted read to `reader` or is public, else 404
/// (unknown and private look alike); `422 too_many_follows` past
/// [`MAX_FOLLOWS`]. Both spaces rows are held (id order), so the grant or
/// the visibility cannot change before the commit. `true` when it is new.
pub async fn follow(
    db: &DatabaseConnection,
    reader: Uuid,
    publisher: &str,
    by: Uuid,
) -> Result<(FollowView, bool), AppError> {
    let txn = db.begin().await?;
    let p = space::service::by_slug(&txn, publisher)
        .await?
        .filter(|p| p.id != reader)
        .ok_or(AppError::NotFound)?;
    let mut ids = [reader, p.id];
    ids.sort();
    if repo::lock_spaces(&txn, &ids).await?.len() != 2 {
        return Err(AppError::NotFound);
    }
    // Read again under the lock: the visibility may have changed meanwhile.
    let p = space::service::load(&txn, p.id).await?;
    let granted = repo::has_grant(&txn, p.id, reader).await?;
    if !granted && p.visibility != Visibility::Public {
        return Err(AppError::NotFound);
    }
    let following = repo::followed(&txn, reader).await?;
    let exists = following.iter().any(|f| f.id == p.id);
    if !exists && repo::follow_count(&txn, reader).await? >= MAX_FOLLOWS {
        return Err(AppError::Unprocessable("too_many_follows"));
    }
    let created = repo::insert_follow(&txn, reader, p.id, Some(by)).await?;
    let view = repo::followed(&txn, reader)
        .await?
        .into_iter()
        .find(|f| f.id == p.id)
        .map(|r| FollowView {
            publisher: space_ref(&r),
            description: r.description.clone(),
            via: via(r.flag),
            created_at: r.created_at,
        })
        .ok_or_else(|| anyhow::anyhow!("the follow just written"))?;
    txn.commit().await?;
    Ok((view, created))
}

/// Unfollows `publisher` (not followed: 404).
pub async fn unfollow(
    db: &DatabaseConnection,
    reader: Uuid,
    publisher: &str,
) -> Result<(), AppError> {
    let p = space::service::by_slug(db, publisher)
        .await?
        .ok_or(AppError::NotFound)?;
    if repo::delete_follow(db, reader, p.id).await? {
        Ok(())
    } else {
        Err(AppError::NotFound)
    }
}

/// The text of `raw` as the trimmed slug of a path (a malformed one cannot
/// name a space: 404).
pub fn path_slug(raw: &str) -> Result<&str, AppError> {
    let s = raw.trim();
    space::slug::shape(s, space::slug::MIN_LEN, space::slug::MAX_LEN)
        .map_err(|_| AppError::NotFound)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_are_one_line() {
        assert_eq!(one_line("  a\nb\t c ").ok().as_deref(), Some("a b c"));
        assert!(one_line(&"x".repeat(DESCRIPTION_MAX)).is_ok());
        assert!(one_line(&"x".repeat(DESCRIPTION_MAX + 1)).is_err());
    }

    #[test]
    fn path_slugs_name_spaces_only() {
        assert_eq!(path_slug(" acme ").ok(), Some("acme"));
        for bad in ["ab", "Acme", "a_b", "-ab"] {
            assert!(path_slug(bad).is_err(), "{bad}");
        }
    }
}
