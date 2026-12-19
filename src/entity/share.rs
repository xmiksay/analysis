use sea_orm::entity::prelude::*;

use crate::domain::kinds::ShareKind;

/// A share: a frozen markdown snapshot of a record, opened by its token.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "shares")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    /// 32 random bytes, base64url (stored readable: the data are public).
    pub token: String,
    pub kind: ShareKind,
    /// The record's key: analysis slug, news id, `{topic}/{page}`, topic slug (review).
    pub origin: String,
    pub title: String,
    /// The snapshot (safe markdown, images as `img/{sha256}.{ext}`).
    pub markdown: String,
    /// A news item's original URL.
    pub source_url: Option<String>,
    pub snapshot_at: DateTimeUtc,
    pub expires_at: Option<DateTimeUtc>,
    pub last_used_at: Option<DateTimeUtc>,
    pub created_by_user_id: Option<Uuid>,
    pub created_by_token_id: Option<Uuid>,
    pub created_by_label: String,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
