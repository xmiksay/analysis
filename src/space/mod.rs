//! Spaces (`{slug}.{base host}`): rename, delete; their settings in
//! [`settings`]. Spaces are created only by the CLI ([`cli`]).

pub mod access;
pub mod cli;
pub mod invitations;
pub mod members;
pub mod role;
pub mod scope;
pub mod settings;
pub mod slug;
pub mod tokens;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use sea_orm::{ActiveModelTrait, EntityTrait, Set};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::app::AppState;
use crate::entity::space;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use scope::{UserAdmin, UserOwner};

pub const NAME_MAX: usize = 100;

#[derive(Debug, Serialize, ToSchema)]
pub struct SpaceInfo {
    pub slug: String,
    pub name: String,
    /// Roles come from the IdP (`idp` access mode): members and invitations
    /// cannot be managed in the app.
    pub managed_by_idp: bool,
}

impl From<&space::Model> for SpaceInfo {
    fn from(s: &space::Model) -> Self {
        Self {
            slug: s.slug.clone(),
            name: s.name.clone(),
            managed_by_idp: s.access_mode == access::AccessMode::Idp,
        }
    }
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct RenameSpace {
    pub name: String,
}

#[utoipa::path(
    operation_id = "rename_space",
    put, path = "/api/space", tag = "spaces", request_body = RenameSpace,
    responses(
        (status = 200, description = "Renamed (admin+, not API tokens)", body = SpaceInfo),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 422, description = "`validation` (`name`)", body = ErrorBody),
    )
)]
pub async fn rename(
    State(state): State<AppState>,
    scope: UserAdmin,
    Body(body): Body<RenameSpace>,
) -> Result<Json<SpaceInfo>, AppError> {
    let name = extract::text("name", &body.name, NAME_MAX)?;
    let s = space::ActiveModel {
        id: sea_orm::Unchanged(scope.space_id),
        name: Set(name),
        ..Default::default()
    }
    .update(&state.db)
    .await?;
    Ok(Json(SpaceInfo::from(&s)))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct DeleteSpace {
    /// Must repeat the space's slug.
    pub slug: String,
}

#[utoipa::path(
    operation_id = "delete_space",
    delete, path = "/api/space", tag = "spaces", request_body = DeleteSpace,
    responses(
        (status = 204, description = "Deleted with everything in it (owner, not API tokens)"),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 422, description = "`validation` (`slug` does not match)", body = ErrorBody),
    )
)]
pub async fn delete(
    State(state): State<AppState>,
    scope: UserOwner,
    Body(body): Body<DeleteSpace>,
) -> Result<StatusCode, AppError> {
    let s = space::Entity::find_by_id(scope.space_id)
        .one(&state.db)
        .await?
        .ok_or(AppError::NotFound)?;
    if body.slug != s.slug {
        return Err(AppError::field("slug", "mismatch"));
    }
    space::Entity::delete_by_id(s.id).exec(&state.db).await?;
    state.oidc.forget(s.id);
    tracing::info!(space = %s.slug, "space deleted");
    Ok(StatusCode::NO_CONTENT)
}
