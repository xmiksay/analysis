//! Fetching the full article of `pending` news: claim (lease), look up the
//! source record of the item's domain, fetch through the egress-guarded
//! client (the `.md` variant first when set; HTML or markdown), the page
//! converted to safe markdown (HTML reduced by the settings' selectors), its
//! images handled by the settings' `images` (registered with the article).

use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use url::Url;

use super::convert::{Filter, Format};
use super::fetch::{self, Body, Conditional, Fetched, Fetcher, Headers, Target};
use super::repo::{self, ArticleClaim, Outcome, Stored};
use super::{ARTICLE_LEASE, Slot, drain, markdown, off_runtime};
use crate::domain::kinds::ArticleSource;
use crate::domain::news;
use crate::domain::sources::{SiteRules, service as sources};
use crate::domain::validate;
use crate::error::AppError;
use crate::media;

pub const UNSUPPORTED: &str = "unsupported content type";

/// Claims up to `limit` pending articles, leased for [`ARTICLE_LEASE`] (a
/// crashed worker's claims become claimable again after it).
pub async fn claim(db: &impl ConnectionTrait, limit: u64) -> Result<Vec<ArticleClaim>, AppError> {
    Ok(repo::claim_articles(db, ARTICLE_LEASE, limit).await?)
}

/// The `.md` variant of a page: a path ending with `/` gets `index.md`, an
/// `.html` / `.htm` / `.php` extension becomes `.md`, any other path gets
/// `.md` appended; the fragment dropped. `None` for a page with a query
/// string (`?id=1` and `?id=2` would share one variant) and for a path
/// already ending in `.md`.
pub fn md_variant(page: &Url) -> Option<Url> {
    let is_md = page.path().to_ascii_lowercase().ends_with(".md");
    if page.query().is_some() || is_md {
        return None;
    }
    let mut url = page.clone();
    url.set_query(None);
    url.set_fragment(None);
    let path = page.path();
    let file = path.rsplit('/').next().unwrap_or_default();
    let replaced = file.rsplit_once('.').and_then(|(stem, ext)| {
        let ext = ext.to_ascii_lowercase();
        let known = ["html", "htm", "php"].contains(&ext.as_str());
        (known && !stem.is_empty()).then(|| {
            let dir = path.get(..path.len() - file.len()).unwrap_or_default();
            format!("{dir}{stem}.md")
        })
    });
    let new = if path.ends_with('/') {
        format!("{path}index.md")
    } else {
        replaced.unwrap_or_else(|| format!("{path}.md"))
    };
    url.set_path(&new);
    Some(url)
}

/// `body` (of a `format` answer) converted off the runtime.
async fn convert(
    fetcher: &Fetcher,
    body: Body,
    format: Format,
    filter: Filter,
    slot: &Slot,
) -> Result<Stored, String> {
    let (page, content_type, bytes) = (body.url, body.content_type, body.bytes);
    let (md, note) = off_runtime(fetcher.timeouts.processing, slot, move || {
        let text = fetch::decode(&bytes, content_type.as_deref());
        markdown::article_markdown(&text, format, &page, &filter)
            .map(|(md, note)| (validate::stored_text(md), note))
            .map_err(str::to_string)
    })
    .await
    .map_err(str::to_string)??;
    let source = match format {
        Format::Markdown => ArticleSource::Markdown,
        // `article_format` yields HTML or markdown only.
        Format::Html | Format::Text => ArticleSource::Html,
    };
    Ok(Stored {
        markdown: md,
        source,
        note,
    })
}

/// The `.md` variant of `url` as an article, if it answers with markdown.
async fn variant(
    fetcher: &Fetcher,
    url: &str,
    headers: Headers<'_>,
    slot: &Slot,
) -> Option<Stored> {
    let variant = md_variant(&Url::parse(url).ok()?)?;
    let fetched = fetcher
        .get(
            variant.as_str(),
            Target::Article,
            Conditional::default(),
            headers,
        )
        .await;
    let Ok(Fetched::Body(body)) = fetched else {
        return None;
    };
    if !fetch::is_markdown_variant(body.content_type.as_deref(), &body.url) {
        return None;
    }
    convert(fetcher, body, Format::Markdown, Filter::default(), slot)
        .await
        .ok()
}

