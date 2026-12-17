//! Data access of `source_relevance` (space defaults) and
//! `topic_source_relevance` (topic overrides).

use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect,
};
use uuid::Uuid;

use crate::entity::{source_relevance, topic_source_relevance};

/// A space default (`source_relevance` row).
pub type DefaultModel = source_relevance::Model;
/// A topic override (`topic_source_relevance` row).
pub type OverrideModel = topic_source_relevance::Model;

/// Every space default, by domain.
pub async fn defaults(
    db: &impl ConnectionTrait,
    space_id: Uuid,
) -> Result<Vec<DefaultModel>, DbErr> {
    source_relevance::Entity::find()
        .filter(source_relevance::Column::SpaceId.eq(space_id))
        .order_by_asc(source_relevance::Column::Domain)
        .all(db)
        .await
}

/// The space defaults of `domains` (unordered).
pub async fn defaults_among(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domains: Vec<&str>,
) -> Result<Vec<DefaultModel>, DbErr> {
    source_relevance::Entity::find()
        .filter(source_relevance::Column::SpaceId.eq(space_id))
        .filter(source_relevance::Column::Domain.is_in(domains))
        .all(db)
        .await
}

/// One page of the space defaults by domain, and their number.
pub async fn page_defaults(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    limit: u64,
    offset: u64,
) -> Result<(Vec<DefaultModel>, u64), DbErr> {
    let base =
        source_relevance::Entity::find().filter(source_relevance::Column::SpaceId.eq(space_id));
    let total = base.clone().count(db).await?;
    let items = base
        .order_by_asc(source_relevance::Column::Domain)
        .limit(limit)
        .offset(offset)
        .all(db)
        .await?;
    Ok((items, total))
}

/// Every override of the space.
pub async fn overrides(
    db: &impl ConnectionTrait,
    space_id: Uuid,
) -> Result<Vec<OverrideModel>, DbErr> {
    topic_source_relevance::Entity::find()
        .filter(topic_source_relevance::Column::SpaceId.eq(space_id))
        .all(db)
        .await
}

/// One page of a topic's overrides by domain, and their number.
pub async fn page_overrides(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    limit: u64,
    offset: u64,
) -> Result<(Vec<OverrideModel>, u64), DbErr> {
    let base = topic_source_relevance::Entity::find()
        .filter(topic_source_relevance::Column::SpaceId.eq(space_id))
        .filter(topic_source_relevance::Column::TopicId.eq(topic_id));
    let total = base.clone().count(db).await?;
    let items = base
        .order_by_asc(topic_source_relevance::Column::Domain)
        .limit(limit)
        .offset(offset)
        .all(db)
        .await?;
    Ok((items, total))
}

pub async fn upsert_default(db: &impl ConnectionTrait, row: DefaultModel) -> Result<(), DbErr> {
    source_relevance::Entity::insert(source_relevance::ActiveModel::from(row))
        .on_conflict(
            OnConflict::columns([
                source_relevance::Column::SpaceId,
                source_relevance::Column::Domain,
            ])
            .update_columns([
                source_relevance::Column::Relevance,
                source_relevance::Column::UpdatedAt,
            ])
            .to_owned(),
        )
        .exec(db)
        .await
        .map(drop)
}

pub async fn upsert_override(db: &impl ConnectionTrait, row: OverrideModel) -> Result<(), DbErr> {
    topic_source_relevance::Entity::insert(topic_source_relevance::ActiveModel::from(row))
        .on_conflict(
            OnConflict::columns([
                topic_source_relevance::Column::TopicId,
                topic_source_relevance::Column::Domain,
            ])
            .update_columns([
                topic_source_relevance::Column::Relevance,
                topic_source_relevance::Column::UpdatedAt,
            ])
            .to_owned(),
        )
        .exec(db)
        .await
        .map(drop)
}

/// Deletes the space default of `domain`; the number of rows deleted.
pub async fn delete_default(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: String,
) -> Result<u64, DbErr> {
    Ok(source_relevance::Entity::delete_by_id((space_id, domain))
        .exec(db)
        .await?
        .rows_affected)
}

/// Deletes the override of `domain` in the topic; the number of rows deleted.
pub async fn delete_override(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    domain: String,
) -> Result<u64, DbErr> {
    Ok(topic_source_relevance::Entity::delete_many()
        .filter(topic_source_relevance::Column::SpaceId.eq(space_id))
        .filter(topic_source_relevance::Column::TopicId.eq(topic_id))
        .filter(topic_source_relevance::Column::Domain.eq(domain))
        .exec(db)
        .await?
        .rows_affected)
}
