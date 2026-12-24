use sea_orm::entity::prelude::*;

/// A procedure the agent loads (per space, keyed by slug); its history is in
/// `skill_versions`.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "skills")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub space_id: Uuid,
    #[sea_orm(primary_key, auto_increment = false)]
    pub slug: String,
    pub name: String,
    /// One line, ≤ 300 characters.
    pub description: String,
    /// Markdown, ≤ 200 KiB.
    pub body: String,
    /// The current version (`skill_versions`).
    pub version_id: Uuid,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
