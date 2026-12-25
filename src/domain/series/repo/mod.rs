//! Data access of `series` and `series_topics`; the points: [`points`], their
//! gaps: [`gaps`], the agent's summary: [`snapshot`].

pub mod gaps;
pub mod points;
pub mod snapshot;
pub mod sync;

use chrono::{DateTime, Utc};
use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, FromQueryResult,
    PaginatorTrait, QueryFilter, QuerySelect, Set,
};
use uuid::Uuid;

use super::SeriesFields;
use crate::entity::series::{self, Column};
use crate::repo_util::{Sql, subtree};

/// A `series` row.
pub type SeriesModel = series::Model;

fn of_space(space_id: Uuid) -> sea_orm::Select<series::Entity> {
    series::Entity::find().filter(Column::SpaceId.eq(space_id))
}

pub async fn count(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    of_space(space_id).count(db).await
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<SeriesModel>, DbErr> {
    of_space(space_id)
        .filter(Column::Slug.eq(slug))
        .one(db)
        .await
}

/// The series, its row locked (`FOR NO KEY UPDATE`) until the transaction
/// ends: its writes (fields, topics, points) take turns.
pub async fn find_for_update(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<Option<SeriesModel>, DbErr> {
    of_space(space_id)
        .filter(Column::Slug.eq(slug))
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

/// The series of `slugs` (unordered).
pub async fn by_slugs(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slugs: &[String],
) -> Result<Vec<SeriesModel>, DbErr> {
    of_space(space_id)
        .filter(Column::Slug.is_in(slugs.iter().map(String::as_str)))
        .all(db)
        .await
}

/// One page by slug (`topic`: linked to it or a subtopic) and the number of all.
pub async fn page(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic: Option<Uuid>,
    limit: u64,
    offset: u64,
) -> anyhow::Result<(Vec<SeriesModel>, u64)> {
    let build = |select: &str| {
        let mut q = Sql::new(select);
        let s = q.bind(space_id);
        q.push(&format!(" FROM series s WHERE s.space_id = {s}"));
        if let Some(t) = topic {
            let t = q.bind(t);
            q.push(&format!(
                " AND s.id IN (SELECT st.series_id FROM series_topics st \
                 WHERE st.space_id = {s} AND st.topic_id IN {})",
                subtree(&s, &t)
            ));
        }
        q
    };
    let total = build("SELECT count(*)").count(db).await?;
    let mut rows = build("SELECT s.*");
    rows.push(" ORDER BY s.slug").paginate(limit, offset);
    Ok((rows.all(db).await?, total))
}

pub async fn insert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
    f: SeriesFields,
    now: DateTime<Utc>,
) -> Result<SeriesModel, DbErr> {
    series::ActiveModel {
        id: Set(Uuid::new_v4()),
        space_id: Set(space_id),
        slug: Set(slug.to_string()),
        name: Set(f.name),
        unit: Set(f.unit),
        description: Set(f.description),
        pinned: Set(f.pinned),
        polarity: Set(f.polarity),
        point_count: Set(0),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(db)
    .await
}

/// Stores the merged fields of `s`.
pub async fn update(
    db: &impl ConnectionTrait,
    s: SeriesModel,
    f: SeriesFields,
    now: DateTime<Utc>,
) -> Result<SeriesModel, DbErr> {
    let mut am: series::ActiveModel = s.into();
    am.name = Set(f.name);
    am.unit = Set(f.unit);
    am.description = Set(f.description);
    am.pinned = Set(f.pinned);
    am.polarity = Set(f.polarity);
    am.updated_at = Set(now);
    am.update(db).await
}

/// Deletes the series (its points and topic links cascade); rows deleted.
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, slug: &str) -> Result<u64, DbErr> {
    Ok(series::Entity::delete_many()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Slug.eq(slug))
        .exec(db)
        .await?
        .rows_affected)
}

/// Replaces the series' topic links.
pub async fn replace_topics(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    topics: &[Uuid],
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (s, id) = (q.bind(space_id), q.bind(series_id));
    q.push(&format!(
        "DELETE FROM series_topics WHERE space_id = {s} AND series_id = {id}"
    ));
    db.execute(q.stmt()).await?;
    if topics.is_empty() {
        return Ok(());
    }
    let mut q = Sql::new("");
    let (s, id, t) = (q.bind(space_id), q.bind(series_id), q.bind(topics.to_vec()));
    q.push(&format!(
        "INSERT INTO series_topics (space_id, series_id, topic_id) \
         SELECT {s}, {id}, t FROM unnest({t}::uuid[]) AS t"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// Topics linked to the series, but `except`.
pub async fn topic_count(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    except: Uuid,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let (s, id, ex) = (q.bind(space_id), q.bind(series_id), q.bind(except));
    q.push(&format!(
        "SELECT count(*) FROM series_topics \
         WHERE space_id = {s} AND series_id = {id} AND topic_id <> {ex}"
    ));
    q.count(db).await
}

/// Links the series to a topic (already linked: nothing).
pub async fn add_topic(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    topic_id: Uuid,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (s, id, t) = (q.bind(space_id), q.bind(series_id), q.bind(topic_id));
    q.push(&format!(
        "INSERT INTO series_topics (space_id, series_id, topic_id) VALUES ({s}, {id}, {t}) \
         ON CONFLICT DO NOTHING"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// Unlinks the series from a topic (not linked: nothing).
pub async fn remove_topic(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series_id: Uuid,
    topic_id: Uuid,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (s, id, t) = (q.bind(space_id), q.bind(series_id), q.bind(topic_id));
    q.push(&format!(
        "DELETE FROM series_topics WHERE space_id = {s} AND series_id = {id} AND topic_id = {t}"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// A topic link: the series' id and slug, the topic's id, slug and title.
#[derive(Debug, FromQueryResult)]
pub struct TopicLink {
    pub series_id: Uuid,
    pub series_slug: String,
    pub topic_id: Uuid,
    pub slug: String,
    pub title: String,
}

/// The topic links of `series` (every series of the space when `None`), by topic slug.
pub async fn topic_links(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    series: Option<Vec<Uuid>>,
) -> anyhow::Result<Vec<TopicLink>> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    q.push(&format!(
        "SELECT st.series_id, s.slug AS series_slug, st.topic_id, t.slug, t.title \
         FROM series_topics st \
         JOIN topics t ON t.space_id = st.space_id AND t.id = st.topic_id \
         JOIN series s ON s.space_id = st.space_id AND s.id = st.series_id \
         WHERE st.space_id = {s}"
    ));
    if let Some(ids) = series {
        let ids = q.bind(ids);
        q.push(&format!(" AND st.series_id = ANY({ids}::uuid[])"));
    }
    q.push(" ORDER BY t.slug, s.slug");
    q.all(db).await
}

/// The series linked to topic `topic`, by slug.
pub async fn of_topic(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic: Uuid,
) -> anyhow::Result<Vec<SeriesModel>> {
    let mut q = Sql::new("");
    let (s, t) = (q.bind(space_id), q.bind(topic));
    q.push(&format!(
        "SELECT s.* FROM series s JOIN series_topics st \
           ON st.space_id = s.space_id AND st.series_id = s.id \
         WHERE s.space_id = {s} AND st.topic_id = {t} ORDER BY s.slug"
    ));
    q.all(db).await
}
