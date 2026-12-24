use sea_orm::entity::prelude::*;

/// One value of a series at one instant.
#[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
#[sea_orm(table_name = "series_points")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub space_id: Uuid,
    #[sea_orm(primary_key, auto_increment = false)]
    pub series_id: Uuid,
    #[sea_orm(primary_key, auto_increment = false)]
    pub ts: DateTimeUtc,
    /// Finite (a DB check); the close of an OHLCV point.
    pub value: f64,
    /// `open`, `high`, `low`: all three or none (a DB check).
    pub open: Option<f64>,
    pub high: Option<f64>,
    pub low: Option<f64>,
    /// ≥ 0.
    pub volume: Option<f64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
