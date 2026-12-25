//! The workers' data access: claiming due feeds and pending articles (`FOR
//! UPDATE SKIP LOCKED`, so concurrent workers — also on another replica — get
//! disjoint rows) and recording their results. Across spaces: the workers act
//! for every space, each row carries its own `space_id`. Times are the
//! database's `now()`, never the app clock.
//!
//! Claims are fair across spaces: a candidate ranks by its place in its own
//! space's queue (`ROW_NUMBER() OVER (PARTITION BY space_id …)`) plus the
//! space's leases in progress, so a space with a long backlog takes turns
//! with a space that has one due item instead of starving it.

use chrono::{DateTime, Utc};
use sea_orm::{ActiveEnum, ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::domain::feeds::repo::FeedModel;
use crate::domain::kinds::ArticleSource;
use crate::repo_util::Sql;

/// `now() + lease` in SQL, the lease bound as seconds.
fn lease_sql(q: &mut Sql, lease: chrono::Duration) -> String {
    format!(
        "now() + make_interval(secs => {}::float8)",
        q.bind(lease.num_seconds())
    )
}

fn limit_sql(q: &mut Sql, limit: u64) -> String {
    q.bind(i64::try_from(limit).unwrap_or(i64::MAX))
}

/// A feed nobody polls right now.
const FEED_FREE: &str = "(poll_lease_until IS NULL OR poll_lease_until <= now())";

/// Claims up to `limit` enabled, due feeds (fairly across spaces, earliest
/// first within one) and leases them for `lease`.
pub async fn claim_feeds(
    db: &impl ConnectionTrait,
    lease: chrono::Duration,
    limit: u64,
) -> anyhow::Result<Vec<FeedModel>> {
    let mut q = Sql::new("");
    let (lease, limit) = (lease_sql(&mut q, lease), limit_sql(&mut q, limit));
    let due = format!("f.enabled AND f.next_poll_at <= now() AND {FEED_FREE}");
    q.push(&format!(
        "WITH due AS (SELECT id, space_id, next_poll_at, row_number() OVER \
           (PARTITION BY space_id ORDER BY next_poll_at, id) AS rn FROM feeds f WHERE {due}), \
         busy AS (SELECT space_id, count(*) AS n FROM feeds WHERE poll_lease_until > now() \
           GROUP BY space_id) \
         UPDATE feeds SET poll_lease_until = {lease} WHERE id IN (SELECT f.id FROM feeds f \
           JOIN due d ON d.id = f.id LEFT JOIN busy b ON b.space_id = d.space_id \
           WHERE d.rn <= {limit} AND {due} \
           ORDER BY d.rn + coalesce(b.n, 0), d.next_poll_at LIMIT {limit} \
           FOR UPDATE OF f SKIP LOCKED) RETURNING *"
    ));
    q.all(db).await
}

/// Leases one feed of the space for a poll now (also disabled or not due);
/// `None` when it is being polled (or does not exist).
pub async fn claim_feed(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    lease: chrono::Duration,
) -> anyhow::Result<Option<FeedModel>> {
    let mut q = Sql::new("");
    let (space, id, lease) = (q.bind(space_id), q.bind(id), lease_sql(&mut q, lease));
    q.push(&format!(
        "UPDATE feeds SET poll_lease_until = {lease} \
         WHERE id = {id} AND space_id = {space} AND {FEED_FREE} RETURNING *"
    ));
    Ok(q.all(db).await?.into_iter().next())
}

/// What a successful poll stores; `validators: None` keeps the stored ones (a `304`).
pub struct PollRecord<'a> {
    pub validators: Option<(Option<String>, Option<String>)>,
    /// The feed's own title, applied only while the stored one is empty.
    pub title: Option<&'a str>,
}