/// The article at `url` under the site's `rules`, or the stored error text;
/// the caller holds the article `slot`.
pub async fn fetch_markdown(
    fetcher: &Fetcher,
    url: &str,
    rules: &SiteRules,
    slot: &Slot,
) -> Result<Stored, String> {
    let headers = Headers {
        user_agent: rules.user_agent.as_deref(),
        accept_language: rules.accept_language.as_deref(),
    };
    if rules.try_md_variant {
        // Any failure of the variant falls back to the page itself.
        if let Some(stored) = variant(fetcher, url, headers, slot).await {
            return Ok(stored);
        }
    }
    let body = match fetcher
        .get(url, Target::Article, Conditional::default(), headers)
        .await
        .map_err(|e| e.to_string())?
    {
        Fetched::Body(b) => b,
        // Never without validators; treated as an empty answer.
        Fetched::NotModified => return Err("HTTP 304".into()),
    };
    let format = fetch::article_format(body.content_type.as_deref()).ok_or(UNSUPPORTED)?;
    convert(fetcher, body, format, rules.filter.clone(), slot).await
}

/// Fetches one claimed article (the caller holds the article `slot`) under
/// the source record of now (fetching disabled or an `ignore` source: no
/// article), and stores the result; `false` when
/// the claim was lost meanwhile (refetched, written manually, deleted). The
/// article's images follow the record's `images` (`media::rewrite`) and are
/// registered, its links replaced, in the transaction that stores it.
pub async fn process(
    db: &DatabaseConnection,
    fetcher: &Fetcher,
    claim: &ArticleClaim,
    slot: &Slot,
) -> Result<bool, AppError> {
    let rules = sources::rules(db, claim.space_id, &claim.domain).await?;
    let mut refs = Vec::new();
    let outcome = if !rules.fetches() {
        Outcome::Disabled
    } else {
        match fetch_markdown(fetcher, &claim.url, &rules, slot).await {
            Ok(mut stored) => {
                (stored.markdown, refs) = media::rewrite(&stored.markdown, rules.images);
                Outcome::Fetched(stored)
            }
            Err(error) => {
                tracing::debug!(news = %claim.id, %error, "article fetch failed");
                Outcome::Failed(error)
            }
        }
    };
    let txn = db.begin().await?;
    let stored = repo::store_article(&txn, claim, outcome).await?;
    if stored {
        media::service::register(&txn, claim.space_id, &refs).await?;
        news::service::relink_id(&txn, claim.space_id, claim.id).await?;
    }
    txn.commit().await?;
    Ok(stored)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md_variants() {
        for (page, want) in [
            ("https://a.example/", "https://a.example/index.md"),
            ("https://a.example/blog/", "https://a.example/blog/index.md"),
            ("https://a.example/p.html#top", "https://a.example/p.md"),
            ("https://a.example/d/p.HTM", "https://a.example/d/p.md"),
            ("https://a.example/index.php", "https://a.example/index.md"),
            ("https://a.example/post", "https://a.example/post.md"),
            (
                "https://a.example/v1.2/post",
                "https://a.example/v1.2/post.md",
            ),
            ("https://a.example/p.aspx", "https://a.example/p.aspx.md"),
            ("https://a.example/.html", "https://a.example/.html.md"),
        ] {
            let url = Url::parse(page).expect("url");
            let got = md_variant(&url).expect("a variant");
            assert_eq!(got.as_str(), want, "{page}");
        }
    }

    #[test]
    fn no_md_variant_of_a_query_or_a_markdown_path() {
        for page in [
            "https://a.example/p.html?x=1",
            "https://a.example/article?id=5",
            "https://a.example/?",
            "https://a.example/doc.md",
            "https://a.example/d/README.MD",
        ] {
            let url = Url::parse(page).expect("url");
            assert_eq!(md_variant(&url), None, "{page}");
        }
    }
}
