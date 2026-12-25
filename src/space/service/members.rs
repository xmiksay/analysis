//! Members of a space: list, change role, remove / leave.
//!
//! Every change runs in a transaction holding the space row's lock, so
//! concurrent changes of one space serialize and the last-owner rule cannot be
//! raced (two owners demoting each other at once). A demotion or removal also
//! drops what the member granted under their old role (see [`drop_grants`]).
//! A member is a user row of the space with a role; removing one deletes the
//! row (and so their sessions). In `idp` mode the IdP owns the roles: changes
//! here are refused with 409 `managed_by_idp`.

use sea_orm::{ConnectionTrait, DatabaseConnection, Iterable, TransactionTrait};
use uuid::Uuid;

use crate::error::AppError;
use crate::space::access;
use crate::space::repo::{SpaceModel, UserModel, feed_tokens, invitations, tokens, users};
use crate::space::role::{self, Role};

/// Locks the space row and returns `user_id`'s role as of now (it may have
/// changed since the extractor read it); refuses in `idp` mode.
async fn lock(txn: &impl ConnectionTrait, space_id: Uuid, user_id: Uuid) -> Result<Role, AppError> {
    let (space, user) = lock_member(txn, space_id, user_id).await?;
    access::check_managed_here(space.access_mode)?;
    user.role.ok_or(AppError::NotFound)
}

/// Locks the space row and returns it with the member `user_id` as of now
/// (404 when no longer a member). What a member grants (tokens, invitations)
/// is capped by their role under this lock: a demotion, which takes it too
/// and drops the grants above the new role ([`drop_grants`]), cannot miss one
/// created against the old role.
pub(crate) async fn lock_member(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<(SpaceModel, UserModel), AppError> {
    let space = super::lock(txn, space_id).await?;
    Ok((space, target(txn, space_id, user_id).await?))
}

/// What `user_id` granted must not outlive the role it was granted under: their
/// pending invitations go, and their API tokens above `kept` (all of them when
/// `None`: removal, which also takes their feed tokens). Runs before a
/// removal: the FKs would null `created_by`.
pub(crate) async fn drop_grants(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    user_id: Uuid,
    kept: Option<Role>,
) -> Result<(), AppError> {
    invitations::delete_by_creator(txn, space_id, user_id).await?;
    // `role` is text: compare by the enum's order, not the strings'.
    let above = kept.map(|kept| Role::iter().filter(|r| *r > kept).collect());
    tokens::delete_by_creator(txn, space_id, user_id, above).await?;
    if kept.is_none() {
        // Feed tokens need only membership: they go with it (a removal's
        // cascade would take them too; losing the role at an `idp` login does not).
        feed_tokens::delete_of_user(txn, space_id, user_id).await?;
    }
    Ok(())
}

/// A member (user with a role) of the space; anyone else is 404.
async fn target(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<UserModel, AppError> {
    users::member(txn, space_id, user_id)
        .await?
        .ok_or(AppError::NotFound)
}

/// The members of the space, oldest first.
pub async fn list(db: &DatabaseConnection, space_id: Uuid) -> Result<Vec<UserModel>, AppError> {
    Ok(users::members(db, space_id).await?)
}

/// `actor_id` sets the role of `user_id` (never above their own, only owners
/// touch owners, never the last owner away).
pub async fn set_role(
    db: &DatabaseConnection,
    space_id: Uuid,
    actor_id: Uuid,
    user_id: Uuid,
    new: Role,
) -> Result<UserModel, AppError> {
    let txn = db.begin().await?;
    let actor = lock(&txn, space_id, actor_id).await?;
    let current = target(&txn, space_id, user_id).await?;
    let current_role = current.role.ok_or(AppError::NotFound)?;
    role::check_role_change(actor, current_role, new)?;
    let owners = users::count_owners(&txn, space_id).await?;
    if role::drops_last_owner(current_role, Some(new), owners) {
        return Err(AppError::Conflict("last_owner"));
    }
    if new < current_role {
        drop_grants(&txn, space_id, user_id, Some(new)).await?;
    }
    let updated = users::set_role(&txn, current, Some(new)).await?;
    txn.commit().await?;
    Ok(updated)
}

/// `actor_id` removes `user_id` (or leaves: their own id) with what they granted.
pub async fn remove(
    db: &DatabaseConnection,
    space_id: Uuid,
    actor_id: Uuid,
    user_id: Uuid,
) -> Result<(), AppError> {
    let txn = db.begin().await?;
    let actor = lock(&txn, space_id, actor_id).await?;
    let current = target(&txn, space_id, user_id).await?;
    let current_role = current.role.ok_or(AppError::NotFound)?;
    role::check_remove(actor, actor_id == user_id, current_role)?;
    let owners = users::count_owners(&txn, space_id).await?;
    if role::drops_last_owner(current_role, None, owners) {
        return Err(AppError::Conflict("last_owner"));
    }
    drop_grants(&txn, space_id, user_id, None).await?;
    users::delete(&txn, user_id).await?;
    txn.commit().await?;
    Ok(())
}
