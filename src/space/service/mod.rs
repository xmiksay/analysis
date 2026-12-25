//! The rules of spaces: who acts in which space ([`find_scope`]), update /
//! delete, and per concern [`members`], [`invitations`], [`tokens`],
//! [`settings`], the policy applied at [`login`] and the CLI's [`admin`]
//! commands. No HTTP types: the routes and the CLI call these.

pub mod admin;
pub mod connector_keys;
pub mod feed_tokens;
pub mod invitations;
pub mod login;
pub mod members;
pub mod settings;
pub mod tokens;

use sea_orm::{ConnectionTrait, DatabaseConnection};
use uuid::Uuid;

use crate::auth::Actor;
use crate::error::AppError;
use crate::extract;
use crate::host::Site;
use crate::patch::Patch;
use crate::space::NAME_MAX;
use crate::space::repo::{self, SpaceModel, SpaceUpdate};
use crate::space::scope::{ActorId, SpaceScope};

pub async fn by_slug(
    db: &impl ConnectionTrait,
    slug: &str,
) -> Result<Option<SpaceModel>, AppError> {
    Ok(repo::by_slug(db, slug).await?)
}

/// The space or 404.
pub async fn load(db: &impl ConnectionTrait, space_id: Uuid) -> Result<SpaceModel, AppError> {
    repo::by_id(db, space_id).await?.ok_or(AppError::NotFound)
}

/// Locks the space row until the transaction ends (`FOR NO KEY UPDATE`, see
/// `repo::by_id_locked`): the lock of the invariants that span rows with no
/// row of their own to lock — at least one owner, the topic tree, the
/// supersede graph, the per-space caps. Returns the row as of now.
pub async fn lock(txn: &impl ConnectionTrait, space_id: Uuid) -> Result<SpaceModel, AppError> {
    repo::by_id_locked(txn, space_id)
        .await?
        .ok_or(AppError::NotFound)
}

/// The caller's scope in the space of `site`, with the space row; `None` when
/// there is no space host, no caller, no such space or no membership.
pub async fn find_scope(
    db: &DatabaseConnection,
    site: &Site,
    actor: Option<&Actor>,
) -> Result<Option<(SpaceScope, SpaceModel)>, AppError> {
    let (Site::Space(slug), Some(actor)) = (site, actor) else {
        return Ok(None);
    };
    match actor {
        // The auth layer already matched the session's user to this host's space;
        // the role is re-read: it may have changed since.
        Actor::User(user) => {
            let found = repo::by_slug_with_user(db, slug, user.id).await?;
            Ok(found.and_then(|(s, u)| {
                let scope = SpaceScope {
                    space_id: s.id,
                    role: u?.role?,
                    actor: ActorId::User(user.id),
                };
                Some((scope, s))
            }))
        }
        // The auth layer already matched the token's space to this host.
        Actor::Token { id, space_id, role } => {
            let s = repo::by_id(db, *space_id).await?;
            Ok(s.map(|s| {
                let scope = SpaceScope {
                    space_id: s.id,
                    role: *role,
                    actor: ActorId::Token(*id),
                };
                (scope, s)
            }))
        }
    }
}

/// The space's own fields an admin changes (`PUT /api/space`): omitted kept.
#[derive(Clone, Debug, Default)]
pub struct SpacePatch {
    /// 1–100 characters (`null`: 422 `required`).
    pub name: Patch<String>,
    /// `null`: `false`.
    pub mcp_remove_tools: Patch<bool>,
    /// `null`: `false`.
    pub mcp_output_schemas: Patch<bool>,
}

/// Changes the fields sent, in one `UPDATE` of the given columns (no read:
/// an omitted field is simply not written).
pub async fn update(
    db: &DatabaseConnection,
    space_id: Uuid,
    p: SpacePatch,
) -> Result<SpaceModel, AppError> {
    let name = match p.name {
        Patch::Missing => None,
        Patch::Null => return Err(AppError::field("name", "required")),
        Patch::Value(raw) => Some(extract::text("name", &raw, NAME_MAX)?),
    };
    // A switch: `null` is its default, `false`.
    let switch = |p: Patch<bool>| match p {
        Patch::Missing => None,
        p => Some(p.or_empty(None)),
    };
    let update = SpaceUpdate {
        name,
        mcp_remove_tools: switch(p.mcp_remove_tools),
        mcp_output_schemas: switch(p.mcp_output_schemas),
        ..Default::default()
    };
    Ok(repo::update(db, space_id, update).await?)
}

/// Deletes the space when `slug` repeats its slug (422 otherwise); returns it.
pub async fn delete(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
) -> Result<SpaceModel, AppError> {
    let s = load(db, space_id).await?;
    if slug != s.slug {
        return Err(AppError::field("slug", "mismatch"));
    }
    repo::delete(db, s.id).await?;
    Ok(s)
}
