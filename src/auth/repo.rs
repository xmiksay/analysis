//! Data access of browser sessions and pending OIDC logins.

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QuerySelect,
    QueryTrait, Set,
};
use uuid::Uuid;

use crate::entity::{login_state, session, user};
use crate::space::repo::UserModel;

/// A `login_states` row.
pub type LoginStateModel = login_state::Model;
/// A `sessions` row.
pub type SessionModel = session::Model;

pub async fn insert_login_state(
    db: &impl ConnectionTrait,
    row: LoginStateModel,
) -> Result<(), DbErr> {
    login_state::Entity::insert(login_state::ActiveModel {
        state: Set(row.state),
        space_id: Set(row.space_id),
        nonce: Set(row.nonce),
        pkce_verifier: Set(row.pkce_verifier),
        return_to: Set(row.return_to),
        expires_at: Set(row.expires_at),
    })
    .exec(db)
    .await
    .map(drop)
}

/// Deletes and returns the pending login `state` of the space.
pub async fn consume_login_state(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    state: &str,
) -> Result<Option<LoginStateModel>, DbErr> {
    Ok(login_state::Entity::delete_many()
        .filter(login_state::Column::State.eq(state))
        .filter(login_state::Column::SpaceId.eq(space_id))
        .exec_with_returning(db)
        .await?
        .into_iter()
        .next())
}

pub async fn insert_session(
    db: &impl ConnectionTrait,
    user_id: Uuid,
    token_digest: Vec<u8>,
    now: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Result<(), DbErr> {
    session::ActiveModel {
        id: Set(Uuid::new_v4()),
        user_id: Set(user_id),
        token_digest: Set(token_digest),
        created_at: Set(now),
        last_seen_at: Set(now),
        expires_at: Set(expires_at),
    }
    .insert(db)
    .await
    .map(drop)
}

/// The session of `token_digest` unexpired at `now`, with its user when that
/// user belongs to `space_id` and `issuer`.
pub async fn live_session(
    db: &impl ConnectionTrait,
    token_digest: Vec<u8>,
    now: DateTime<Utc>,
    space_id: Uuid,
    issuer: &str,
) -> Result<Option<(SessionModel, Option<UserModel>)>, DbErr> {
    session::Entity::find()
        .filter(session::Column::TokenDigest.eq(token_digest))
        .filter(session::Column::ExpiresAt.gt(now))
        .find_also_related(user::Entity)
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Issuer.eq(issuer))
        .one(db)
        .await
}

/// Sets the session's `last_seen_at` and `expires_at`.
pub async fn touch_session(
    db: &impl ConnectionTrait,
    s: SessionModel,
    now: DateTime<Utc>,
    expires_at: DateTime<Utc>,
) -> Result<(), DbErr> {
    let mut active: session::ActiveModel = s.into();
    active.last_seen_at = Set(now);
    active.expires_at = Set(expires_at);
    active.update(db).await.map(drop)
}

pub async fn delete_sessions_of_user(
    db: &impl ConnectionTrait,
    user_id: Uuid,
) -> Result<(), DbErr> {
    session::Entity::delete_many()
        .filter(session::Column::UserId.eq(user_id))
        .exec(db)
        .await
        .map(drop)
}

/// Deletes the sessions of the users of `space_id` from `issuer`; how many.
pub async fn delete_sessions_of_issuer(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    issuer: &str,
) -> Result<u64, DbErr> {
    let users = user::Entity::find()
        .select_only()
        .column(user::Column::Id)
        .filter(user::Column::SpaceId.eq(space_id))
        .filter(user::Column::Issuer.eq(issuer))
        .into_query();
    Ok(session::Entity::delete_many()
        .filter(session::Column::UserId.in_subquery(users))
        .exec(db)
        .await?
        .rows_affected)
}

pub async fn delete_session(db: &impl ConnectionTrait, token_digest: Vec<u8>) -> Result<(), DbErr> {
    session::Entity::delete_many()
        .filter(session::Column::TokenDigest.eq(token_digest))
        .exec(db)
        .await
        .map(drop)
}
