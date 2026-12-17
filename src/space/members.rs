//! Members of a space: list, change role, remove / leave.
//!
//! Every change runs in a transaction holding the space row's lock, so
//! concurrent changes of one space serialize and the last-owner rule cannot be
//! raced (two owners demoting each other at once). A demotion or removal also
//! drops what the member granted under their old role (see [`drop_grants`]).
//! A member is a user row of the space with a role; removing one deletes the
//! row (and so their sessions). In `idp` mode the IdP owns the roles: changes
//! here are refused with 409 `managed_by_idp`.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, Iterable, PaginatorTrait,
    QueryFilter, QueryOrder, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::entity::{api_token, invitation, space, user};
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::space::access;
use crate::space::role::{self, Role};
use crate::space::scope::{UserAdmin, UserViewer, Viewer};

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
fn info(u: user::Model) -> Option<MemberInfo> {
    Some(MemberInfo {
        user_id: u.id,
        role: u.role?,
        email: u.email,
        email_verified: u.email_verified,
        name: u.name,
        joined_at: u.created_at,
    })
}

/// Locks the space row for the rest of `txn`: member changes of one space serialize.
pub(crate) async fn lock_space(
    txn: &DatabaseTransaction,
    space_id: Uuid,
) -> Result<space::Model, AppError> {
    space::Entity::find_by_id(space_id)
        .lock_exclusive()
        .one(txn)
        .await?
        .ok_or(AppError::NotFound)
}

/// Locks the space row and returns `user_id`'s role as of now (it may have
/// changed since the extractor read it); refuses in `idp` mode.
async fn lock(txn: &DatabaseTransaction, space_id: Uuid, user_id: Uuid) -> Result<Role, AppError> {
    access::check_managed_here(lock_space(txn, space_id).await?.access_mode)?;
    target(txn, space_id, user_id)
        .await?
        .role
        .ok_or(AppError::NotFound)
}

/// What `user_id` granted must not outlive the role it was granted under: their
/// pending invitations go, and their API tokens above `kept` (all of them when
/// `None`: removal). Runs before a removal: the FKs would null `created_by`.
pub(crate) async fn drop_grants(
    txn: &DatabaseTransaction,
    space_id: Uuid,
    user_id: Uuid,
    kept: Option<Role>,
) -> Result<(), AppError> {
    invitation::Entity::delete_many()
        .filter(invitation::Column::SpaceId.eq(space_id))
        .filter(invitation::Column::CreatedBy.eq(user_id))
        .exec(txn)
        .await?;
    let mut tokens = api_token::Entity::delete_many()
        .filter(api_token::Column::SpaceId.eq(space_id))
        .filter(api_token::Column::CreatedBy.eq(user_id));
    if let Some(kept) = kept {
        // `role` is text: compare by the enum's order, not the strings'.
        tokens = tokens.filter(api_token::Column::Role.is_in(Role::iter().filter(|r| *r > kept)));
    }
    tokens.exec(txn).await?;
    Ok(())
}

async fn owners(txn: &DatabaseTransaction, space_id: Uuid) -> Result<u64, AppError> {
    Ok(user::Entity::find()
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Role.eq(Role::Owner))
        .count(txn)
        .await?)
}

/// A member (user with a role) of the space; anyone else is 404.
async fn target(
    txn: &DatabaseTransaction,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<user::Model, AppError> {
    user::Entity::find_by_id(user_id)
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Role.is_not_null())
        .one(txn)
        .await?
        .ok_or(AppError::NotFound)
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
    let rows = user::Entity::find()
        .filter(user::Column::SpaceId.eq(scope.space_id))
        .filter(user::Column::Role.is_not_null())
        .order_by_asc(user::Column::CreatedAt)
        .all(&state.db)
        .await?;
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
    let txn = state.db.begin().await?;
    let actor = lock(&txn, scope.space_id, scope.user_id).await?;
    let current = target(&txn, scope.space_id, user_id).await?;
    let current_role = current.role.ok_or(AppError::NotFound)?;
    role::check_role_change(actor, current_role, body.role)?;
    if role::drops_last_owner(
        current_role,
        Some(body.role),
        owners(&txn, scope.space_id).await?,
    ) {
        return Err(AppError::Conflict("last_owner"));
    }
    if body.role < current_role {
        drop_grants(&txn, scope.space_id, user_id, Some(body.role)).await?;
    }
    let mut active: user::ActiveModel = current.into();
    active.role = Set(Some(body.role));
    let updated = active.update(&txn).await?;
    txn.commit().await?;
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
    let txn = state.db.begin().await?;
    let actor = lock(&txn, scope.space_id, scope.user_id).await?;
    let current = target(&txn, scope.space_id, user_id).await?;
    let current_role = current.role.ok_or(AppError::NotFound)?;
    role::check_remove(actor, scope.user_id == user_id, current_role)?;
    if role::drops_last_owner(current_role, None, owners(&txn, scope.space_id).await?) {
        return Err(AppError::Conflict("last_owner"));
    }
    drop_grants(&txn, scope.space_id, user_id, None).await?;
    user::Entity::delete_by_id(user_id).exec(&txn).await?;
    txn.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
