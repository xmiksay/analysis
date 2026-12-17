//! Fetching the full article of `pending` news: claim (lease), fetch through
//! the egress-guarded client, readability extraction, sanitized markdown.

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, DatabaseConnection};
use tokio::task::JoinSet;
use url::Url;

use super::fetch::{self, Conditional, Fetched, Fetcher};
use super::repo::{self, ArticleClaim};
use super::{ARTICLE_LEASE, CONCURRENCY, html};
use crate::domain::news::ARTICLE_MAX_BYTES;
use crate::error::AppError;

pub const UNSUPPORTED: &str = "unsupported content type";

/// Claims up to `limit` pending articles at `now`, leased for [`ARTICLE_LEASE`]
/// (a crashed worker's claims become claimable again after it).
pub async fn claim(
    db: &impl ConnectionTrait,
    now: DateTime<Utc>,
    limit: u64,
) -> Result<Vec<ArticleClaim>, AppError> {
    Ok(repo::claim_articles(db, now, now + ARTICLE_LEASE, limit).await?)
}

/// The article at `url` as markdown, or the stored error text.
pub async fn fetch_markdown(fetcher: &Fetcher, url: &str) -> Result<String, String> {
    let body = match fetcher
        .get(url, fetch::ARTICLE, Conditional::default())
        .await
        .map_err(|e| e.to_string())?
    {
        Fetched::Body(b) => b,
        // Never without validators; treated as an empty answer.
        Fetched::NotModified => return Err("HTTP 304".into()),
    };
    if !fetch::is_html(body.content_type.as_deref()) {
        return Err(UNSUPPORTED.into());
    }
    let page: Url = body.url;
    let content_type = body.content_type;
    let bytes = body.bytes;
    // Readability over up to 5 MiB of HTML is CPU work: off the runtime.
    tokio::task::spawn_blocking(move || {
        let text = fetch::decode(&bytes, content_type.as_deref());
        html::article_markdown(&text, &page, ARTICLE_MAX_BYTES).map_err(str::to_string)
    })
    .await
    .map_err(|_| "extraction failed".to_string())?
}

/// Fetches one claimed article and stores the result; `false` when the claim
/// was lost meanwhile (refetched, written manually, deleted).
pub async fn process(
    db: &DatabaseConnection,
    fetcher: &Fetcher,
    claim: &ArticleClaim,
) -> Result<bool, AppError> {
    let result = fetch_markdown(fetcher, &claim.url).await;
    if let Err(error) = &result {
        tracing::debug!(news = %claim.id, %error, "article fetch failed");
    }
    Ok(repo::store_article(db, claim, result, Utc::now()).await?)
}

/// Claims pending articles and fetches them concurrently; the number claimed
/// (0: nothing pending).
pub async fn fetch_due(db: &DatabaseConnection, fetcher: &Fetcher) -> Result<usize, AppError> {
    let claims = claim(db, Utc::now(), CONCURRENCY).await?;
    let claimed = claims.len();
    let mut tasks = JoinSet::new();
    for c in claims {
        let (db, fetcher) = (db.clone(), fetcher.clone());
        tasks.spawn(async move { (c.id, process(&db, &fetcher, &c).await) });
    }
    while let Some(done) = tasks.join_next().await {
        match done {
            Ok((_, Ok(_))) => {}
            // The lease runs out and the article is claimed again.
            Ok((news, Err(e))) => tracing::warn!(%news, error = %e, "article not recorded"),
            Err(e) => tracing::warn!(error = %e, "article task failed"),
        }
    }
    Ok(claimed)
}
