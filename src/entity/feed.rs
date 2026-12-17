use sea_orm::entity::prelude::*;

/// An RSS / Atom feed of a space, polled by the feed worker.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "feeds")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    pub url: String,
    /// Empty: filled from the feed at the next successful poll.
    pub title: String,
    pub poll_interval_minutes: i32,
    pub enabled: bool,
    /// Conditional GET state of the last successful fetch.
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_polled_at: Option<DateTimeUtc>,
    /// Due time; a claiming worker moves it ahead as its lease.
    pub next_poll_at: DateTimeUtc,
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTimeUtc>,
    pub consecutive_failures: i32,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
