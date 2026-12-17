//! [`SpaceScope`] — the only way a handler gets a space id. The `Viewer` /
//! `Editor` / `Admin` / `Owner` extractors resolve it from the request's space
//! host and caller and enforce the minimum role:
//!
//! - base host → 404 (space routes exist only on space hosts)
//! - no session / token → 401
//! - no such space, or the caller is not a member → the same 404
//! - role below the minimum → 403
//!
//! The `User*` variants additionally refuse API tokens (403): tokens are for
//! content access (MCP / agents); members, invitations, tokens and the space
//! itself are managed only by people.

use std::ops::Deref;

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use sea_orm::{ColumnTrait, DatabaseConnection, EntityTrait, QueryFilter};
use uuid::Uuid;

use crate::app::AppState;
use crate::auth::{self, Actor};
use crate::entity::{space, user};
use crate::error::AppError;
use crate::host::Site;
use crate::space::role::Role;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActorId {
    User(Uuid),
    Token(Uuid),
}

#[derive(Clone, Debug)]
pub struct SpaceScope {
    pub space_id: Uuid,
    pub role: Role,
    pub actor: ActorId,
}

impl SpaceScope {
    /// The acting person (`None` for an API token).
    pub fn user_id(&self) -> Option<Uuid> {
        match self.actor {
            ActorId::User(id) => Some(id),
            ActorId::Token(_) => None,
        }
    }
}

/// The caller's scope in the space of `site`, with the space row; `None` when
/// there is no space host, no caller, no such space or no membership.
pub async fn find(
    db: &DatabaseConnection,
    site: &Site,
    actor: Option<&Actor>,
) -> Result<Option<(SpaceScope, space::Model)>, AppError> {
    let (Site::Space(slug), Some(actor)) = (site, actor) else {
        return Ok(None);
    };
    match actor {
        // The auth layer already matched the session's user to this host's space;
        // the role is re-read: it may have changed since.
        Actor::User(user) => {
            let found = space::Entity::find()
                .filter(space::Column::Slug.eq(slug))
                .find_also_related(user::Entity)
                .filter(user::Column::Id.eq(user.id))
                .one(db)
                .await?;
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
            let s = space::Entity::find_by_id(*space_id).one(db).await?;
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

async fn resolve(parts: &Parts, state: &AppState, min: Role) -> Result<SpaceScope, AppError> {
    let site = auth::site(parts)?;
    if *site == Site::Base {
        return Err(AppError::NotFound);
    }
    let Some(actor) = auth::auth(parts) else {
        return Err(AppError::Unauthenticated);
    };
    let (scope, _) = find(&state.db, site, Some(actor))
        .await?
        .ok_or(AppError::NotFound)?;
    if scope.role < min {
        return Err(AppError::Forbidden);
    }
    Ok(scope)
}

/// A [`SpaceScope`] whose role is at least `Role::from_rank(MIN)`.
pub struct Need<const MIN: u8>(pub SpaceScope);

impl<const MIN: u8> FromRequestParts<AppState> for Need<MIN> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        resolve(parts, state, Role::from_rank(MIN)).await.map(Self)
    }
}

impl<const MIN: u8> Deref for Need<MIN> {
    type Target = SpaceScope;

    fn deref(&self) -> &SpaceScope {
        &self.0
    }
}

pub type Viewer = Need<{ Role::Viewer.rank() }>;
pub type Editor = Need<{ Role::Editor.rank() }>;
pub type Admin = Need<{ Role::Admin.rank() }>;
pub type Owner = Need<{ Role::Owner.rank() }>;

/// A [`Need`] whose caller is a person (session), never an API token.
pub struct UserNeed<const MIN: u8> {
    pub scope: SpaceScope,
    pub user_id: Uuid,
}

impl<const MIN: u8> FromRequestParts<AppState> for UserNeed<MIN> {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let scope = resolve(parts, state, Role::from_rank(MIN)).await?;
        let user_id = scope.user_id().ok_or(AppError::Forbidden)?;
        Ok(Self { scope, user_id })
    }
}

impl<const MIN: u8> Deref for UserNeed<MIN> {
    type Target = SpaceScope;

    fn deref(&self) -> &SpaceScope {
        &self.scope
    }
}

pub type UserViewer = UserNeed<{ Role::Viewer.rank() }>;
pub type UserAdmin = UserNeed<{ Role::Admin.rank() }>;
pub type UserOwner = UserNeed<{ Role::Owner.rank() }>;
