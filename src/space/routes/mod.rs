//! `/api/space…`, `/api/members…`, `/api/invitations…`, `/api/tokens…`: the
//! HTTP side of [`crate::space::service`].

pub mod connector_keys;
pub mod feed_tokens;
pub mod invitations;
pub mod manifest;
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
use crate::patch::Patch;
use crate::space::SpaceInfo;
use crate::space::scope::{UserAdmin, UserOwner};
use crate::space::service;

/// A partial write of the space: an omitted field is kept.
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SpaceInput {
    /// 1–100 characters (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub name: Patch<String>,
    /// Whether the MCP server lists and allows its `remove_*` tools (`null`:
    /// `false`, the default).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub mcp_remove_tools: Patch<bool>,
    /// Whether the MCP server's `tools/list` carries output schemas (`null`:
    /// `false`, the default).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub mcp_output_schemas: Patch<bool>,
}

#[utoipa::path(
    operation_id = "update_space",
    put, path = "/api/space", tag = "spaces", request_body = SpaceInput,
    responses(
        (status = 200, description = "The fields sent changed (admin+, not API tokens)",
            body = SpaceInfo),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 422, description = "`validation` (`name`)", body = ErrorBody),
    )
)]
pub async fn update(
    State(state): State<AppState>,
    scope: UserAdmin,
    Body(body): Body<SpaceInput>,
) -> Result<Json<SpaceInfo>, AppError> {
    let patch = service::SpacePatch {
        name: body.name,
        mcp_remove_tools: body.mcp_remove_tools,
        mcp_output_schemas: body.mcp_output_schemas,
    };
    let s = service::update(&state.db, scope.space_id, patch).await?;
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
