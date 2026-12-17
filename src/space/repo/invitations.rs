//! `invitations`: pending invitations (only the token's digest stored).

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder,
    Set,
};
use uuid::Uuid;

use crate::entity::invitation;
use crate::space::role::Role;

/// An `invitations` row.
pub type InvitationModel = invitation::Model;

pub struct NewInvitation {
    pub space_id: Uuid,
    pub email: String,
    pub role: Role,
    pub token_digest: Vec<u8>,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

pub async fn insert(
    db: &impl ConnectionTrait,
    new: NewInvitation,
) -> Result<InvitationModel, DbErr> {
    invitation::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(new.space_id),
        email: Set(new.email),
        role: Set(new.role),
        token_digest: Set(new.token_digest),
        created_by: Set(new.created_by),
        created_at: Set(new.created_at),
        expires_at: Set(new.expires_at),
    }
    .insert(db)
    .await
}

/// The invitations of the space not expired at `now`, newest first.
pub async fn pending(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    now: DateTime<Utc>,
) -> Result<Vec<InvitationModel>, DbErr> {
    invitation::Entity::find()
        .filter(invitation::Column::SpaceId.eq(space_id))
        .filter(invitation::Column::ExpiresAt.gt(now))
        .order_by_desc(invitation::Column::CreatedAt)
        .all(db)
        .await
}

/// Deletes invitation `id` of the space; the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<u64, DbErr> {
    Ok(invitation::Entity::delete_many()
        .filter(invitation::Column::Id.eq(id))
        .filter(invitation::Column::SpaceId.eq(space_id))
        .exec(db)
        .await?
        .rows_affected)
}

/// Deletes and returns the live invitation of `token_digest` in the space.
pub async fn consume(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    token_digest: Vec<u8>,
    now: DateTime<Utc>,
) -> Result<Option<InvitationModel>, DbErr> {
    Ok(invitation::Entity::delete_many()
        .filter(invitation::Column::TokenDigest.eq(token_digest))
        .filter(invitation::Column::SpaceId.eq(space_id))
        .filter(invitation::Column::ExpiresAt.gt(now))
        .exec_with_returning(db)
        .await?
        .into_iter()
        .next())
}

/// Deletes every invitation `user_id` created in the space.
pub async fn delete_by_creator(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<(), DbErr> {
    invitation::Entity::delete_many()
        .filter(invitation::Column::SpaceId.eq(space_id))
        .filter(invitation::Column::CreatedBy.eq(user_id))
        .exec(db)
        .await
        .map(drop)
}
