//! Fetching the full article of `pending` news: claim (lease), fetch through
//! the egress-guarded client (HTML or markdown), the whole page converted to
//! safe markdown (no content filtering).

use sea_orm::{ConnectionTrait, DatabaseConnection};

use super::convert::Format;
use super::fetch::{self, Conditional, Fetched, Fetcher, Target};
use super::repo::{self, ArticleClaim};
use super::{ARTICLE_LEASE, Slot, drain, markdown, off_runtime};
use crate::domain::kinds::ArticleSource;
use crate::domain::validate;
use crate::error::AppError;

pub const UNSUPPORTED: &str = "unsupported content type";

/// Claims up to `limit` pending articles, leased for [`ARTICLE_LEASE`] (a
/// crashed worker's claims become claimable again after it).
pub async fn claim(db: &impl ConnectionTrait, limit: u64) -> Result<Vec<ArticleClaim>, AppError> {
    Ok(repo::claim_articles(db, ARTICLE_LEASE, limit).await?)
}

/// The article at `url` as markdown with its source, or the stored error
/// text; the caller holds the article `slot`.
pub async fn fetch_markdown(
    fetcher: &Fetcher,
    url: &str,
    slot: &Slot,
) -> Result<(String, ArticleSource), String> {
    let body = match fetcher
        .get(url, Target::Article, Conditional::default())
        .await
        .map_err(|e| e.to_string())?
    {
        Fetched::Body(b) => b,
        // Never without validators; treated as an empty answer.
        Fetched::NotModified => return Err("HTTP 304".into()),
    };
    let format = fetch::article_format(body.content_type.as_deref()).ok_or(UNSUPPORTED)?;
    let (page, content_type, bytes) = (body.url, body.content_type, body.bytes);
    let md = off_runtime(fetcher.timeouts.processing, slot, move || {
        let text = fetch::decode(&bytes, content_type.as_deref());
        markdown::article_markdown(&text, format, &page)
            .map(validate::stored_text)
            .map_err(str::to_string)
    })
    .await
    .map_err(str::to_string)??;
    let source = match format {
        Format::Markdown => ArticleSource::Markdown,
        // `article_format` yields HTML or markdown only.
        Format::Html | Format::Text => ArticleSource::Html,
    };
    Ok((md, source))
}

/// Fetches one claimed article (the caller holds the article `slot`) and
/// stores the result; `false` when the claim was lost meanwhile (refetched,
/// written manually, deleted).
pub async fn process(
    db: &DatabaseConnection,
    fetcher: &Fetcher,
    claim: &ArticleClaim,
    slot: &Slot,
) -> Result<bool, AppError> {
    let result = fetch_markdown(fetcher, &claim.url, slot).await;
    if let Err(error) = &result {
        tracing::debug!(news = %claim.id, %error, "article fetch failed");
    }
    Ok(repo::store_article(db, claim, result).await?)
}

/// Fetches pending articles, one per free article slot (process-wide, so a
/// timed-out conversion still running keeps its slot across rounds),
/// claiming the next one as soon as a fetch ends, until none is left; the
/// number claimed.
pub async fn fetch_due(db: &DatabaseConnection, fetcher: &Fetcher) -> Result<usize, AppError> {
    drain(
        fetcher.article_slots(),
        || async { Ok(claim(db, 1).await?.pop()) },
        |c: ArticleClaim, slot| {
            let (db, fetcher) = (db.clone(), fetcher.clone());
            async move {
                // The lease runs out and the article is claimed again.
                if let Err(e) = process(&db, &fetcher, &c, &slot).await {
                    tracing::warn!(news = %c.id, error = %e, "article not recorded");
                }
            }
        },
    )
    .await
}
