//! News reads and writes: upsert by canonical URL (the ignore rule for new
//! items), feed ingest, triage, status changes, article refetch, delete, the
//! view and the filtered list; a feed's batch: [`ingest`].

mod ingest;

pub use ingest::ingest;

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, Filter, NewsModel, NewsUpdate};
use super::{
    ARTICLE_MAX_BYTES, NewsInput, NewsQuery, NewsSort, NewsSummary, NewsView, TriageInput,
    article_after, next_status,
};
use crate::domain::kinds::{ArticleStatus, LinkFrom, LinkTo, NewsStatus, SourceRelevance};
use crate::domain::links::{self, Source, Target};
use crate::domain::paging::{Page, Paged};
use crate::domain::tags::{self, Warning};
use crate::domain::{UPSERT_ATTEMPTS, feeds, sources, topics, validate};
use crate::error::AppError;
use crate::media::{self, MediaRef};
use crate::patch::Patch;

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<NewsModel, AppError> {
    repo::find(db, space_id, id)
        .await?
        .ok_or(AppError::NotFound)
}

/// Creates the item of the URL's canonical form or changes the fields sent
/// (merged over the row locked by key); `true` when created, and the warnings
/// (dropped tags, links that do not resolve). A sent article's images follow the domain's source
/// (`images`) and are registered with it.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    input: NewsInput,
) -> Result<(NewsModel, bool, Vec<Warning>), AppError> {
    let (url, canonical, domain) = validate::url("url", &input.url)?;
    let txn = db.begin().await?;
    for _ in 0..UPSERT_ATTEMPTS {
        let now = Utc::now();
        if let Some(n) = repo::by_canonical_url_for_update(&txn, space_id, &canonical).await? {
            let mut f = input.merge(Some(&n))?;
            let refs = article_images(&txn, space_id, &domain, &mut f.article).await?;
            let current = Some(n.tags.as_slice());
            let (tags, warnings) =
                tags::service::merge(&txn, space_id, &input.tags, current).await?;
            let update = NewsUpdate {
                url,
                fields: f,
                tags,
                now,
            };
            let before = (n.summary.clone(), n.article_markdown.clone());
            let saved = repo::update(&txn, n, update).await?;
            let changed = before != (saved.summary.clone(), saved.article_markdown.clone());
            let mut warnings = warnings;
            warnings.extend(relink(&txn, &saved, changed).await?);
            media::service::register(&txn, space_id, &refs).await?;
            txn.commit().await?;
            return Ok((saved, false, warnings));
        }
        let mut f = input.merge(None)?;
        let refs = article_images(&txn, space_id, &domain, &mut f.article).await?;
        let (tags, warnings) = tags::service::merge(&txn, space_id, &input.tags, None).await?;
        let status = match sources::service::relevance(&txn, space_id, &domain).await? {
            SourceRelevance::Ignore => NewsStatus::Ignored,
            _ => NewsStatus::New,
        };
        let article = f.article.value();
        let n = NewsModel {
            id: Uuid::new_v4(),
            space_id,
            feed_id: None,
            guid: f.guid,
            url: url.clone(),
            canonical_url: canonical.clone(),
            domain: domain.clone(),
            title: f.title,
            summary: f.summary,
            published_at: f.published_at,
            status,
            article_status: if article.is_some() {
                ArticleStatus::Ok
            } else {
                ArticleStatus::None
            },
            article_markdown: article,
            article_error: None,
            article_lease_until: None,
            article_attempts: 0,
            article_attachment: None,
            article_source: None,
            tags,
            created_at: now,
            updated_at: now,
        };
        // `None`: inserted concurrently meanwhile; the next round updates it.
        if let Some(saved) = repo::insert_new(&txn, n).await? {
            let mut warnings = warnings;
            warnings.extend(relink(&txn, &saved, true).await?);
            media::service::register(&txn, space_id, &refs).await?;
            txn.commit().await?;
            return Ok((saved, true, warnings));
        }
    }
    Err(AppError::Conflict("conflict"))
}

