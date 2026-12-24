use sea_orm::entity::prelude::*;

/// A space's API key of one keyed connector provider (phase 12), encrypted
/// (`crypto::Field::ConnectorKey`); set over the CLI only.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "connector_keys")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub space_id: Uuid,
    /// `fred`, `arad`, `tiingo`, `twelvedata`.
    #[sea_orm(primary_key, auto_increment = false)]
    pub provider: String,
    pub secret: Vec<u8>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
