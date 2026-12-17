use sea_orm::entity::prelude::*;

use crate::space::role::Role;

/// A person in one space, identified by `(space_id, issuer, subject)` of the
/// space's OIDC provider. Membership lives here: `role` is `None` for someone
/// who logged in but has no access (yet).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "users")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    pub issuer: String,
    pub subject: String,
    /// From the ID token, updated on every login.
    pub email: Option<String>,
    /// The provider's `email_verified` (false when absent).
    pub email_verified: bool,
    pub name: Option<String>,
    pub role: Option<Role>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
    /// Set by every successful login (`idp` mode: the creator's API tokens
    /// stop working 30 days after it).
    pub last_login_at: Option<DateTimeUtc>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(
        belongs_to = "super::space::Entity",
        from = "Column::SpaceId",
        to = "super::space::Column::Id"
    )]
    Space,
}

impl Related<super::space::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::Space.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