/// Replaces the item's links by those of its summary and article when they
/// `changed` (after its row was written: the row lock orders concurrent
/// writers); the warnings for those that do not resolve.
pub async fn relink(
    txn: &impl ConnectionTrait,
    n: &NewsModel,
    changed: bool,
) -> Result<Vec<Warning>, AppError> {
    let from = Source {
        kind: LinkFrom::News,
        id: n.id,
    };
    let mut texts = vec![("summary", n.summary.as_str())];
    texts.extend(
        n.article_markdown
            .as_deref()
            .map(|a| ("article_markdown", a)),
    );
    links::service::replace(txn, n.space_id, from, &texts, changed).await
}

/// [`relink`] of the item `id` (the article worker's store, which wrote it).
pub async fn relink_id(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<(), AppError> {
    if let Some(n) = repo::find(txn, space_id, id).await? {
        relink(txn, &n, true).await?;
    }
    Ok(())
}

/// A sent article (`Patch::Value`) with its images as the domain's source
/// says; the URLs to register. Over [`ARTICLE_MAX_BYTES`] after the rewrite:
/// 422 `article_markdown too_long`.
async fn article_images(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
    article: &mut Patch<String>,
) -> Result<Vec<MediaRef>, AppError> {
    let Patch::Value(md) = article else {
        return Ok(Vec::new());
    };
    let (rewritten, refs) = media::service::prepare(txn, space_id, domain, md).await?;
    if rewritten.len() > ARTICLE_MAX_BYTES {
        return Err(AppError::field("article_markdown", "too_long"));
    }
    *md = rewritten;
    Ok(refs)
}

/// Queues the item's article for a new fetch (`pending`, any previous lease
/// void). An ignored item is refused (`409 news_ignored`): restore it first;
/// so is one whose source disables fetching (`fetch_articles = false` or
/// relevance `ignore`: `409 fetch_disabled`).
pub async fn refetch(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
) -> Result<NewsModel, AppError> {
    let txn = db.begin().await?;
    let n = find_for_update(&txn, space_id, id).await?;
    if n.status == NewsStatus::Ignored {
        return Err(AppError::Conflict("news_ignored"));
    }
    if !sources::service::rules(&txn, space_id, &n.domain)
        .await?
        .fetches()
    {
        return Err(AppError::Conflict("fetch_disabled"));
    }
    let saved = repo::set_article_pending(&txn, n, Utc::now()).await?;
    txn.commit().await?;
    Ok(saved)
}

/// The item, its row locked until the transaction ends: status changes are
/// read-modify-writes, and an analysis linking it may set `analyzed` meanwhile.
async fn find_for_update(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<NewsModel, AppError> {
    repo::find_for_update(txn, space_id, id)
        .await?
        .ok_or(AppError::NotFound)
}

/// Triage of one item, in one transaction: replaces its topic links and / or
/// its tags (when sent) and applies an explicit `status` (`ignored`, or `new`
/// = restore, by [`next_status`]: `409 news_analyzed` / `news_not_ignored`).
/// Without a `status`, a `new` item linked to topics by this write becomes
/// `triaged` (other statuses stay). The article follows ([`article_after`]):
/// ignoring skips a `pending` one, restoring queues a `skipped` one again.
pub async fn triage(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
    input: TriageInput,
) -> Result<(NewsModel, Vec<Warning>), AppError> {
    if let Patch::Value(slugs) = &input.topics {
        validate::at_most("topics", slugs, validate::TOPICS_MAX)?;
    }
    let txn = db.begin().await?;
    // Lock order: topics before news.
    let linked = match &input.topics {
        Patch::Value(slugs) => {
            Some(topics::service::for_link(&txn, space_id, "topics", slugs).await?)
        }
        Patch::Null => Some(Vec::new()),
        Patch::Missing => None,
    };
    let n = find_for_update(&txn, space_id, id).await?;
    let current = Some(n.tags.as_slice());
    let (tags, warnings) = tags::service::merge(&txn, space_id, &input.tags, current).await?;
    let has_topics = match &linked {
        Some(l) => {
            let ids: Vec<Uuid> = l.iter().map(|t| t.id).collect();
            repo::replace_topics(&txn, space_id, n.id, &ids).await?;
            !l.is_empty()
        }
        None => repo::has_topics(&txn, space_id, n.id).await?,
    };
    let status = match input.status {
        Some(requested) => next_status(n.status, requested, has_topics)?,
        None if n.status == NewsStatus::New && linked.is_some() && has_topics => {
            NewsStatus::Triaged
        }
        None => n.status,
    };
    let article = article_after(status, n.article_status);
    let saved = repo::set_status_and_tags(&txn, n, status, article, tags, Utc::now()).await?;
    txn.commit().await?;
    Ok((saved, warnings))
}

/// Deletes the item with its links. An analysis write linking it holds its
/// row locked (`news::repo::lock_ids`): the delete waits for it, or the write
/// finds the item gone.
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, id: Uuid) -> Result<(), AppError> {
    if repo::delete(db, space_id, id).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}

pub async fn view(db: &impl ConnectionTrait, n: NewsModel) -> Result<NewsView, AppError> {
    let (topics, analyses) = repo::links(db, n.space_id, n.id).await?;
    let me = Source {
        kind: LinkFrom::News,
        id: n.id,
    };
    let target = Target::new(LinkTo::News, n.id.to_string());
    let mut texts = vec![n.summary.as_str()];
    texts.extend(n.article_markdown.as_deref());
    let links = links::service::info(db, n.space_id, &target, me, &texts).await?;
    Ok(NewsView {
        id: n.id,
        feed_id: n.feed_id,
        guid: n.guid,
        url: n.url,
        canonical_url: n.canonical_url,
        domain: n.domain,
        title: n.title,
        summary: n.summary,
        published_at: n.published_at,
        status: n.status,
        article_markdown: n.article_markdown,
        article_status: n.article_status,
        article_error: n.article_error,
        article_source: n.article_source,
        article_attachment: n.article_attachment,
        tags: tags::service::refs(db, n.space_id, &n.tags).await?,
        topics,
        analyses,
        links,
        created_at: n.created_at,
        updated_at: n.updated_at,
    })
}

/// One page of the matching items, newest first (or oldest, `sort`).
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: &NewsQuery,
) -> Result<Paged<NewsSummary>, AppError> {
    let page = Page::new(f.limit, f.offset)?;
    let topic = match &f.topic {
        Some(slug) => {
            let t = topics::service::by_slugs(db, space_id, "topic", std::slice::from_ref(slug))
                .await?;
            t.first().map(|t| t.id)
        }
        None => None,
    };
    let tag = match &f.tag {
        Some(tag) => Some(tags::service::filter(db, space_id, tag).await?),
        None => None,
    };
    let feed = match f.feed {
        Some(id) => match feeds::service::find(db, space_id, id).await {
            Ok(feed) => Some(feed.id),
            Err(AppError::NotFound) => return Err(AppError::field("feed", "unknown")),
            Err(e) => return Err(e),
        },
        None => None,
    };
    let domain = f.domain.as_deref().map(sources::domain).transpose()?;
    let filter = Filter {
        status: f.status,
        topic,
        tag,
        feed,
        domain,
        since: f.since,
        until: f.until,
        text: f.q.as_deref().map(str::trim).filter(|t| !t.is_empty()),
        ascending: f.sort.unwrap_or_default() == NewsSort::PublishedAsc,
    };
    let (items, total) = repo::list(db, space_id, filter, page.limit, page.offset).await?;
    Ok(Paged { items, total })
}
