//! `users`: the people of a space and their roles.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, Set,
};
use uuid::Uuid;

use crate::entity::user;
use crate::space::role::Role;

/// A `users` row.
pub type UserModel = user::Model;

pub async fn by_id(db: &impl ConnectionTrait, id: Uuid) -> Result<Option<UserModel>, DbErr> {
    user::Entity::find_by_id(id).one(db).await
}

/// The user `id` if it belongs to `space_id`.
pub async fn in_space(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<UserModel>, DbErr> {
    user::Entity::find_by_id(id)
        .filter(user::Column::SpaceId.eq(space_id))
        .one(db)
        .await
}

/// The user `id` of `space_id` if it has a role (a member).
pub async fn member(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<UserModel>, DbErr> {
    user::Entity::find_by_id(id)
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Role.is_not_null())
        .one(db)
        .await
}

/// The members of the space, oldest first.
pub async fn members(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<UserModel>, DbErr> {
    user::Entity::find()
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Role.is_not_null())
        .order_by_asc(user::Column::CreatedAt)
        .all(db)
        .await
}

pub async fn count_members(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    user::Entity::find()
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Role.is_not_null())
        .count(db)
        .await
}

pub async fn count_owners(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    user::Entity::find()
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Role.eq(Role::Owner))
        .count(db)
        .await
}

/// The users `ids` of the space.
pub async fn by_ids(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Vec<Uuid>,
) -> Result<Vec<UserModel>, DbErr> {
    user::Entity::find()
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Id.is_in(ids))
        .all(db)
        .await
}

pub async fn set_role(
    db: &impl ConnectionTrait,
    u: UserModel,
    role: Option<Role>,
) -> Result<UserModel, DbErr> {
    let mut active: user::ActiveModel = u.into();
    active.role = Set(role);
    active.update(db).await
}

pub async fn delete(db: &impl ConnectionTrait, id: Uuid) -> Result<(), DbErr> {
    user::Entity::delete_by_id(id).exec(db).await.map(drop)
}

/// The identity and profile of a login.
pub struct Login {
    pub space_id: Uuid,
    pub issuer: String,
    pub subject: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub name: Option<String>,
}

/// Creates the user of `(space, issuer, subject)` without a role, or refreshes
/// its profile and last login.
pub async fn upsert_login(
    db: &impl ConnectionTrait,
    l: Login,
    now: DateTime<Utc>,
) -> Result<UserModel, DbErr> {
    user::Entity::insert(user::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(l.space_id),
        issuer: Set(l.issuer),
        subject: Set(l.subject),
        email: Set(l.email),
        email_verified: Set(l.email_verified),
        name: Set(l.name),
        role: Set(None),
        created_at: Set(now),
        updated_at: Set(now),
        last_login_at: Set(Some(now)),
    })
    .on_conflict(
        OnConflict::columns([
            user::Column::SpaceId,
            user::Column::Issuer,
            user::Column::Subject,
        ])
        .update_columns([
            user::Column::Email,
            user::Column::EmailVerified,
            user::Column::Name,
            user::Column::UpdatedAt,
            user::Column::LastLoginAt,
        ])
        .to_owned(),
    )
    .exec_with_returning(db)
    .await
}
