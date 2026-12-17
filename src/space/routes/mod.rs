//! `/api/space…`, `/api/members…`, `/api/invitations…`, `/api/tokens…`: the
//! HTTP side of [`crate::space::service`].

pub mod invitations;
pub mod members;
pub mod settings;
pub mod tokens;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use serde::Deserialize;
use utoipa::ToSchema;

use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::extract::Body;
use crate::space::SpaceInfo;
use crate::space::scope::{UserAdmin, UserOwner};
use crate::space::service;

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
    let s = service::rename(&state.db, scope.space_id, &body.name).await?;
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
    let s = service::delete(&state.db, scope.space_id, &body.slug).await?;
    state.oidc.forget(s.id);
    tracing::info!(space = %s.slug, "space deleted");
    Ok(StatusCode::NO_CONTENT)
}
