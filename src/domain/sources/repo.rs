//! Data access of `sources`, and the domain-wide article refetch.

use sea_orm::sea_query::{LockType, OnConflict};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect,
};
use uuid::Uuid;

use crate::domain::kinds::SourceRelevance;
use crate::entity::source::{self, Column};
use crate::repo_util::Sql;

pub type SourceModel = source::Model;

fn of_space(space_id: Uuid) -> sea_orm::Select<source::Entity> {
    source::Entity::find().filter(Column::SpaceId.eq(space_id))
}

/// One page of the records by domain (of one `relevance`, when given), and
/// their number.
pub async fn page(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    relevance: Option<SourceRelevance>,
    limit: u64,
    offset: u64,
) -> Result<(Vec<SourceModel>, u64), DbErr> {
    let mut base = of_space(space_id);
    if let Some(r) = relevance {
        base = base.filter(Column::Relevance.eq(r));
    }
    let total = base.clone().count(db).await?;
    let items = base
        .order_by_asc(Column::Domain)
        .limit(limit)
        .offset(offset)
        .all(db)
        .await?;
    Ok((items, total))
}

pub async fn count(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    of_space(space_id).count(db).await
}

/// Every record of the space.
pub async fn all(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<SourceModel>, DbErr> {
    of_space(space_id).all(db).await
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
) -> Result<Option<SourceModel>, DbErr> {
    source::Entity::find_by_id((space_id, domain.to_string()))
        .one(db)
        .await
}

/// The record of `domain`, its row locked (`FOR NO KEY UPDATE`) until the
/// transaction ends.
pub async fn find_for_update(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
) -> Result<Option<SourceModel>, DbErr> {
    source::Entity::find_by_id((space_id, domain.to_string()))
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

/// The records of `domains` (unordered).
pub async fn among(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domains: Vec<String>,
) -> Result<Vec<SourceModel>, DbErr> {
    of_space(space_id)
        .filter(Column::Domain.is_in(domains))
        .all(db)
        .await
}

/// Inserts the record or replaces every field but `created_at`.
pub async fn upsert(db: &impl ConnectionTrait, row: SourceModel) -> Result<(), DbErr> {
    source::Entity::insert(source::ActiveModel::from(row))
        .on_conflict(
            OnConflict::columns([Column::SpaceId, Column::Domain])
                .update_columns([
                    Column::Relevance,
                    Column::Include,
                    Column::Exclude,
                    Column::TryMdVariant,
                    Column::UserAgent,
                    Column::AcceptLanguage,
                    Column::FetchArticles,
                    Column::Images,
                    Column::UpdatedAt,
                ])
                .to_owned(),
        )
        .exec(db)
        .await
        .map(drop)
}

/// Deletes the record of `domain`; the number of rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, domain: &str) -> Result<u64, DbErr> {
    Ok(source::Entity::delete_by_id((space_id, domain.to_string()))
        .exec(db)
        .await?
        .rows_affected)
}

/// Makes the article of every non-ignored news item of exactly `domain`
/// `pending` again (error and lease cleared); the number of items. The rows
/// are locked in id order first, like every multi-row news update
/// (`news::repo::mark_analyzed`): two such writers never deadlock.
pub async fn queue_refetch(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let (space, d) = (q.bind(space_id), q.bind(domain));
    q.push(&format!(
        "WITH locked AS (SELECT id FROM news \
           WHERE space_id = {space} AND domain = {d} AND status <> 'ignored' \
           ORDER BY id FOR NO KEY UPDATE) \
         UPDATE news SET article_status = 'pending', article_error = NULL, \
         article_lease_until = NULL, article_attempts = 0, article_attachment = NULL, \
         updated_at = now() \
         WHERE id IN (SELECT id FROM locked)"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected())
}
