use sea_orm::entity::prelude::*;

use crate::domain::kinds::StoreStatus;

/// An image URL of a space's articles, served as `/api/media/{key}`.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "media")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    /// 16 hex digits of SHA-256(url) + the path's image extension, if any.
    pub key: String,
    pub url: String,
    pub created_at: DateTimeUtc,
    /// `None`: not to be stored (served through the proxy).
    pub store_status: Option<StoreStatus>,
    /// The store worker's lease of a `pending` row.
    pub store_lease_until: Option<DateTimeUtc>,
    /// Why the last attempt failed (`failed`).
    pub store_error: Option<String>,
    /// The stored blob (`blobs`), set exactly when `stored`.
    pub blob_sha256: Option<String>,
    pub stored_at: Option<DateTimeUtc>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
