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

use axum::extract::{FromRequestParts, Path};
use axum::http::request::Parts;
use uuid::Uuid;

use crate::app::AppState;
use crate::auth;
use crate::error::AppError;
use crate::host::Site;
use crate::space::repo::SpaceModel;
use crate::space::role::Role;
use crate::space::service::feed_tokens::{self, FeedAuth};
use crate::space::service::find_scope;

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

async fn resolve(parts: &Parts, state: &AppState, min: Role) -> Result<SpaceScope, AppError> {
    resolve_with_space(parts, state, min)
        .await
        .map(|(scope, _)| scope)
}

/// The extractors' resolution (the rules above), with the space row: the MCP
/// endpoint reads the space's switches from it.
pub async fn resolve_with_space(
    parts: &Parts,
    state: &AppState,
    min: Role,
) -> Result<(SpaceScope, SpaceModel), AppError> {
    let site = auth::site(parts)?;
    if *site == Site::Base {
        return Err(AppError::NotFound);
    }
    let Some(actor) = auth::auth(parts) else {
        return Err(AppError::Unauthenticated);
    };
    let (scope, space) = find_scope(&state.db, site, Some(actor))
        .await?
        .ok_or(AppError::NotFound)?;
    if scope.role < min {
        return Err(AppError::Forbidden);
    }
    Ok((scope, space))
}

/// A [`SpaceScope`] whose role is at least `Role::from_rank(MIN)`.
pub struct Need<const MIN: u8>(pub SpaceScope);

impl<const MIN: u8> Need<MIN> {
    /// `scope` when its role is at least `MIN`, else 403 (the MCP tools,
    /// which hand a scope resolved once per request to the REST handlers).
    pub fn checked(scope: &SpaceScope) -> Result<Self, AppError> {
        if scope.role < Role::from_rank(MIN) {
            return Err(AppError::Forbidden);
        }
        Ok(Self(scope.clone()))
    }
}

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

/// A digest feed's reader (`crate::feeds`): the space of a live feed token
/// (`?token=`), on that space's own host and path `/feeds/{space}/…`. Every
/// refusal is the same 404 — no session or API token counts here, and a feed
/// token counts nowhere else.
pub struct FeedReader(pub FeedAuth);

impl FromRequestParts<AppState> for FeedReader {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, AppError> {
        let host = crate::auth::request_authority_of(parts).and_then(|a| state.hosts.classify(&a));
        let Some(Site::Space(slug)) = host else {
            return Err(AppError::NotFound);
        };
        let Path(space) = Path::<String>::from_request_parts(parts, state)
            .await
            .map_err(|_| AppError::NotFound)?;
        if space != slug {
            return Err(AppError::NotFound);
        }
        let token = url::form_urlencoded::parse(parts.uri.query().unwrap_or_default().as_bytes())
            .find(|(k, _)| k == "token")
            .map(|(_, v)| v.into_owned())
            .ok_or(AppError::NotFound)?;
        feed_tokens::authenticate(&state.db, &token, &slug)
            .await?
            .map(Self)
            .ok_or(AppError::NotFound)
    }
}

pub type UserViewer = UserNeed<{ Role::Viewer.rank() }>;
pub type UserAdmin = UserNeed<{ Role::Admin.rank() }>;
pub type UserOwner = UserNeed<{ Role::Owner.rank() }>;
