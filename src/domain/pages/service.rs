//! Page and review reads (view, versions) and writes (a version per changed
//! summary / body; tags live on the page, not the version) and page deletes.

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, Current, PageModel, PageUpdate, VersionModel};
use super::{PageView, Target, VersionSummary, VersionView, Write, author};
use crate::domain::kinds::PageKind;
use crate::domain::paging::{Page, Paged};
use crate::domain::repo::{Lock, lock, lock_shared};
use crate::domain::tags::{self, Warning};
use crate::domain::topics::repo::TopicModel;
use crate::domain::{staleness, topics, validate};
use crate::error::AppError;
use crate::space::repo::{tokens, users};
use crate::space::scope::{ActorId, SpaceScope};

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    target: &Target,
) -> Result<Option<PageModel>, AppError> {
    let found = match target {
        Target::Page(slug) => {
            let slug = validate::path_slug(slug)?;
            repo::find(db, space_id, topic_id, PageKind::Page, Some(slug)).await?
        }
        Target::Review => repo::find(db, space_id, topic_id, PageKind::Review, None).await?,
    };
    Ok(found)
}

/// The topic and its page, or 404.
pub async fn get(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_slug: &str,
    target: &Target,
) -> Result<(TopicModel, PageModel), AppError> {
    let t = topics::service::find(db, space_id, topic_slug).await?;
    let p = find(db, space_id, t.id, target)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok((t, p))
}

pub async fn view(
    db: &impl ConnectionTrait,
    t: &TopicModel,
    p: PageModel,
) -> Result<PageView, AppError> {
    let v = repo::version(db, p.space_id, None, p.version_id)
        .await?
        .ok_or_else(|| anyhow::anyhow!("page {} without its current version", p.id))?;
    let target = (p.kind == PageKind::Page).then_some(p.id);
    let (stale, newer_analyses) = staleness::service::of(db, p.space_id, t.id, target).await?;
    Ok(PageView {
        topic: t.slug.clone(),
        kind: p.kind,
        slug: p.slug,
        title: p.title,
        position: p.position,
        summary: p.summary,
        body: p.body,
        version_id: p.version_id,
        version_at: p.version_at,
        author: author(&v),
        tags: tags::service::refs(db, p.space_id, &p.tags).await?,
        stale,
        newer_analyses,
        created_at: p.created_at,
    })
}

/// The page's versions, newest first, without bodies.
pub async fn versions(
    db: &impl ConnectionTrait,
    p: &PageModel,
    page: Page,
) -> Result<Paged<VersionSummary>, AppError> {
    let (rows, total) = repo::versions(db, p.space_id, p.id, page.limit, page.offset).await?;
    let items = rows
        .into_iter()
        .map(|v| VersionSummary {
            id: v.id,
            summary: v.summary.clone(),
            created_at: v.created_at,
            author: author(&v),
            current: v.id == p.version_id,
        })
        .collect();
    Ok(Paged { items, total })
}

pub async fn version(
    db: &impl ConnectionTrait,
    p: &PageModel,
    id: Uuid,
) -> Result<VersionView, AppError> {
    let v = repo::version(db, p.space_id, Some(p.id), id)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok(VersionView {
        id: v.id,
        author: author(&v),
        current: v.id == p.version_id,
        summary: v.summary,
        body: v.body,
        created_at: v.created_at,
    })
}

/// `(user_id, token_id, label)` of the caller.
async fn actor(
    db: &impl ConnectionTrait,
    scope: &SpaceScope,
) -> Result<(Option<Uuid>, Option<Uuid>, String), AppError> {
    Ok(match scope.actor {
        ActorId::User(id) => {
            let u = users::by_id(db, id).await?;
            let label = u.and_then(|u| u.name.or(u.email));
            (Some(id), None, label.unwrap_or_else(|| "user".into()))
        }
        ActorId::Token(id) => {
            let t = tokens::by_id(db, id).await?;
            let label = t.map_or_else(|| "API token".into(), |t| format!("API token {}", t.name));
            (None, Some(id), label)
        }
    })
}

/// Writes a page / review; a new version only when summary or body changed
/// (tags live on the page, not the version). Returns the topic, the page,
/// whether the page was created and the warnings for the dropped tags.
pub async fn write(
    db: &DatabaseConnection,
    scope: &SpaceScope,
    topic_slug: &str,
    target: Target,
    w: Write,
) -> Result<(TopicModel, PageModel, bool, Vec<Warning>), AppError> {
    let space_id = scope.space_id;
    if let Target::Page(slug) = &target {
        validate::slug("slug", slug)?;
    }
    let txn = db.begin().await?;
    lock_shared(&txn, space_id, Lock::Topics).await?;
    lock(&txn, space_id, Lock::Pages).await?;
    let t = topics::service::find(&txn, space_id, topic_slug).await?;
    let existing = find(&txn, space_id, t.id, &target).await?;
    let (tags, warnings) = tags::service::keep_some(&txn, space_id, w.tags.as_deref()).await?;
    let now = Utc::now();
    let unchanged = existing
        .as_ref()
        .is_some_and(|p| p.summary == w.summary && p.body == w.body);
    let version_id = if unchanged {
        None
    } else {
        Some(Uuid::new_v4())
    };
    let created = existing.is_none();
    let page_id = existing.as_ref().map_or_else(Uuid::new_v4, |p| p.id);
    let saved = match existing {
        Some(p) => {
            let update = PageUpdate {
                title: w.title,
                position: w.position,
                tags,
                current: version_id.map(|v| Current {
                    summary: w.summary.clone(),
                    body: w.body.clone(),
                    version_id: v,
                    version_at: now,
                }),
                now,
            };
            repo::update(&txn, p, update).await?
        }
        None => {
            let position = match w.position {
                Some(p) => p,
                None => repo::max_position(&txn, space_id, t.id)
                    .await?
                    .map_or(0, |m| m.saturating_add(1)),
            };
            let (kind, slug) = match &target {
                Target::Page(s) => (PageKind::Page, Some(s.clone())),
                Target::Review => (PageKind::Review, None),
            };
            let p = PageModel {
                id: page_id,
                space_id,
                topic_id: t.id,
                kind,
                slug,
                title: w.title,
                position,
                summary: w.summary.clone(),
                body: w.body.clone(),
                version_id: version_id.unwrap_or_else(Uuid::new_v4),
                version_at: now,
                tags: tags.unwrap_or_default(),
                created_at: now,
                updated_at: now,
            };
            repo::insert(&txn, p).await?
        }
    };
    if let Some(v) = version_id {
        let (user_id, token_id, label) = actor(&txn, scope).await?;
        let version = VersionModel {
            id: v,
            space_id,
            page_id,
            summary: w.summary,
            body: w.body,
            author_user_id: user_id,
            author_token_id: token_id,
            author_label: label,
            created_at: now,
        };
        repo::insert_version(&txn, version).await?;
    }
    txn.commit().await?;
    Ok((t, saved, created, warnings))
}

/// Deletes an overview page with its versions, under the `pages` lock (a
/// concurrent write of it cannot add a version to a deleted page).
pub async fn delete(
    db: &DatabaseConnection,
    space_id: Uuid,
    topic_slug: &str,
    slug: &str,
) -> Result<(), AppError> {
    let txn = db.begin().await?;
    lock(&txn, space_id, Lock::Pages).await?;
    let (_, p) = get(&txn, space_id, topic_slug, &Target::Page(slug.to_string())).await?;
    repo::delete(&txn, p.id).await?;
    txn.commit().await?;
    Ok(())
}