/// A successful poll: clears the error state and the lease; the next poll
/// after the row's current interval.
pub async fn record_success(
    db: &impl ConnectionTrait,
    feed_id: Uuid,
    r: PollRecord<'_>,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let id = q.bind(feed_id);
    let mut set = String::from(
        "last_polled_at = now(), \
         next_poll_at = now() + poll_interval_minutes * interval '1 minute', \
         poll_lease_until = NULL, last_error = NULL, last_error_at = NULL, \
         consecutive_failures = 0, updated_at = now()",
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

/// A failed poll: the error, one more failure, the lease cleared and the
/// backoff `min(interval × 2^failures, 24 h)` (the shift capped, the row's
/// current interval).
pub async fn record_failure(
    db: &impl ConnectionTrait,
    feed_id: Uuid,
    error: &str,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (id, err) = (q.bind(feed_id), q.bind(error));
    q.push(&format!(
        "UPDATE feeds SET last_polled_at = now(), \
         next_poll_at = now() + least(poll_interval_minutes \
           * power(2, least(consecutive_failures + 1, 16)), 1440) * interval '1 minute', \
         poll_lease_until = NULL, last_error = {err}, last_error_at = now(), \
         consecutive_failures = consecutive_failures + 1, updated_at = now() \
         WHERE id = {id}"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// A poll refused for what the feed carries (`error`): nothing stored, the
/// feed disabled (no backoff: it is not polled until re-enabled), the lease
/// cleared.
pub async fn record_refusal(
    db: &impl ConnectionTrait,
    feed_id: Uuid,
    error: &str,
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (id, err) = (q.bind(feed_id), q.bind(error));
    q.push(&format!(
        "UPDATE feeds SET enabled = false, last_polled_at = now(), poll_lease_until = NULL, \
         last_error = {err}, last_error_at = now(), \
         consecutive_failures = consecutive_failures + 1, updated_at = now() \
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
    /// The news item's domain (its source settings apply).
    pub domain: String,
    pub lease_until: DateTime<Utc>,
}

/// Fails with `error` up to 100 `pending` articles claimed `attempts` times
/// without a recorded result whose last lease ran out (rows another writer
/// holds are skipped); the number failed. The previous article is kept.
pub async fn fail_interrupted_articles(
    db: &impl ConnectionTrait,
    attempts: i16,
    error: &str,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let (attempts, error) = (q.bind(attempts), q.bind(error));
    q.push(&format!(
        "UPDATE news SET article_status = 'failed', article_error = {error}, \
           article_lease_until = NULL, article_attempts = 0, updated_at = now() \
         WHERE id IN (SELECT id FROM news WHERE article_status = 'pending' \
           AND article_attempts >= {attempts} \
           AND (article_lease_until IS NULL OR article_lease_until <= now()) \
           ORDER BY id LIMIT 100 FOR NO KEY UPDATE SKIP LOCKED)"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected())
}

/// Claims up to `limit` `pending` articles of items not ignored that no live
/// lease holds and that were claimed fewer than `attempts` times (fairly
/// across spaces, oldest first within one) for `lease`, counting the attempt.
pub async fn claim_articles(
    db: &impl ConnectionTrait,
    lease: chrono::Duration,
    attempts: i16,
    limit: u64,
) -> anyhow::Result<Vec<ArticleClaim>> {
    let mut q = Sql::new("");
    let (lease, limit) = (lease_sql(&mut q, lease), limit_sql(&mut q, limit));
    let free = format!(
        "n.article_status = 'pending' AND n.status <> 'ignored' AND n.article_attempts < {} \
         AND (n.article_lease_until IS NULL OR n.article_lease_until <= now())",
        q.bind(attempts)
    );
    q.push(&format!(
        "WITH due AS (SELECT id, space_id, created_at, row_number() OVER \
           (PARTITION BY space_id ORDER BY created_at, id) AS rn FROM news n WHERE {free}), \
         busy AS (SELECT space_id, count(*) AS n FROM news WHERE article_status = 'pending' \
           AND article_lease_until > now() GROUP BY space_id) \
         UPDATE news SET article_lease_until = {lease}, \
           article_attempts = article_attempts + 1 WHERE id IN (SELECT n.id FROM news n \
           JOIN due d ON d.id = n.id LEFT JOIN busy b ON b.space_id = d.space_id \
           WHERE d.rn <= {limit} AND {free} \
           ORDER BY d.rn + coalesce(b.n, 0), d.created_at LIMIT {limit} \
           FOR UPDATE OF n SKIP LOCKED) \
         RETURNING id, space_id, url, domain, article_lease_until AS lease_until"
    ));
    q.all(db).await
}

/// A fetched article: its markdown, source and note (the stored
/// `article_error` of an `ok` article, e.g. a missed include selector).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub markdown: String,
    pub source: ArticleSource,
    pub note: Option<&'static str>,
}

/// What became of a claimed article.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Fetched(Stored),
    /// The stored error text; the previous article and source are kept.
    Failed(String),
    /// The source settings disable fetching: `none`, the previous article kept.
    Disabled,
    /// A PDF, stored as the `attachment`: its extracted markdown (`ok`), or
    /// the error of a legacy one (`failed`, the previous article kept).
    Pdf {
        attachment: Uuid,
        extracted: Result<String, String>,
    },
}

/// Stores an outcome if the row is still `pending` under `claim`'s lease;
/// `false` when it is not (refetched, written manually or deleted meanwhile).
pub async fn store_article(
    db: &impl ConnectionTrait,
    claim: &ArticleClaim,
    outcome: Outcome,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let pdf = Some(ArticleSource::Pdf.to_value());
    let (status, markdown, source, error, attachment) = match outcome {
        Outcome::Fetched(s) => (
            "ok",
            Some(s.markdown),
            Some(s.source.to_value()),
            s.note.map(str::to_string),
            None,
        ),
        Outcome::Failed(e) => ("failed", None, None, Some(e), None),
        Outcome::Disabled => ("none", None, None, None, None),
        Outcome::Pdf {
            attachment,
            extracted,
        } => match extracted {
            Ok(md) => ("ok", Some(md), pdf, None, Some(attachment)),
            Err(e) => ("failed", None, pdf, Some(e), Some(attachment)),
        },
    };
    let (id, lease, status, markdown, source, error, attachment) = (
        q.bind(claim.id),
        q.bind(claim.lease_until),
        q.bind(status),
        q.bind(markdown),
        q.bind(source),
        q.bind(error),
        q.bind(attachment),
    );
    q.push(&format!(
        "UPDATE news SET article_status = {status}, \
         article_markdown = coalesce({markdown}, article_markdown), \
         article_source = coalesce({source}, article_source), article_error = {error}, \
         article_attachment = {attachment}, article_lease_until = NULL, \
         article_attempts = 0, updated_at = now() \
         WHERE id = {id} AND article_status = 'pending' AND article_lease_until = {lease}"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() == 1)
}
