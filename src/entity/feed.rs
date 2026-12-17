use sea_orm::entity::prelude::*;

use crate::domain::kinds::FeedArticles;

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
    /// Where the feed's articles come from.
    pub articles: FeedArticles,
    /// Conditional GET state of the last successful fetch.
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_polled_at: Option<DateTimeUtc>,
    /// Due time (from the row's interval, in SQL, when a poll is recorded).
    pub next_poll_at: DateTimeUtc,
    /// A poll in progress (worker claim or poll-now) holds the feed until
    /// then; cleared when the poll is recorded.
    pub poll_lease_until: Option<DateTimeUtc>,
    pub last_error: Option<String>,
    pub last_error_at: Option<DateTimeUtc>,
    pub consecutive_failures: i32,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
