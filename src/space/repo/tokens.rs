//! `api_tokens` (only the secret's digest stored).

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder,
    Set,
};
use uuid::Uuid;

use super::SpaceModel;
use crate::entity::{api_token, space};
use crate::space::role::Role;

/// An `api_tokens` row.
pub type TokenModel = api_token::Model;

pub async fn by_id(db: &impl ConnectionTrait, id: Uuid) -> Result<Option<TokenModel>, DbErr> {
    api_token::Entity::find_by_id(id).one(db).await
}

/// The token of `digest` with its space.
pub async fn by_digest(
    db: &impl ConnectionTrait,
    digest: Vec<u8>,
) -> Result<Option<(TokenModel, Option<SpaceModel>)>, DbErr> {
    api_token::Entity::find()
        .filter(api_token::Column::TokenDigest.eq(digest))
        .find_also_related(space::Entity)
        .one(db)
        .await
}

pub async fn touch(
    db: &impl ConnectionTrait,
    t: TokenModel,
    now: DateTime<Utc>,
) -> Result<(), DbErr> {
    let mut active: api_token::ActiveModel = t.into();
    active.last_used_at = Set(Some(now));
    active.update(db).await.map(drop)
}

pub struct NewToken {
    pub space_id: Uuid,
    pub name: String,
    pub role: Role,
    pub prefix: String,
    pub token_digest: Vec<u8>,
    pub created_by: Option<Uuid>,
}

pub async fn insert(db: &impl ConnectionTrait, new: NewToken) -> Result<TokenModel, DbErr> {
    api_token::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(new.space_id),
        name: Set(new.name),
        role: Set(new.role),
        prefix: Set(new.prefix),
        token_digest: Set(new.token_digest),
        created_by: Set(new.created_by),
        created_at: Set(Utc::now()),
        last_used_at: Set(None),
    }
    .insert(db)
    .await
}

/// The tokens of the space, newest first.
pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<TokenModel>, DbErr> {
    api_token::Entity::find()
        .filter(api_token::Column::SpaceId.eq(space_id))
        .order_by_desc(api_token::Column::CreatedAt)
        .all(db)
        .await
}

/// Deletes token `id` of the space; the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<u64, DbErr> {
    Ok(api_token::Entity::delete_many()
        .filter(api_token::Column::Id.eq(id))
        .filter(api_token::Column::SpaceId.eq(space_id))
        .exec(db)
        .await?
        .rows_affected)
}

/// Deletes the tokens `user_id` created in the space; only those of `roles`
/// when given.
pub async fn delete_by_creator(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    user_id: Uuid,
    roles: Option<Vec<Role>>,
) -> Result<(), DbErr> {
    let mut q = api_token::Entity::delete_many()
        .filter(api_token::Column::SpaceId.eq(space_id))
        .filter(api_token::Column::CreatedBy.eq(user_id));
    if let Some(roles) = roles {
        q = q.filter(api_token::Column::Role.is_in(roles));
    }
    q.exec(db).await.map(drop)
}
