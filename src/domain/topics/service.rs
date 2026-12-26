//! Topic reads and writes: the tree rules, upsert by slug, delete without
//! subtopics, and the detail view with overview pages, review and staleness.

use std::collections::HashMap;

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, TopicModel, TopicUpdate};
use super::tree::Tree;
use super::{MAX_TOPICS, PageSummary, ReviewState, Topic, TopicDetail, TopicInput, views};
use crate::domain::kinds::{LinkTo, PageKind};
use crate::domain::links::{self, Target};
use crate::domain::tags::{self, Warning};
use crate::domain::{pages, series, staleness, validate};
use crate::error::AppError;
use crate::patch::Patch;
use crate::space;

/// Every topic of the space, ordered by position, then title.
pub async fn all(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<TopicModel>, AppError> {
    Ok(repo::all(db, space_id).await?)
}

/// The topic of a path slug, or 404.
pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<TopicModel, AppError> {
    let slug = validate::path_slug(slug)?;
    repo::by_slug(db, space_id, slug)
        .await?
        .ok_or(AppError::NotFound)
}

/// The topics named by `slugs` (deduplicated, in order); any unknown → 422
/// `unknown` on `field`.
pub async fn by_slugs(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    field: &str,
    slugs: &[String],
) -> Result<Vec<TopicModel>, AppError> {
    named(repo::by_slugs(db, space_id, slugs).await?, field, slugs)
}

/// [`by_slugs`] for a write linking them: their rows stay locked `FOR KEY
/// SHARE` until it ends (see `repo::by_slugs_key_share`), so a concurrent
/// topic delete either waits for it or makes it a 422 `unknown`.
pub async fn for_link(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    field: &str,
    slugs: &[String],
) -> Result<Vec<TopicModel>, AppError> {
    let found = repo::by_slugs_key_share(txn, space_id, slugs).await?;
    named(found, field, slugs)
}

fn named(
    found: Vec<TopicModel>,
    field: &str,
    slugs: &[String],
) -> Result<Vec<TopicModel>, AppError> {
    let mut out: Vec<TopicModel> = Vec::new();
    for s in slugs {
        let t = found
            .iter()
            .find(|t| &t.slug == s)
            .ok_or_else(|| AppError::field(field, "unknown"))?;
        if !out.iter().any(|o| o.id == t.id) {
            out.push(t.clone());
        }
    }
    Ok(out)
}

/// Every topic of the space as views (the flat tree).
pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<Topic>, AppError> {
    let all = all(db, space_id).await?;
    let tags = tags::service::lookup(db, space_id).await?;
    let series = series::service::by_topic(db, space_id).await?;
    Ok(views(&all, &all, &tags, &series))
}

/// The view of one topic.
pub async fn view(db: &impl ConnectionTrait, t: &TopicModel) -> Result<Topic, AppError> {
    let all = all(db, t.space_id).await?;
    let tags = tags::service::lookup_of(db, t.space_id, &t.tags).await?;
    let series = series::service::by_topic(db, t.space_id).await?;
    let topic = views(std::slice::from_ref(t), &all, &tags, &series)
        .pop()
        .ok_or_else(|| anyhow::anyhow!("topic view"))?;
    Ok(topic)
}

/// Creates the topic `slug` or changes the fields sent (merged over the
/// stored row); `true` when it was created, and the warnings for the dropped
/// tags. Under the space row's lock: the tree rules (no cycle, a parent that
/// exists) span rows, and the count of [`MAX_TOPICS`] per space (`422
/// too_many_topics`) is exact.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    slug: &str,
    input: TopicInput,
) -> Result<(TopicModel, bool, Vec<Warning>), AppError> {
    let slug = validate::slug("slug", slug)?;
    let txn = db.begin().await?;
    space::service::lock(&txn, space_id).await?;
    let topics = all(&txn, space_id).await?;
    let existing = topics.iter().find(|t| t.slug == slug).cloned();
    if existing.is_none() && topics.len() >= MAX_TOPICS {
        return Err(AppError::Unprocessable("too_many_topics"));
    }
    let cur = existing.as_ref();
    let title = input
        .title
        .required("title", cur.map(|t| t.title.clone()))?;
    let title = crate::extract::text("title", &title, validate::TITLE_MAX)?;
    let description = input
        .description
        .or_empty(cur.map(|t| t.description.clone()));
    let description =
        validate::optional("description", Some(&description), validate::DESCRIPTION_MAX)?;
    let parent_id = match input.parent {
        Patch::Missing => cur.and_then(|t| t.parent_id),
        Patch::Null => None,
        Patch::Value(p) if p == slug => return Err(AppError::Conflict("topic_cycle")),
        Patch::Value(p) => {
            let parent = topics
                .iter()
                .find(|t| t.slug == p)
                .ok_or_else(|| AppError::field("parent", "unknown"))?;
            let tree = Tree::new(topics.iter().map(|t| (t.id, t.parent_id)));
            tree.check_parent(cur.map(|e| e.id), parent.id)?;
            Some(parent.id)
        }
    };
    let position = input.position.or_empty(cur.map(|t| t.position));
    let current_tags = cur.map(|t| t.tags.as_slice());
    let (tags, warnings) = tags::service::merge(&txn, space_id, &input.tags, current_tags).await?;
    let now = Utc::now();
    let created = existing.is_none();
    let saved = match existing {
        Some(e) => {
            let update = TopicUpdate {
                parent_id,
                title,
                description,
                position,
                tags,
                now,
            };
            repo::update(&txn, e, update).await?
        }
        None => {
            let t = TopicModel {
                id: Uuid::new_v4(),
                space_id,
                parent_id,
                slug,
                title,
                description,
                position,
                tags,
                created_at: now,
                updated_at: now,
            };
            repo::insert(&txn, t).await?
        }
    };
    txn.commit().await?;
    Ok((saved, created, warnings))
}

