use sea_orm::entity::prelude::*;

/// What one routine run changed (phase 14), keyed by `run` per space (the
/// generated `tsv` column is not mapped).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "digests")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    /// The run's start, whole seconds.
    pub run: DateTimeUtc,
    pub title: String,
    pub summary: String,
    pub body: String,
    /// `[{topic, page, version_id}]` (`page` `null`: the topic's review).
    pub pages: Json,
    /// Analysis slugs.
    pub analyses: Vec<String>,
    /// Series slugs.
    pub series: Vec<String>,
    /// The pinned series' snapshot frozen at the last write.
    pub markets: Json,
    /// What its texts show of the space: image paths, `chart:` + a chart
    /// block's body (the shared image / chart checks, GIN-indexed).
    pub refs: Vec<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
