use sea_orm::entity::prelude::*;

/// A person, identified by `(issuer, subject)` of their OIDC provider.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "users")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub issuer: String,
    pub subject: String,
    /// Informational (from the ID token, updated on every login).
    pub email: Option<String>,
    /// The provider's `email_verified` (false when absent).
    pub email_verified: bool,
    pub name: Option<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
