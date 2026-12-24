//! Page and review reads (view, versions) and writes (a version per changed
//! summary / body; tags live on the page, not the version) and page deletes.

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, DatabaseTransaction, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, Current, PageModel, PageUpdate, VersionModel};
use super::{PageView, Target, VersionSummary, VersionView, Write, author, merge_texts};
use crate::domain::kinds::{LinkFrom, LinkTo, PageKind};
use crate::domain::links::{self, Source, Target as LinkTarget};
use crate::domain::paging::{Page, Paged};
use crate::domain::tags::{self, Warning};
use crate::domain::topics::repo::TopicModel;
use crate::domain::{staleness, topics, validate};
use crate::error::AppError;
use crate::patch::Patch;
use crate::space::repo::{tokens, users};
use crate::space::scope::{ActorId, SpaceScope};

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    target: &Target,
) -> Result<Option<PageModel>, AppError> {
    let (kind, slug) = key(target)?;
    Ok(repo::find(db, space_id, topic_id, kind, slug).await?)
}

/// [`find`] with the row locked until the transaction ends.
async fn find_for_update(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    target: &Target,
) -> Result<Option<PageModel>, AppError> {
    let (kind, slug) = key(target)?;
    Ok(repo::find_for_update(txn, space_id, topic_id, kind, slug).await?)
}

fn link_kind(kind: PageKind) -> LinkFrom {
    match kind {
        PageKind::Page => LinkFrom::OverviewPage,
        PageKind::Review => LinkFrom::Review,
    }
}

fn key(target: &Target) -> Result<(PageKind, Option<&str>), AppError> {
    Ok(match target {
        Target::Page(slug) => (PageKind::Page, Some(validate::path_slug(slug)?)),
        Target::Review => (PageKind::Review, None),
    })
}

