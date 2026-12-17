//! Feed reads and writes: list, upsert by URL, delete.

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, FeedModel, FeedUpdate};
use super::{FeedInput, INTERVAL_DEFAULT, MAX_FEEDS, TITLE_MAX, feed_url, interval};
use crate::domain::kinds::FeedArticles;
use crate::domain::repo::{Lock, lock};
use crate::domain::validate;
use crate::error::AppError;

pub async fn list(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Vec<FeedModel>, AppError> {
    Ok(repo::list(db, space_id).await?)
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<FeedModel, AppError> {
    repo::find(db, space_id, id)
        .await?
        .ok_or(AppError::NotFound)
}

/// Creates the feed of `input.url` or changes the fields sent; `true` when
/// created. A new feed, a changed interval or re-enabling makes it due now
/// (a poll in progress keeps its lease). At most [`MAX_FEEDS`] per space
/// (`422 too_many_feeds`), counted under the space's `feeds` lock.
/// `allow_private`: `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` (the egress rule).
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    input: FeedInput,
    allow_private: bool,
) -> Result<(FeedModel, bool), AppError> {
    let url = feed_url(&input.url, allow_private)?;
    let title = input
        .title
        .as_deref()
        .map(|t| validate::optional("title", Some(t), TITLE_MAX))
        .transpose()?;
    let poll_interval_minutes = interval(input.poll_interval_minutes)?;
    let now = Utc::now();
    let txn = db.begin().await?;
    lock(&txn, space_id, Lock::Feeds).await?;
    let saved = match repo::by_url(&txn, space_id, &url).await? {
        Some(f) => {
            let rescheduled = poll_interval_minutes.is_some_and(|i| i != f.poll_interval_minutes)
                || (input.enabled == Some(true) && !f.enabled);
            let update = FeedUpdate {
                title,
                poll_interval_minutes,
                enabled: input.enabled,
                articles: input.articles,
                next_poll_at: rescheduled.then_some(now),
                now,
            };
            (repo::update(&txn, f, update).await?, false)
        }
        None => {
            if repo::count(&txn, space_id).await? >= MAX_FEEDS {
                return Err(AppError::Unprocessable("too_many_feeds"));
            }
            let f = FeedModel {
                id: Uuid::new_v4(),
                space_id,
                url,
                title: title.unwrap_or_default(),
                poll_interval_minutes: poll_interval_minutes.unwrap_or(INTERVAL_DEFAULT),
                enabled: input.enabled.unwrap_or(true),
                articles: input.articles.unwrap_or(FeedArticles::Auto),
                etag: None,
                last_modified: None,
                last_polled_at: None,
                next_poll_at: now,
                poll_lease_until: None,
                last_error: None,
                last_error_at: None,
                consecutive_failures: 0,
                created_at: now,
                updated_at: now,
            };
            (repo::insert(&txn, f).await?, true)
        }
    };
    txn.commit().await?;
    Ok(saved)
}

/// Deletes the feed; its news stay (without a feed).
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    if repo::delete(db, space_id, id).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}
