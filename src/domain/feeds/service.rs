//! Feed reads and writes: list, upsert by URL, delete.

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, FeedModel, FeedUpdate};
use super::{FeedInput, INTERVAL_DEFAULT, MAX_FEEDS, TITLE_MAX, feed_url, interval};
use crate::domain::kinds::FeedArticles;
use crate::domain::{news, validate};
use crate::error::AppError;
use crate::space;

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
/// (a poll in progress keeps its lease). An existing feed is changed under
/// its row lock; a new one is created under the space row's lock, which
/// makes the count of [`MAX_FEEDS`] per space (`422 too_many_feeds`) exact.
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
    let mut existing = repo::by_url_for_update(&txn, space_id, &url).await?;
    if existing.is_none() {
        space::service::lock(&txn, space_id).await?;
        existing = repo::by_url_for_update(&txn, space_id, &url).await?;
    }
    let saved = match existing {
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

/// Deletes the feed; its news stay (without a feed). The FK's `SET NULL`
/// would update the news in scan order, against writers that lock them in id
/// order (an analysis, a domain-wide refetch): so first the feed row (no new
/// item of it meanwhile), then its news in id order, then the delete.
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    let txn = db.begin().await?;
    if !repo::lock_for_delete(&txn, space_id, id).await? {
        return Err(AppError::NotFound);
    }
    news::repo::lock_of_feed(&txn, space_id, id).await?;
    repo::delete(&txn, space_id, id).await?;
    txn.commit().await?;
    Ok(())
}
