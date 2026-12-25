//! `feed_tokens` (only the secret's digest stored).

use chrono::{DateTime, Utc};
use sea_orm::sea_query::Expr;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, QueryOrder, Set,
};
use uuid::Uuid;

use super::{SpaceModel, UserModel};
use crate::entity::{feed_token, space, user};

/// A `feed_tokens` row.
pub type FeedTokenModel = feed_token::Model;

/// The token of `prefix` with its space and member.
pub async fn by_prefix(
    db: &impl ConnectionTrait,
    prefix: &str,
) -> Result<Option<(FeedTokenModel, SpaceModel, UserModel)>, DbErr> {
    let Some((t, Some(s))) = feed_token::Entity::find()
        .filter(feed_token::Column::Prefix.eq(prefix))
        .find_also_related(space::Entity)
        .one(db)
        .await?
    else {
        return Ok(None);
    };
    let u = user::Entity::find_by_id(t.user_id)
        .filter(user::Column::SpaceId.eq(t.space_id))
        .one(db)
        .await?;
    Ok(u.map(|u| (t, s, u)))
}

/// Records a use of token `id`; a token revoked meanwhile is no error.
pub async fn touch(db: &impl ConnectionTrait, id: Uuid, now: DateTime<Utc>) -> Result<(), DbErr> {
    feed_token::Entity::update_many()
        .col_expr(feed_token::Column::LastUsedAt, Expr::value(now))
        .filter(feed_token::Column::Id.eq(id))
        .exec(db)
        .await
        .map(drop)
}

pub struct NewFeedToken {
    pub space_id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub prefix: String,
    pub token_digest: Vec<u8>,
}

pub async fn insert(db: &impl ConnectionTrait, new: NewFeedToken) -> Result<FeedTokenModel, DbErr> {
    feed_token::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(new.space_id),
        user_id: Set(new.user_id),
        name: Set(new.name),
        prefix: Set(new.prefix),
        token_digest: Set(new.token_digest),
        created_at: Set(Utc::now()),
        last_used_at: Set(None),
    }
    .insert(db)
    .await
}

/// The tokens of the space (of `user_id` only when given), newest first.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    user_id: Option<Uuid>,
) -> Result<Vec<FeedTokenModel>, DbErr> {
    let mut q = feed_token::Entity::find().filter(feed_token::Column::SpaceId.eq(space_id));
    if let Some(user_id) = user_id {
        q = q.filter(feed_token::Column::UserId.eq(user_id));
    }
    q.order_by_desc(feed_token::Column::CreatedAt)
        .order_by_desc(feed_token::Column::Id)
        .all(db)
        .await
}

/// How many tokens `user_id` holds in the space.
pub async fn count_of(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<u64, DbErr> {
    feed_token::Entity::find()
        .filter(feed_token::Column::SpaceId.eq(space_id))
        .filter(feed_token::Column::UserId.eq(user_id))
        .count(db)
        .await
}

/// Deletes token `id` of the space (only when it is `user_id`'s, when given);
/// the number of rows deleted.
pub async fn delete(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    user_id: Option<Uuid>,
) -> Result<u64, DbErr> {
    let mut q = feed_token::Entity::delete_many()
        .filter(feed_token::Column::Id.eq(id))
        .filter(feed_token::Column::SpaceId.eq(space_id));
    if let Some(user_id) = user_id {
        q = q.filter(feed_token::Column::UserId.eq(user_id));
    }
    Ok(q.exec(db).await?.rows_affected)
}

/// Deletes every token of `user_id` in the space.
pub async fn delete_of_user(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    user_id: Uuid,
) -> Result<(), DbErr> {
    feed_token::Entity::delete_many()
        .filter(feed_token::Column::SpaceId.eq(space_id))
        .filter(feed_token::Column::UserId.eq(user_id))
        .exec(db)
        .await
        .map(drop)
}
