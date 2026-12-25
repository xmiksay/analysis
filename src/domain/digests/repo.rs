//! Data access of `digests` and the lookups of their link targets (pages and
//! their versions, analyses, series of the space).

use chrono::{DateTime, Utc};
use sea_orm::sea_query::{LockType, OnConflict};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};
use uuid::Uuid;

use super::DigestSummary;
use crate::domain::kinds::{AnalysisStatus, LinkTo};
use crate::entity::digest::{self, Column};
use crate::repo_util::Sql;

/// A `digests` row.
pub type DigestModel = digest::Model;

fn by_run(space_id: Uuid, run: DateTime<Utc>) -> sea_orm::Select<digest::Entity> {
    digest::Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Run.eq(run))
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    run: DateTime<Utc>,
) -> Result<Option<DigestModel>, DbErr> {
    by_run(space_id, run).one(db).await
}

/// The latest `limit` digests, whole (the feeds), newest run first.
pub async fn latest(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    limit: u64,
) -> Result<Vec<DigestModel>, DbErr> {
    digest::Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .order_by_desc(Column::Run)
        .limit(limit)
        .all(db)
        .await
}

/// The digest, its row locked (`FOR NO KEY UPDATE`) until the transaction ends.
pub async fn find_for_update(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    run: DateTime<Utc>,
) -> Result<Option<DigestModel>, DbErr> {
    by_run(space_id, run)
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

/// Inserts `d` unless its run exists (`ON CONFLICT DO NOTHING`, waiting for a
/// concurrent insert of it to end): `None` then.
pub async fn insert_new(
    db: &impl ConnectionTrait,
    d: DigestModel,
) -> Result<Option<DigestModel>, DbErr> {
    let am = digest::ActiveModel {
        id: Set(d.id),
        space_id: Set(d.space_id),
        run: Set(d.run),
        title: Set(d.title),
        summary: Set(d.summary),
        body: Set(d.body),
        pages: Set(d.pages),
        analyses: Set(d.analyses),
        series: Set(d.series),
        markets: Set(d.markets),
        refs: Set(d.refs),
        created_at: Set(d.created_at),
        updated_at: Set(d.updated_at),
    };
    let mut rows = digest::Entity::insert(am)
        .on_conflict(
            OnConflict::columns([Column::SpaceId, Column::Run])
                .do_nothing()
                .to_owned(),
        )
        .exec_with_returning_many(db)
        .await?;
    Ok(rows.pop())
}

/// Stores `next` over the locked row `current` (all but the key and
/// `created_at`).
pub async fn update(
    db: &impl ConnectionTrait,
    current: DigestModel,
    next: DigestModel,
) -> Result<DigestModel, DbErr> {
    let mut am: digest::ActiveModel = current.into();
    am.title = Set(next.title);
    am.summary = Set(next.summary);
    am.body = Set(next.body);
    am.pages = Set(next.pages);
    am.analyses = Set(next.analyses);
    am.series = Set(next.series);
    am.markets = Set(next.markets);
    am.refs = Set(next.refs);
    am.updated_at = Set(next.updated_at);
    am.update(db).await
}

/// Deletes the digest (its link rows cascade); the number of rows deleted.
pub async fn delete(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    run: DateTime<Utc>,
) -> Result<u64, DbErr> {
    Ok(digest::Entity::delete_many()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Run.eq(run))
        .exec(db)
        .await?
        .rows_affected)
}

/// The digests with `from ≤ run ≤ to`, newest first, without bodies, at most
/// `limit`; and their number.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    from: Option<DateTime<Utc>>,
    to: Option<DateTime<Utc>>,
    limit: u64,
) -> Result<(Vec<DigestSummary>, u64), DbErr> {
    let mut q = digest::Entity::find().filter(Column::SpaceId.eq(space_id));
    if let Some(from) = from {
        q = q.filter(Column::Run.gte(from));
    }
    if let Some(to) = to {
        q = q.filter(Column::Run.lte(to));
    }
    let total = q.clone().count(db).await?;
    let items = q
        .select_only()
        .columns([
            Column::Run,
            Column::Title,
            Column::Summary,
            Column::CreatedAt,
            Column::UpdatedAt,
        ])
        .order_by_desc(Column::Run)
        .limit(limit)
        .into_model::<DigestSummary>()
        .all(db)
        .await?;
    Ok((items, total))
}

/// An overview page or review found by key, with its current version.
#[derive(Debug, FromQueryResult)]
pub struct PageRow {
    pub topic: String,
    /// `None`: the review.
    pub page: Option<String>,
    /// The page's title, a review's topic title.
    pub title: String,
    pub page_id: Uuid,
    pub version_id: Uuid,
}

/// The pages of `keys` (`(topic, page)`, `None`: the topic's review) that exist.
pub async fn pages(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    keys: &[(String, Option<String>)],
) -> anyhow::Result<Vec<PageRow>> {
    if keys.is_empty() {
        return Ok(Vec::new());
    }
    let topics: Vec<String> = keys.iter().map(|(t, _)| t.clone()).collect();
    // A review has no slug: '' stands for it (no page slug is empty).
    let slugs: Vec<String> = keys
        .iter()
        .map(|(_, p)| p.clone().unwrap_or_default())
        .collect();
    let mut q = Sql::new("");
    let (s, t, p) = (q.bind(space_id), q.bind(topics), q.bind(slugs));
    q.push(&format!(
        "SELECT t.slug AS topic, p.slug AS page, coalesce(p.title, t.title) AS title, \
           p.id AS page_id, p.version_id \
         FROM pages p JOIN topics t ON t.space_id = p.space_id AND t.id = p.topic_id \
         WHERE p.space_id = {s} \
           AND (t.slug, coalesce(p.slug, '')) IN (SELECT * FROM unnest({t}::text[], {p}::text[]))"
    ));
    q.all(db).await
}

/// A page version found by id.
#[derive(Debug, FromQueryResult)]
pub struct VersionRow {
    pub id: Uuid,
    pub page_id: Uuid,
    pub created_at: DateTime<Utc>,
}

/// The page versions of the space among `ids`.
pub async fn versions(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    ids: Vec<Uuid>,
) -> anyhow::Result<Vec<VersionRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut q = Sql::new("");
    let (s, ids) = (q.bind(space_id), q.bind(ids));
    q.push(&format!(
        "SELECT id, page_id, created_at FROM page_versions \
         WHERE space_id = {s} AND id = ANY({ids}::uuid[])"
    ));
    q.all(db).await
}

/// The display name of a linked analysis (its title, status) or series (its
/// name), found by slug.
#[derive(Debug, FromQueryResult)]
pub struct NameRow {
    pub kind: LinkTo,
    pub slug: String,
    pub name: String,
    /// An analysis' status (`None` for a series).
    pub status: Option<AnalysisStatus>,
}

/// The names of the space's analyses among `analyses` and series among
/// `series`, in one statement (none when both are empty).
pub async fn names(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    analyses: &[String],
    series: &[String],
) -> anyhow::Result<Vec<NameRow>> {
    if analyses.is_empty() && series.is_empty() {
        return Ok(Vec::new());
    }
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let (a, v) = (q.bind(analyses.to_vec()), q.bind(series.to_vec()));
    q.push(&format!(
        "SELECT 'analysis' AS kind, slug, title AS name, status FROM analyses \
           WHERE space_id = {s} AND slug = ANY({a}::text[]) \
         UNION ALL SELECT 'series', slug, name, NULL::text FROM series \
           WHERE space_id = {s} AND slug = ANY({v}::text[])"
    ));
    q.all(db).await
}
