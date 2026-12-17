//! Members of a space: list, change role, remove / leave.
//!
//! Every change runs in a transaction holding the space row's lock, so
//! concurrent changes of one space serialize and the last-owner rule cannot be
//! raced (two owners demoting each other at once).

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, PaginatorTrait, QueryFilter,
    QueryOrder, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::app::AppState;
use crate::entity::{member, space, user};
use crate::error::{AppError, ErrorBody};
use crate::extract::{self, Body};
use crate::space::role::{self, Role};
use crate::space::scope::{ActorId, Admin, SpaceScope, Viewer};

#[derive(Debug, Serialize, ToSchema)]
pub struct MemberInfo {
    pub user_id: Uuid,
    pub email: Option<String>,
    pub name: Option<String>,
    pub role: Role,
    pub joined_at: DateTime<Utc>,
}

fn info(m: member::Model, u: Option<user::Model>) -> MemberInfo {
    MemberInfo {
        user_id: m.user_id,
        email: u.as_ref().and_then(|u| u.email.clone()),
        name: u.and_then(|u| u.name),
        role: m.role,
        joined_at: m.created_at,
    }
}

/// Locks the space row for the rest of `txn` and returns the actor's role as
/// of now (it may have changed since the extractor read it).
pub async fn lock(txn: &DatabaseTransaction, scope: &SpaceScope) -> Result<Role, AppError> {
    space::Entity::find_by_id(scope.space_id)
        .lock_exclusive()
        .one(txn)
        .await?
        .ok_or(AppError::NotFound)?;
    match scope.actor {
        ActorId::User(id) => Ok(member::Entity::find_by_id((scope.space_id, id))
            .one(txn)
            .await?
            .ok_or(AppError::NotFound)?
            .role),
        ActorId::Token(_) => Ok(scope.role),
    }
}

async fn owners(txn: &DatabaseTransaction, space_id: Uuid) -> Result<u64, AppError> {
    Ok(member::Entity::find()
        .filter(member::Column::SpaceId.eq(space_id))
        .filter(member::Column::Role.eq(Role::Owner))
        .count(txn)
        .await?)
}

async fn target(
    txn: &DatabaseTransaction,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<member::Model, AppError> {
    member::Entity::find_by_id((space_id, user_id))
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
    let rows = member::Entity::find()
        .filter(member::Column::SpaceId.eq(scope.space_id))
        .find_also_related(user::Entity)
        .order_by_asc(member::Column::CreatedAt)
        .all(&state.db)
        .await?;
    Ok(Json(rows.into_iter().map(|(m, u)| info(m, u)).collect()))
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
        (status = 200, description = "Role changed (admin+; never above your own role, \
            only owners touch owners)", body = MemberInfo),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 409, description = "`last_owner`: the space would have no owner", body = ErrorBody),
    )
)]
pub async fn set_role(
    State(state): State<AppState>,
    scope: Admin,
    Path(user_id): Path<String>,
    Body(body): Body<SetRole>,
) -> Result<Json<MemberInfo>, AppError> {
    let user_id = extract::id(&user_id)?;
    let txn = state.db.begin().await?;
    let actor = lock(&txn, &scope).await?;
    let current = target(&txn, scope.space_id, user_id).await?;
    role::check_role_change(actor, current.role, body.role)?;
    if role::drops_last_owner(
        current.role,
        Some(body.role),
        owners(&txn, scope.space_id).await?,
    ) {
        return Err(AppError::Conflict("last_owner"));
    }
    let mut active: member::ActiveModel = current.into();
    active.role = Set(body.role);
    let updated = active.update(&txn).await?;
    let u = user::Entity::find_by_id(user_id).one(&txn).await?;
    txn.commit().await?;
    Ok(Json(info(updated, u)))
}

#[utoipa::path(
    operation_id = "remove_member",
    delete, path = "/api/members/{user_id}", tag = "members",
    params(("user_id" = Uuid, Path)),
    responses(
        (status = 204, description = "Removed (admin+; only owners remove owners) or left \
            (anyone, own id)"),
        (status = 403, description = "`forbidden`", body = ErrorBody),
        (status = 409, description = "`last_owner`: the space would have no owner", body = ErrorBody),
    )
)]
pub async fn remove(
    State(state): State<AppState>,
    scope: Viewer,
    Path(user_id): Path<String>,
) -> Result<StatusCode, AppError> {
    let user_id = extract::id(&user_id)?;
    let txn = state.db.begin().await?;
    let actor = lock(&txn, &scope).await?;
    let current = target(&txn, scope.space_id, user_id).await?;
    role::check_remove(actor, scope.user_id() == Some(user_id), current.role)?;
    if role::drops_last_owner(current.role, None, owners(&txn, scope.space_id).await?) {
        return Err(AppError::Conflict("last_owner"));
    }
    member::Entity::delete_by_id((scope.space_id, user_id))
        .exec(&txn)
        .await?;
    txn.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