/// Deletes a topic without subtopics (409 `topic_has_children` otherwise),
/// under the space row's lock (a subtopic created meanwhile cannot slip in).
/// Waits for the writes linking it (`for_link`); its links cascade.
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, slug: &str) -> Result<(), AppError> {
    let txn = db.begin().await?;
    space::service::lock(&txn, space_id).await?;
    let t = find(&txn, space_id, slug).await?;
    if repo::has_children(&txn, space_id, t.id).await? {
        return Err(AppError::Conflict("topic_has_children"));
    }
    repo::delete(&txn, t.id).await?;
    txn.commit().await?;
    Ok(())
}

/// The topic with its subtopics, overview page summaries and review, with
/// staleness, and the records linking to the topic itself.
pub async fn detail(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slug: &str,
) -> Result<TopicDetail, AppError> {
    let t = find(db, space_id, slug).await?;
    let all = all(db, space_id).await?;
    let tags = tags::service::lookup(db, space_id).await?;
    let rows = staleness::service::rows(db, space_id, Some(t.id)).await?;
    let newer = |id: Option<Uuid>, kind: PageKind| {
        rows.iter()
            .find(|r| r.kind == kind && (kind == PageKind::Review || r.page_id == id))
            .map_or(0, |r| r.newer_analyses)
    };
    let stored = pages::repo::of_topic(db, space_id, t.id).await?;
    let mut pages = Vec::new();
    let mut review = None;
    for p in stored {
        let n = newer(Some(p.id), p.kind);
        match (p.kind, p.slug, p.title) {
            (PageKind::Page, Some(slug), Some(title)) => pages.push(PageSummary {
                slug,
                title,
                summary: p.summary,
                position: p.position,
                tags: tags.refs(&p.tags),
                updated_at: p.version_at,
                stale: staleness::is_stale(n),
                newer_analyses: n,
            }),
            _ => review = Some((p.summary, p.version_at, tags.refs(&p.tags))),
        }
    }
    let n = newer(None, PageKind::Review);
    let (summary, updated_at, review_tags) = match review {
        Some((s, at, t)) => (Some(s), Some(at), t),
        None => (None, None, Vec::new()),
    };
    let review = ReviewState {
        exists: summary.is_some(),
        summary,
        tags: review_tags,
        updated_at,
        stale: staleness::is_stale(n),
        newer_analyses: n,
    };
    let children = all
        .iter()
        .filter(|c| c.parent_id == Some(t.id))
        .map(|c| c.slug.clone())
        .collect();
    let linked = series::service::of_topic(db, space_id, t.id).await?;
    let by_topic = HashMap::from([(t.id, linked.iter().map(|s| s.slug.clone()).collect())]);
    let topic = views(std::slice::from_ref(&t), &all, &tags, &by_topic)
        .pop()
        .ok_or_else(|| anyhow::anyhow!("topic view"))?;
    let target = Target::new(LinkTo::Topic, t.slug.clone());
    let (backlinks, backlinks_total) =
        links::service::backlinks(db, space_id, &target, None).await?;
    let cross_links =
        crate::sharing::read::text::cross_links(db, space_id, &[&t.description]).await?;
    Ok(TopicDetail {
        topic,
        children,
        pages,
        review,
        series: linked,
        backlinks,
        backlinks_total,
        cross_links,
    })
}
