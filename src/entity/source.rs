use sea_orm::entity::prelude::*;

use crate::domain::kinds::{SourceImages, SourceRelevance};

/// A source domain of a space (exact match): its relevance and what the
/// article fetcher does for it.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "sources")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub space_id: Uuid,
    #[sea_orm(primary_key, auto_increment = false)]
    pub domain: String,
    pub relevance: SourceRelevance,
    /// CSS selectors: only the content of matching elements is kept.
    pub include: Vec<String>,
    /// CSS selectors: the content of matching elements is dropped.
    pub exclude: Vec<String>,
    pub try_md_variant: bool,
    pub user_agent: Option<String>,
    pub accept_language: Option<String>,
    pub fetch_articles: bool,
    pub images: SourceImages,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
