//! The workers' data access: claiming due feeds and pending articles (`FOR
//! UPDATE SKIP LOCKED`, so concurrent workers — also on another replica — get
//! disjoint rows) and recording their results. Across spaces: the workers act
//! for every space, each row carries its own `space_id`.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::domain::feeds::repo::FeedModel;
use crate::repo_util::Sql;

/// Claims up to `limit` enabled feeds due at `now` (earliest first) and moves
/// their `next_poll_at` to `lease_until`, so nobody claims them again before
/// the poll records its result.
pub async fn claim_feeds(
    db: &impl ConnectionTrait,
    now: DateTime<Utc>,
    lease_until: DateTime<Utc>,
    limit: u64,
) -> anyhow::Result<Vec<FeedModel>> {
    let mut q = Sql::new("");
    let (now, lease, limit) = (
        q.bind(now),
        q.bind(lease_until),
        q.bind(i64::try_from(limit).unwrap_or(i64::MAX)),
    );
    q.push(&format!(
        "UPDATE feeds SET next_poll_at = {lease} WHERE id IN (SELECT id FROM feeds \
         WHERE enabled AND next_poll_at <= {now} ORDER BY next_poll_at LIMIT {limit} \
         FOR UPDATE SKIP LOCKED) RETURNING *"
    ));
    q.all(db).await
}

/// What a poll stores; `validators: None` keeps the stored ones (a `304`).
pub struct PollRecord<'a> {
    pub validators: Option<(Option<String>, Option<String>)>,
    /// The feed's own title, applied only while the stored one is empty.
    pub title: Option<&'a str>,
    pub now: DateTime<Utc>,
    pub next_poll_at: DateTime<Utc>,
}

/// A successful poll: clears the error state.
pub async fn record_success(
    db: &impl ConnectionTrait,
    feed_id: Uuid,
    r: PollRecord<'_>,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (id, now, next) = (q.bind(feed_id), q.bind(r.now), q.bind(r.next_poll_at));
    let mut set = format!(
        "last_polled_at = {now}, next_poll_at = {next}, last_error = NULL, \
         last_error_at = NULL, consecutive_failures = 0, updated_at = {now}"
    );
    if let Some((etag, last_modified)) = r.validators {
        set += &format!(
            ", etag = {}, last_modified = {}",
            q.bind(etag),
            q.bind(last_modified)
        );
    }
    if let Some(title) = r.title.filter(|t| !t.is_empty()) {
        set += &format!(
            ", title = CASE WHEN title = '' THEN {} ELSE title END",
            q.bind(title)
        );
    }
    q.push(&format!("UPDATE feeds SET {set} WHERE id = {id}"));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// A failed poll: the error, the failure count and the backoff.
pub async fn record_failure(
    db: &impl ConnectionTrait,
    feed_id: Uuid,
    error: &str,
    failures: i32,
    now: DateTime<Utc>,
    next_poll_at: DateTime<Utc>,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (id, err, failures, now, next) = (
        q.bind(feed_id),
        q.bind(error),
        q.bind(failures),
        q.bind(now),
        q.bind(next_poll_at),
    );
    q.push(&format!(
        "UPDATE feeds SET last_polled_at = {now}, next_poll_at = {next}, last_error = {err}, \
         last_error_at = {now}, consecutive_failures = {failures}, updated_at = {now} \
         WHERE id = {id}"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// A claimed article fetch. `lease_until` is the stored value (microseconds):
/// the result is written only while the row still carries it.
#[derive(Clone, Debug, PartialEq, Eq, FromQueryResult)]
pub struct ArticleClaim {
    pub id: Uuid,
    pub space_id: Uuid,
    pub url: String,
    pub lease_until: DateTime<Utc>,
}

/// Claims up to `limit` `pending` articles that no live lease holds (oldest
/// first) until `lease_until`.
pub async fn claim_articles(
    db: &impl ConnectionTrait,
    now: DateTime<Utc>,
    lease_until: DateTime<Utc>,
    limit: u64,
) -> anyhow::Result<Vec<ArticleClaim>> {
    let mut q = Sql::new("");
    let (now, lease, limit) = (
        q.bind(now),
        q.bind(lease_until),
        q.bind(i64::try_from(limit).unwrap_or(i64::MAX)),
    );
    q.push(&format!(
        "UPDATE news SET article_lease_until = {lease} WHERE id IN (SELECT id FROM news \
         WHERE article_status = 'pending' \
         AND (article_lease_until IS NULL OR article_lease_until <= {now}) \
         ORDER BY created_at LIMIT {limit} FOR UPDATE SKIP LOCKED) \
         RETURNING id, space_id, url, article_lease_until AS lease_until"
    ));
    q.all(db).await
}

/// Stores a fetch result (`Ok`: the markdown; `Err`: the error, the previous
/// article kept) if the row is still `pending` under `claim`'s lease; `false`
/// when it is not (refetched, written manually or deleted meanwhile).
pub async fn store_article(
    db: &impl ConnectionTrait,
    claim: &ArticleClaim,
    result: Result<String, String>,
    now: DateTime<Utc>,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (status, markdown, error) = match result {
        Ok(md) => ("ok", Some(md), None),
        Err(e) => ("failed", None, Some(e)),
    };
    let (id, lease, status, markdown, error, now) = (
        q.bind(claim.id),
        q.bind(claim.lease_until),
        q.bind(status),
        q.bind(markdown),
        q.bind(error),
        q.bind(now),
    );
    q.push(&format!(
        "UPDATE news SET article_status = {status}, \
         article_markdown = coalesce({markdown}, article_markdown), article_error = {error}, \
         article_lease_until = NULL, updated_at = {now} \
         WHERE id = {id} AND article_status = 'pending' AND article_lease_until = {lease}"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() == 1)
}