/// The page of `target`, its row locked. A new one is created under the
/// topic row's lock (`FOR NO KEY UPDATE`): page creates of a topic take
/// turns, so the key and the next position are decided once; a topic deleted
/// meanwhile is a 404, as an unknown one.
async fn lock_page(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    t: &TopicModel,
    target: &Target,
) -> Result<Option<PageModel>, AppError> {
    if let Some(p) = find_for_update(txn, space_id, t.id, target).await? {
        return Ok(Some(p));
    }
    topics::repo::lock_for_pages(txn, space_id, t.id)
        .await?
        .ok_or(AppError::NotFound)?;
    find_for_update(txn, space_id, t.id, target).await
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
    // The deferred foreign key keeps a page's current version while the page
    // exists: a missing one means the page (or its topic) was deleted since it
    // was read.
    let v = repo::version(db, p.space_id, None, p.version_id)
        .await?
        .ok_or(AppError::NotFound)?;
    let target = (p.kind == PageKind::Page).then_some(p.id);
    let (stale, newer_analyses) = staleness::service::of(db, p.space_id, t.id, target).await?;
    let me = Source {
        kind: link_kind(p.kind),
        id: p.id,
    };
    let linked = match (&p.kind, &p.slug) {
        (PageKind::Page, Some(slug)) => {
            LinkTarget::new(LinkTo::OverviewPage, format!("{}/{slug}", t.slug))
        }
        _ => LinkTarget::new(LinkTo::Review, t.slug.clone()),
    };
    let texts = [p.summary.as_str(), &p.body];
    let links = links::service::info(db, p.space_id, &linked, me, &texts).await?;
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
        links,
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
pub(crate) async fn actor(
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

/// Writes a page / review, the fields sent merged over the stored page
/// (omitted: kept); a new version only when the merged summary or body differs
/// from the current version (tags, title and position live on the page, not
/// the version). Concurrent writes of one page
/// take turns on its row (see [`lock_page`]): versions stay sequential. Returns the page's
/// view, whether the page was created and the warnings (dropped tags, links
/// that do not resolve). The
/// view is read before the commit: a topic delete waiting on the topic row would
/// otherwise cascade the page away before it is read.
pub async fn write(
    db: &DatabaseConnection,
    scope: &SpaceScope,
    topic_slug: &str,
    target: Target,
    w: Write,
) -> Result<(PageView, bool, Vec<Warning>), AppError> {
    let space_id = scope.space_id;
    if let Target::Page(slug) = &target {
        validate::slug("slug", slug)?;
    }
    let txn = db.begin().await?;
    let t = topics::service::find(&txn, space_id, topic_slug).await?;
    let existing = lock_page(&txn, space_id, &t, &target).await?;
    let saved = save(&txn, scope, &t, target, existing, w).await?;
    txn.commit().await?;
    Ok(saved)
}

/// Writes version `id`'s summary and body as the page's current text, through
/// the write of [`write`] (a new version by the caller; none when it is the
/// current text; title, position and tags kept). An unknown page or version is
/// a 404.
pub async fn restore(
    db: &DatabaseConnection,
    scope: &SpaceScope,
    topic_slug: &str,
    target: Target,
    id: Uuid,
) -> Result<(PageView, Vec<Warning>), AppError> {
    let space_id = scope.space_id;
    let txn = db.begin().await?;
    let t = topics::service::find(&txn, space_id, topic_slug).await?;
    let p = find_for_update(&txn, space_id, t.id, &target)
        .await?
        .ok_or(AppError::NotFound)?;
    let v = repo::version(&txn, space_id, Some(p.id), id)
        .await?
        .ok_or(AppError::NotFound)?;
    let w = Write {
        summary: Patch::Value(v.summary),
        body: Patch::Value(v.body),
        ..Write::default()
    };
    let (item, _, warnings) = save(&txn, scope, &t, target, Some(p), w).await?;
    txn.commit().await?;
    Ok((item, warnings))
}

/// The write of a page whose row the caller locked (or, `None`, the topic row
/// for a create): see [`write`].
async fn save(
    txn: &DatabaseTransaction,
    scope: &SpaceScope,
    t: &TopicModel,
    target: Target,
    existing: Option<PageModel>,
    w: Write,
) -> Result<(PageView, bool, Vec<Warning>), AppError> {
    let space_id = scope.space_id;
    let (kind, slug) = match target {
        Target::Page(s) => (PageKind::Page, Some(s)),
        Target::Review => (PageKind::Review, None),
    };
    let cur = existing.as_ref();
    let (title, summary, body) = merge_texts(&w, kind, cur)?;
    let current_tags = cur.map(|p| p.tags.as_slice());
    let (tags, warnings) = tags::service::merge(txn, space_id, &w.tags, current_tags).await?;
    let position = match (w.position, cur) {
        (Patch::Value(p), _) => p,
        (Patch::Missing, Some(p)) => p.position,
        // Last: after the topic's other pages.
        (Patch::Missing, None) | (Patch::Null, _) => {
            repo::max_position(txn, space_id, t.id, cur.map(|p| p.id))
                .await?
                .map_or(0, |m| m.saturating_add(1))
        }
    };
    let now = Utc::now();
    let unchanged = cur.is_some_and(|p| p.summary == summary && p.body == body);
    let version_id = if unchanged {
        None
    } else {
        Some(Uuid::new_v4())
    };
    let created = existing.is_none();
    let page_id = cur.map_or_else(Uuid::new_v4, |p| p.id);
    let saved = match existing {
        Some(p) => {
            let update = PageUpdate {
                title,
                position,
                tags,
                current: version_id.map(|v| Current {
                    summary: summary.clone(),
                    body: body.clone(),
                    version_id: v,
                    version_at: now,
                }),
                now,
            };
            repo::update(txn, p, update).await?
        }
        None => {
            let p = PageModel {
                id: page_id,
                space_id,
                topic_id: t.id,
                kind,
                slug,
                title,
                position,
                summary: summary.clone(),
                body: body.clone(),
                version_id: version_id.unwrap_or_else(Uuid::new_v4),
                version_at: now,
                tags,
                created_at: now,
                updated_at: now,
            };
            repo::insert(txn, p).await?
        }
    };
    if let Some(v) = version_id {
        let (user_id, token_id, label) = actor(txn, scope).await?;
        let version = VersionModel {
            id: v,
            space_id,
            page_id,
            summary,
            body,
            author_user_id: user_id,
            author_token_id: token_id,
            author_label: label,
            created_at: now,
        };
        repo::insert_version(txn, version).await?;
    }
    let from = Source {
        kind: link_kind(kind),
        id: page_id,
    };
    let texts = [("summary", saved.summary.as_str()), ("body", &saved.body)];
    let mut warnings = warnings;
    let changed = !unchanged;
    warnings.extend(links::service::replace(txn, space_id, from, &texts, changed).await?);
    let item = view(txn, t, saved).await?;
    Ok((item, created, warnings))
}

/// Deletes an overview page with its versions; a concurrent write of it holds
/// the row (the delete waits) or finds it gone (and creates it anew).
pub async fn delete(
    db: &DatabaseConnection,
    space_id: Uuid,
    topic_slug: &str,
    slug: &str,
) -> Result<(), AppError> {
    let (_, p) = get(db, space_id, topic_slug, &Target::Page(slug.to_string())).await?;
    repo::delete(db, p.id).await?;
    Ok(())
}
