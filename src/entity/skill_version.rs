use sea_orm::entity::prelude::*;

/// A skill's text as one write left it, with its author.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "skill_versions")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    pub skill_slug: String,
    pub name: String,
    pub description: String,
    pub body: String,
    pub author_user_id: Option<Uuid>,
    pub author_token_id: Option<Uuid>,
    pub author_label: String,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
