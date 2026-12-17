//! Feed reads and writes: list, upsert by URL, delete.

use chrono::Utc;
use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::repo::{self, FeedModel, FeedUpdate};
use super::{FeedInput, INTERVAL_DEFAULT, TITLE_MAX, feed_url, interval};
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
/// created. A new feed, a changed interval or re-enabling makes it due now.
/// `allow_private`: `ANALYSIS__ALLOW_PRIVATE_ENDPOINTS` (the egress rule).
pub async fn upsert(
    db: &impl ConnectionTrait,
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
    // A concurrent insert of the same URL loses on the unique key: 409 conflict.
    match repo::by_url(db, space_id, &url).await? {
        Some(f) => {
            let rescheduled = poll_interval_minutes.is_some_and(|i| i != f.poll_interval_minutes)
                || (input.enabled == Some(true) && !f.enabled);
            let update = FeedUpdate {
                title,
                poll_interval_minutes,
                enabled: input.enabled,
                next_poll_at: rescheduled.then_some(now),
                now,
            };
            Ok((repo::update(db, f, update).await?, false))
        }
        None => {
            let f = FeedModel {
                id: Uuid::new_v4(),
                space_id,
                url,
                title: title.unwrap_or_default(),
                poll_interval_minutes: poll_interval_minutes.unwrap_or(INTERVAL_DEFAULT),
                enabled: input.enabled.unwrap_or(true),
                etag: None,
                last_modified: None,
                last_polled_at: None,
                next_poll_at: now,
                last_error: None,
                last_error_at: None,
                consecutive_failures: 0,
                created_at: now,
                updated_at: now,
            };
            Ok((repo::insert(db, f).await?, true))
        }
    }
}

/// Deletes the feed; its news stay (without a feed).
pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    if repo::delete(db, space_id, id).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}
