//! Table and column names of `m20261219_000001_domain` (frozen with it).

use sea_orm_migration::prelude::*;

#[derive(DeriveIden, Clone, Copy)]
pub enum Tags {
    Table,
    SpaceId,
    Slug,
    Name,
    Description,
    Color,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum Topics {
    Table,
    Id,
    SpaceId,
    ParentId,
    Slug,
    Title,
    Description,
    Position,
    Tags,
    CreatedAt,
    UpdatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum SourceRelevance {
    Table,
    SpaceId,
    Domain,
    Relevance,
    UpdatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum TopicSourceRelevance {
    Table,
    SpaceId,
    TopicId,
    Domain,
    Relevance,
    UpdatedAt,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum News {
    Table,
    Id,
    SpaceId,
    FeedId,
    Guid,
    Url,
    CanonicalUrl,
    Domain,
    Title,
    Summary,
    PublishedAt,
    Status,
    ArticleMarkdown,
    ArticleStatus,
    ArticleError,
    Tags,
    CreatedAt,
    UpdatedAt,
    Tsv,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum NewsTopics {
    Table,
    SpaceId,
    NewsId,
    TopicId,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum Analyses {
    Table,
    Id,
    SpaceId,
    Slug,
    Title,
    Summary,
    Body,
    Status,
    SupersedesId,
    Relevance,
    Impact,
    Confidence,
    Tags,
    Keywords,
    CreatedAt,
    UpdatedAt,
    Tsv,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum AnalysisTopics {
    Table,
    SpaceId,
    AnalysisId,
    TopicId,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum AnalysisSources {
    Table,
    SpaceId,
    AnalysisId,
    Position,
    Url,
    Domain,
    Title,
    PublishedAt,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum AnalysisNews {
    Table,
    SpaceId,
    AnalysisId,
    NewsId,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum Pages {
    Table,
    Id,
    SpaceId,
    TopicId,
    Kind,
    Slug,
    Title,
    Position,
    Summary,
    Body,
    VersionId,
    VersionAt,
    Tags,
    CreatedAt,
    UpdatedAt,
    Tsv,
}

#[derive(DeriveIden, Clone, Copy)]
pub enum PageVersions {
    Table,
    Id,
    SpaceId,
    PageId,
    Summary,
    Body,
    AuthorUserId,
    AuthorTokenId,
    AuthorLabel,
    CreatedAt,
}
