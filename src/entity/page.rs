use sea_orm::entity::prelude::*;

use crate::domain::kinds::PageKind;

/// An overview page (`slug` + `title`) or a topic's review, holding its current
/// version's text (the generated `tsv` column is not mapped).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "pages")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    pub topic_id: Uuid,
    pub kind: PageKind,
    pub slug: Option<String>,
    pub title: Option<String>,
    pub position: i32,
    pub summary: String,
    pub body: String,
    pub version_id: Uuid,
    pub version_at: DateTimeUtc,
    /// Tag slugs (soft references: may name a deleted tag).
    pub tags: Vec<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
