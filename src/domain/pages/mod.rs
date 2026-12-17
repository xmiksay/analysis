//! Overview pages (per topic, unique slug per topic) and the topic's review,
//! both versioned in one pair of tables: `pages` holds the current text, each
//! write with a changed summary or body adds a `page_versions` row (an
//! unchanged one only updates the title / position).

pub mod routes;

use chrono::{DateTime, Utc};
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set, TransactionTrait,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::kinds::PageKind;
use crate::domain::sql::{self, Page, Paged};
use crate::domain::{staleness, topics, validate};
use crate::entity::{api_token, page, page_version, topic, user};
use crate::error::AppError;
use crate::space::scope::{ActorId, SpaceScope};

/// Which page of a topic.
#[derive(Clone, Debug)]
pub enum Target {
    /// An overview page by slug.
    Page(String),
    Review,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct PageInput {
    pub title: String,
    #[serde(default)]
    pub summary: Option<String>,
    /// Markdown, ≤ 200 KiB.
    pub body: String,
    /// Order among the topic's pages; omitted: kept (a new page goes last:
    /// the highest position + 1, 0 for the first).
    #[serde(default)]
    pub position: Option<i32>,
}

#[derive(Debug, Deserialize, ToSchema)]
pub struct ReviewInput {
    #[serde(default)]
    pub summary: Option<String>,
    /// Markdown, ≤ 200 KiB.
    pub body: String,
}

/// Who wrote a version: a user or an API token, with its label at the time.
#[derive(Debug, Serialize, ToSchema)]
pub struct Author {
    pub user_id: Option<Uuid>,
    pub token_id: Option<Uuid>,
    pub label: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct PageView {
    pub topic: String,
    pub kind: PageKind,
    /// `null` for the review.
    pub slug: Option<String>,
    pub title: Option<String>,
    pub position: i32,
    pub summary: String,
    pub body: String,
    pub version_id: Uuid,
    pub version_at: DateTime<Utc>,
    pub author: Author,
    pub stale: bool,
    pub newer_analyses: i64,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionSummary {
    pub id: Uuid,
    pub summary: String,
    pub created_at: DateTime<Utc>,
    pub author: Author,
    pub current: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct VersionView {
    pub id: Uuid,
    pub summary: String,
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub author: Author,
    pub current: bool,
}

fn author(v: &page_version::Model) -> Author {
    Author {
        user_id: v.author_user_id,
        token_id: v.author_token_id,
        label: v.author_label.clone(),
    }
}

/// `(user_id, token_id, label)` of the caller.
async fn actor(
    db: &impl ConnectionTrait,
    scope: &SpaceScope,
) -> Result<(Option<Uuid>, Option<Uuid>, String), AppError> {
    Ok(match scope.actor {
        ActorId::User(id) => {
            let u = user::Entity::find_by_id(id).one(db).await?;
            let label = u.and_then(|u| u.name.or(u.email));
            (Some(id), None, label.unwrap_or_else(|| "user".into()))
        }
        ActorId::Token(id) => {
            let t = api_token::Entity::find_by_id(id).one(db).await?;
            let label = t.map_or_else(|| "API token".into(), |t| format!("API token {}", t.name));
            (None, Some(id), label)
        }
    })
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_id: Uuid,
    target: &Target,
) -> Result<Option<page::Model>, AppError> {
    let q = page::Entity::find()
        .filter(page::Column::SpaceId.eq(space_id))
        .filter(page::Column::TopicId.eq(topic_id));
    let q = match target {
        Target::Page(slug) => q
            .filter(page::Column::Kind.eq(PageKind::Page))
            .filter(page::Column::Slug.eq(validate::path_slug(slug)?)),
        Target::Review => q.filter(page::Column::Kind.eq(PageKind::Review)),
    };
    Ok(q.one(db).await?)
}

/// The topic and its page, or 404.
pub async fn get(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    topic_slug: &str,
    target: &Target,
) -> Result<(topic::Model, page::Model), AppError> {
    let t = topics::find(db, space_id, topic_slug).await?;
    let p = find(db, space_id, t.id, target)
        .await?
        .ok_or(AppError::NotFound)?;
    Ok((t, p))
}

pub struct Write {
    pub title: Option<String>,
    pub position: Option<i32>,
    pub summary: String,
    pub body: String,
}

impl Write {
    pub fn page(input: PageInput) -> Result<Self, AppError> {
        Ok(Self {
            title: Some(crate::extract::text(
                "title",
                &input.title,
                validate::TITLE_MAX,
            )?),
            position: input.position,
            summary: validate::optional(
                "summary",
                input.summary.as_deref(),
                validate::SUMMARY_MAX,
            )?,
            body: validate::body("body", &input.body)?,
        })
    }

    pub fn review(input: ReviewInput) -> Result<Self, AppError> {
        Ok(Self {
            title: None,
            position: None,
            summary: validate::optional(
                "summary",
                input.summary.as_deref(),
                validate::SUMMARY_MAX,
            )?,
            body: validate::body("body", &input.body)?,
        })
    }
}

/// Writes a page / review; a new version only when summary or body changed.
/// Returns the topic, the page and whether the page was created.
pub async fn write(
    db: &DatabaseConnection,
    scope: &SpaceScope,
    topic_slug: &str,
    target: Target,
    w: Write,
) -> Result<(topic::Model, page::Model, bool), AppError> {
    let space_id = scope.space_id;
    if let Target::Page(slug) = &target {
        validate::slug("slug", slug)?;
    }
    let txn = db.begin().await?;
    sql::lock_shared(&txn, space_id, "topics").await?;
    sql::lock(&txn, space_id, "pages").await?;
    let t = topics::find(&txn, space_id, topic_slug).await?;
    let existing = find(&txn, space_id, t.id, &target).await?;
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
            let mut am: page::ActiveModel = p.into();
            if w.title.is_some() {
                am.title = Set(w.title);
            }
            if let Some(pos) = w.position {
                am.position = Set(pos);
            }
            if let Some(v) = version_id {
                am.summary = Set(w.summary.clone());
                am.body = Set(w.body.clone());
                am.version_id = Set(v);
                am.version_at = Set(now);
            }
            am.updated_at = Set(now);
            am.update(&txn).await?
        }
        None => {
            let position = match w.position {
                Some(p) => p,
                None => page::Entity::find()
                    .select_only()
                    .column_as(page::Column::Position.max(), "max")
                    .filter(page::Column::SpaceId.eq(space_id))
                    .filter(page::Column::TopicId.eq(t.id))
                    .filter(page::Column::Kind.eq(PageKind::Page))
                    .into_tuple::<Option<i32>>()
                    .one(&txn)
                    .await?
                    .flatten()
                    .map_or(0, |m| m.saturating_add(1)),
            };
            let (kind, slug) = match &target {
                Target::Page(s) => (PageKind::Page, Some(s.clone())),
                Target::Review => (PageKind::Review, None),
            };
            page::ActiveModel {
                id: Set(page_id),
                space_id: Set(space_id),
                topic_id: Set(t.id),
                kind: Set(kind),
                slug: Set(slug),
                title: Set(w.title),
                position: Set(position),
                summary: Set(w.summary.clone()),
                body: Set(w.body.clone()),
                version_id: Set(version_id.unwrap_or_else(Uuid::new_v4)),
                version_at: Set(now),
                created_at: Set(now),
                updated_at: Set(now),
            }
            .insert(&txn)
            .await?
        }
    };
    if let Some(v) = version_id {
        let (user_id, token_id, label) = actor(&txn, scope).await?;
        page_version::ActiveModel {
            id: Set(v),
            space_id: Set(space_id),
            page_id: Set(page_id),
            summary: Set(w.summary),
            body: Set(w.body),
            author_user_id: Set(user_id),
            author_token_id: Set(token_id),
            author_label: Set(label),
            created_at: Set(now),
        }
        .insert(&txn)
        .await?;
    }
    txn.commit().await?;
    Ok((t, saved, created))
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
    sql::lock(&txn, space_id, "pages").await?;
    let (_, p) = get(&txn, space_id, topic_slug, &Target::Page(slug.to_string())).await?;
    page::Entity::delete_by_id(p.id).exec(&txn).await?;
    txn.commit().await?;
    Ok(())
}

pub async fn view(
    db: &impl ConnectionTrait,
    t: &topic::Model,
    p: page::Model,
) -> Result<PageView, AppError> {
    let v = page_version::Entity::find_by_id(p.version_id)
        .filter(page_version::Column::SpaceId.eq(p.space_id))
        .one(db)
        .await?
        .ok_or_else(|| anyhow::anyhow!("page {} without its current version", p.id))?;
    let target = (p.kind == PageKind::Page).then_some(p.id);
    let (stale, newer_analyses) = staleness::of(db, p.space_id, t.id, target).await?;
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
        stale,
        newer_analyses,
        created_at: p.created_at,
    })
}

/// The page's versions, newest first, without bodies.
pub async fn versions(
    db: &impl ConnectionTrait,
    p: &page::Model,
    page: Page,
) -> Result<Paged<VersionSummary>, AppError> {
    let base = page_version::Entity::find()
        .filter(page_version::Column::SpaceId.eq(p.space_id))
        .filter(page_version::Column::PageId.eq(p.id));
    let total = base.clone().count(db).await?;
    let items = base
        .order_by_desc(page_version::Column::CreatedAt)
        .order_by_desc(page_version::Column::Id)
        .limit(page.limit)
        .offset(page.offset)
        .all(db)
        .await?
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
    p: &page::Model,
    id: Uuid,
) -> Result<VersionView, AppError> {
    let v = page_version::Entity::find_by_id(id)
        .filter(page_version::Column::SpaceId.eq(p.space_id))
        .filter(page_version::Column::PageId.eq(p.id))
        .one(db)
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
