//! `/api/members…` (rules: `service::members`).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::space::repo::UserModel;
use crate::space::role::Role;
use crate::space::scope::{UserAdmin, UserViewer, Viewer};
use crate::space::service::members;

#[derive(Debug, Serialize, ToSchema)]
pub struct MemberInfo {
    pub user_id: Uuid,
    pub email: Option<String>,
    /// The provider vouched for `email` (else it is only what the user typed there).
    pub email_verified: bool,
    pub name: Option<String>,
    pub role: Role,
    pub joined_at: DateTime<Utc>,
}

/// `None` for a user without a role (not a member).
fn info(u: UserModel) -> Option<MemberInfo> {
    Some(MemberInfo {
        user_id: u.id,
        role: u.role?,
        email: u.email,
        email_verified: u.email_verified,
        name: u.name,
        joined_at: u.created_at,
    })
}

#[utoipa::path(
    operation_id = "list_members",
    get, path = "/api/members", tag = "members",
    responses((status = 200, description = "Members of the space (viewer+)", body = [MemberInfo]))
)]
pub async fn list(
    State(state): State<AppState>,
    scope: Viewer,
) -> Result<Json<Vec<MemberInfo>>, AppError> {
    let rows = members::list(&state.db, scope.space_id).await?;
    Ok(Json(rows.into_iter().filter_map(info).collect()))
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct SetRole {
    pub role: Role,
}

#[utoipa::path(
    operation_id = "set_member_role",
    put, path = "/api/members/{user_id}", tag = "members", request_body = SetRole,
    params(("user_id" = Uuid, Path)),
    responses(
        (status = 200, description = "Role changed (admin+, not API tokens; never above your \
            own role, only owners touch owners). A demotion deletes the member's pending \
            invitations and revokes their API tokens above the new role", body = MemberInfo),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 409, description = "`last_owner`: the space would have no owner; \
            `managed_by_idp`: roles come from the IdP", body = ErrorBody),
    )
)]
pub async fn set_role(
    State(state): State<AppState>,
    scope: UserAdmin,
    Path(user_id): Path<String>,
    Body(body): Body<SetRole>,
) -> Result<Json<MemberInfo>, AppError> {
    let user_id = extract::id(&user_id)?;
    let updated =
        members::set_role(&state.db, scope.space_id, scope.user_id, user_id, body.role).await?;
    info(updated).map(Json).ok_or(AppError::NotFound)
}

#[utoipa::path(
    operation_id = "remove_member",
    delete, path = "/api/members/{user_id}", tag = "members",
    params(("user_id" = Uuid, Path)),
    responses(
        (status = 204, description = "Removed (admin+; only owners remove owners) or left \
            (anyone, own id); not API tokens. Their user, sessions, pending invitations and \
            API tokens go too"),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 409, description = "`last_owner`: the space would have no owner; \
            `managed_by_idp`: roles come from the IdP", body = ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    scope: UserViewer,
    Path(user_id): Path<String>,
) -> Result<StatusCode, AppError> {
    let user_id = extract::id(&user_id)?;
    members::remove(&state.db, scope.space_id, scope.user_id, user_id).await?;
    Ok(StatusCode::NO_CONTENT)
}
