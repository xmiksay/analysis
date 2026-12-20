use sea_orm::entity::prelude::*;

/// A reader space's accepted follow of a publisher (phase 11).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "space_follows")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub reader_space_id: Uuid,
    #[sea_orm(primary_key, auto_increment = false)]
    pub publisher_space_id: Uuid,
    pub created_at: DateTimeUtc,
    /// A user of the reader (no foreign key).
    pub created_by: Option<Uuid>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
