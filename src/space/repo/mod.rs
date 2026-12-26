//! Data access of spaces, their users, invitations, API tokens and owner
//! grants (sessions and pending logins: `auth::repo`). Plain queries over any
//! connection or transaction; the rules live in `space::service`.

pub mod connector_keys;
pub mod feed_tokens;
pub mod grants;
pub mod invitations;
pub mod tokens;
pub mod users;

use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, Set, Unchanged,
};
use uuid::Uuid;

use crate::entity::{space, user};
use crate::space::access::AccessMode;
use crate::space::role::Role;
use crate::space::visibility::Visibility;

pub use users::UserModel;

/// A `spaces` row.
pub type SpaceModel = space::Model;

pub async fn by_id(db: &impl ConnectionTrait, id: Uuid) -> Result<Option<SpaceModel>, DbErr> {
    space::Entity::find_by_id(id).one(db).await
}

/// The space row, locked (`FOR NO KEY UPDATE`) until the transaction ends:
/// excludes the other lockers, not the `KEY SHARE` of a foreign key check, so
/// the space's ordinary inserts never wait for it.
pub async fn by_id_locked(
    db: &impl ConnectionTrait,
    id: Uuid,
) -> Result<Option<SpaceModel>, DbErr> {
    space::Entity::find_by_id(id)
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

pub async fn by_slug(db: &impl ConnectionTrait, slug: &str) -> Result<Option<SpaceModel>, DbErr> {
    space::Entity::find()
        .filter(space::Column::Slug.eq(slug))
        .one(db)
        .await
}

/// The space of `slug` with the user `user_id` if that user belongs to it.
pub async fn by_slug_with_user(
    db: &impl ConnectionTrait,
    slug: &str,
    user_id: Uuid,
) -> Result<Option<(SpaceModel, Option<UserModel>)>, DbErr> {
    space::Entity::find()
        .filter(space::Column::Slug.eq(slug))
        .find_also_related(user::Entity)
        .filter(user::Column::Id.eq(user_id))
        .one(db)
        .await
}

/// Every space by slug.
pub async fn all(db: &impl ConnectionTrait) -> Result<Vec<SpaceModel>, DbErr> {
    space::Entity::find()
        .order_by_asc(space::Column::Slug)
        .all(db)
        .await
}

/// A new space without SMTP, `invite_only`, default role viewer, no domains.
pub struct NewSpace {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub oidc_issuer: String,
    pub oidc_client_id: String,
    pub oidc_client_secret: Vec<u8>,
}

pub async fn insert(db: &impl ConnectionTrait, new: NewSpace) -> Result<SpaceModel, DbErr> {
    space::ActiveModel {
        id: Set(new.id),
        slug: Set(new.slug),
        name: Set(new.name),
        oidc_issuer: Set(new.oidc_issuer),
        oidc_client_id: Set(new.oidc_client_id),
        oidc_client_secret: Set(new.oidc_client_secret),
        smtp_url: Set(None),
        smtp_from: Set(None),
        access_mode: Set(AccessMode::InviteOnly),
        default_role: Set(Role::Viewer),
        allowed_email_domains: Set(Vec::new()),
        created_at: Set(chrono::Utc::now()),
        mcp_remove_tools: Set(false),
        mcp_output_schemas: Set(false),
        visibility: Set(Visibility::Private),
        indexable: Set(false),
        description: Set(String::new()),
        share_news: Set(false),
    }
    .insert(db)
    .await
}

/// The columns of a space to change (`None`: kept).
#[derive(Debug, Default)]
pub struct SpaceUpdate {
    pub name: Option<String>,
    pub oidc_issuer: Option<String>,
    pub oidc_client_id: Option<String>,
    pub oidc_client_secret: Option<Vec<u8>>,
    pub smtp_url: Option<Option<Vec<u8>>>,
    pub smtp_from: Option<Option<String>>,
    pub access_mode: Option<AccessMode>,
    pub default_role: Option<Role>,
    pub allowed_email_domains: Option<Vec<String>>,
    pub mcp_remove_tools: Option<bool>,
    pub mcp_output_schemas: Option<bool>,
    pub visibility: Option<Visibility>,
    pub indexable: Option<bool>,
    pub description: Option<String>,
    pub share_news: Option<bool>,
}

/// Updates the given columns of space `id`; returns the row as stored.
pub async fn update(
    db: &impl ConnectionTrait,
    id: Uuid,
    u: SpaceUpdate,
) -> Result<SpaceModel, DbErr> {
    fn set<T: Into<sea_orm::Value>>(v: Option<T>) -> sea_orm::ActiveValue<T> {
        v.map_or(sea_orm::ActiveValue::NotSet, Set)
    }
    space::ActiveModel {
        id: Unchanged(id),
        name: set(u.name),
        oidc_issuer: set(u.oidc_issuer),
        oidc_client_id: set(u.oidc_client_id),
        oidc_client_secret: set(u.oidc_client_secret),
        smtp_url: set(u.smtp_url),
        smtp_from: set(u.smtp_from),
        access_mode: set(u.access_mode),
        default_role: set(u.default_role),
        allowed_email_domains: set(u.allowed_email_domains),
        mcp_remove_tools: set(u.mcp_remove_tools),
        mcp_output_schemas: set(u.mcp_output_schemas),
        visibility: set(u.visibility),
        indexable: set(u.indexable),
        description: set(u.description),
        share_news: set(u.share_news),
        ..Default::default()
    }
    .update(db)
    .await
}

/// Deletes the space; everything in it cascades.
pub async fn delete(db: &impl ConnectionTrait, id: Uuid) -> Result<(), DbErr> {
    space::Entity::delete_by_id(id).exec(db).await.map(drop)
}
