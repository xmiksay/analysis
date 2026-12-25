use sea_orm::entity::prelude::*;

use crate::domain::kinds::SeriesPolarity;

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
    /// The connector (phase 12): kind, params (an object), transform; all or none.
    pub connector_kind: Option<String>,
    pub connector_params: Option<Json>,
    pub connector_transform: Option<String>,
    /// Moved by every connector change (a run records only its own version).
    pub connector_version: i32,
    /// When the worker syncs it next (`None` without a connector).
    pub sync_due_at: Option<DateTimeUtc>,
    /// The due run fetches the full 10 years.
    pub sync_backfill: bool,
    /// A run holds it until then.
    pub sync_lease_until: Option<DateTimeUtc>,
    /// The last run: when, its error (`None`: success), the points it wrote.
    pub synced_at: Option<DateTimeUtc>,
    pub sync_error: Option<String>,
    pub synced_points: Option<i32>,
    /// Shown on the dashboard's markets widget (phase 12 C).
    pub pinned: bool,
    /// Whether a rise is good (phase 13): colours the changes.
    pub polarity: SeriesPolarity,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
