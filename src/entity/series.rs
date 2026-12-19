use sea_orm::entity::prelude::*;

/// A space-global time series (keyed by slug), linked M:N to topics.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "series")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    pub slug: String,
    pub name: String,
    /// Free text, one line (`CZK`, `%`, `USD bn`); empty: none.
    pub unit: String,
    /// Markdown, ≤ 2000 characters.
    pub description: String,
    /// Points stored (kept by the point writes under the row's lock).
    pub point_count: i64,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
