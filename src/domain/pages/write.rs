//! Writing pages and reviews (a version per changed summary / body) and
//! deleting pages.

use chrono::Utc;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter,
    QuerySelect, Set, TransactionTrait,
};
use uuid::Uuid;

use super::{PageInput, ReviewInput, Target, find, get};
use crate::domain::kinds::PageKind;
use crate::domain::tags::{self, Warning};
use crate::domain::{sql, topics, validate};
use crate::entity::{api_token, page, page_version, topic, user};
use crate::error::AppError;
use crate::space::scope::{ActorId, SpaceScope};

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

/// A validated page / review write.
pub struct Write {
    pub title: Option<String>,
    pub position: Option<i32>,
    pub summary: String,
    pub body: String,
    /// Raw tag slugs; `None`: kept.
    pub tags: Option<Vec<String>>,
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
            tags: input.tags,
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
            tags: input.tags,
        })
    }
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
) -> Result<(topic::Model, page::Model, bool, Vec<Warning>), AppError> {
    let space_id = scope.space_id;
    if let Target::Page(slug) = &target {
        validate::slug("slug", slug)?;
    }
    let txn = db.begin().await?;
    sql::lock_shared(&txn, space_id, "topics").await?;
    sql::lock(&txn, space_id, "pages").await?;
    let t = topics::find(&txn, space_id, topic_slug).await?;
    let existing = find(&txn, space_id, t.id, &target).await?;
    let (tags, warnings) = tags::keep_some(&txn, space_id, w.tags.as_deref()).await?;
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
            if let Some(t) = tags {
                am.tags = Set(t);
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
                tags: Set(tags.unwrap_or_default()),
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
    sql::lock(&txn, space_id, "pages").await?;
    let (_, p) = get(&txn, space_id, topic_slug, &Target::Page(slug.to_string())).await?;
    page::Entity::delete_by_id(p.id).exec(&txn).await?;
    txn.commit().await?;
    Ok(())
}
