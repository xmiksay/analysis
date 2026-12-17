use sea_orm::entity::prelude::*;

use crate::space::role::Role;

/// A pending, single-use invitation; accepting it deletes the row.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "invitations")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    /// Where the link was sent; whoever accepts it becomes the member.
    pub email: String,
    pub role: Role,
    pub token_digest: Vec<u8>,
    /// The inviting member; `None` for the CLI or a member who left.
    pub created_by: Option<Uuid>,
    pub created_at: DateTimeUtc,
    pub expires_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
