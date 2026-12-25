use sea_orm::entity::prelude::*;

/// A space's API key of one keyed connector provider (phase 12), encrypted
/// (`crypto::Field::ConnectorKey`); set by an admin in the UI or over the CLI.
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
    /// When the key was last set (the UI's "set at").
    pub updated_at: DateTimeUtc,
    /// The key's last 4 characters, unencrypted (`None`: a key shorter than
    /// 16 characters, or stored before they were kept).
    pub last4: Option<String>,
    /// Who set it: a user or an API token with its label at the time
    /// (`None`: stored before it was kept).
    pub set_by_user_id: Option<Uuid>,
    pub set_by_token_id: Option<Uuid>,
    pub set_by_label: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
