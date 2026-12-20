use sea_orm::entity::prelude::*;

use crate::domain::kinds::{ArticleSource, ArticleStatus, NewsStatus};

/// A news item (the generated `tsv` column is not mapped).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "news")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    /// The feed it came from; `None`: inserted manually (or its feed was deleted).
    pub feed_id: Option<Uuid>,
    pub guid: Option<String>,
    pub url: String,
    pub canonical_url: String,
    pub domain: String,
    pub title: String,
    pub summary: String,
    pub published_at: Option<DateTimeUtc>,
    pub status: NewsStatus,
    pub article_markdown: Option<String>,
    pub article_status: ArticleStatus,
    pub article_error: Option<String>,
    /// Where the stored article came from (`null`: none, or written via the API).
    pub article_source: Option<ArticleSource>,
    /// A worker fetching the article holds it until then (`pending` only).
    pub article_lease_until: Option<DateTimeUtc>,
    /// Claims of the `pending` article without a recorded result (the
    /// article fetcher fails it at `ingest::ARTICLE_ATTEMPTS`).
    pub article_attempts: i16,
    /// The attachment a fetched PDF article was extracted into.
    pub article_attachment: Option<Uuid>,
    /// Tag slugs (soft references: may name a deleted tag).
    pub tags: Vec<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
