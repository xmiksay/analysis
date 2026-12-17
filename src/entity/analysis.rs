use sea_orm::entity::prelude::*;

use crate::domain::kinds::{AnalysisRelevance, AnalysisStatus, Confidence, Impact};

/// An analysis (the generated `tsv` column is not mapped).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "analyses")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    pub space_id: Uuid,
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub body: String,
    pub status: AnalysisStatus,
    pub supersedes_id: Option<Uuid>,
    pub relevance: AnalysisRelevance,
    pub impact: Impact,
    pub confidence: Confidence,
    /// Tag slugs (soft references: may name a deleted tag).
    pub tags: Vec<String>,
    pub keywords: Vec<String>,
    pub created_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
