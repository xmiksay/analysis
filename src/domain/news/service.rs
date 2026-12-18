//! News reads and writes: upsert by canonical URL (the ignore rule for new
//! items), feed ingest, triage, status changes, article refetch, delete, the
//! view and the filtered list.

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::repo::{self, Filter, NewsModel, NewsUpdate};
use super::{
    ARTICLE_MAX_BYTES, FeedArticle, FeedItem, Ingested, NewsInput, NewsQuery, NewsSort,
    NewsSummary, NewsView, TITLE_MAX, next_status,
};
use crate::domain::kinds::{ArticleSource, ArticleStatus, NewsStatus, SourceRelevance};
use crate::domain::paging::{Page, Paged};
use crate::domain::tags::{self, Warning};
use crate::domain::{UPSERT_ATTEMPTS, sources, topics, validate};
use crate::error::AppError;

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<NewsModel, AppError> {
    repo::find(db, space_id, id)
        .await?
        .ok_or(AppError::NotFound)
}

/// Creates or updates the item of the URL's canonical form; `true` when
/// created, and the warnings for the dropped tags.
pub async fn upsert(
    db: &DatabaseConnection,
    space_id: Uuid,
    input: NewsInput,
) -> Result<(NewsModel, bool, Vec<Warning>), AppError> {
    let (url, canonical, domain) = validate::url("url", &input.url)?;
    if input
        .guid
        .as_ref()
        .is_some_and(|g| g.len() > validate::GUID_MAX_BYTES)
    {
        return Err(AppError::field("guid", "too_long"));
    }
    let title = crate::extract::text("title", &input.title, TITLE_MAX)?;
    let summary = validate::optional("summary", input.summary.as_deref(), validate::SUMMARY_MAX)?;
    if input
        .article_markdown
        .as_ref()
        .is_some_and(|a| a.len() > ARTICLE_MAX_BYTES)
    {
        return Err(AppError::field("article_markdown", "too_long"));
    }
    let txn = db.begin().await?;
    let (tags, warnings) = tags::service::keep_some(&txn, space_id, input.tags.as_deref()).await?;
    let status = match sources::service::relevance(&txn, space_id, &domain).await? {
        SourceRelevance::Ignore => NewsStatus::Ignored,
        _ => NewsStatus::New,
    };
    let article_status = if input.article_markdown.is_some() {
        ArticleStatus::Ok
    } else {
        ArticleStatus::None
    };
    for _ in 0..UPSERT_ATTEMPTS {
        let now = Utc::now();
        let n = NewsModel {
            id: Uuid::new_v4(),
            space_id,
            feed_id: None,
            guid: input.guid.clone(),
            url: url.clone(),
            canonical_url: canonical.clone(),
            domain: domain.clone(),
            title: title.clone(),
            summary: summary.clone(),
            published_at: input.published_at,
            status,
            article_markdown: input.article_markdown.clone(),
            article_status,
            article_error: None,
            article_lease_until: None,
            article_source: None,
            tags: tags.clone().unwrap_or_default(),
            created_at: now,
            updated_at: now,
        };
        if let Some(saved) = repo::insert_new(&txn, n).await? {
            txn.commit().await?;
            return Ok((saved, true, warnings));
        }
        let Some(existing) = repo::by_canonical_url_for_update(&txn, space_id, &canonical).await?
        else {
            continue;
        };
        let update = NewsUpdate {
            url,
            title,
            summary,
            published_at: input.published_at,
            guid: input.guid,
            article_markdown: input.article_markdown,
            tags,
            now,
        };
        let saved = repo::update(&txn, existing, update).await?;
        txn.commit().await?;
        return Ok((saved, false, warnings));
    }
    Err(AppError::Conflict("conflict"))
}

/// Inserts the feed's new items (one transaction, a few set-based
/// statements): an item known by `(feed, guid)` or by canonical URL —
/// stored, or earlier in this batch, or stored concurrently meanwhile (the
/// insert's `ON CONFLICT DO NOTHING`) — is a duplicate and skipped; a domain
/// whose source is `ignore` is stored `ignored` without an article, every
/// other item `new` with its [`FeedArticle`] (`ok` from the feed, `pending`
/// or `none`). An item that does not fit the columns is skipped, so it cannot
/// fail the batch.
pub async fn ingest(
    db: &DatabaseConnection,
    space_id: Uuid,
    feed_id: Uuid,
    items: Vec<FeedItem>,
) -> Result<Ingested, AppError> {
    let mut done = Ingested::default();
    // Before the lookups too: they bind every guid / URL.
    let (items, unfit): (Vec<_>, Vec<_>) = items.into_iter().partition(FeedItem::storable);
    done.skipped = u32::try_from(unfit.len()).unwrap_or(u32::MAX);
    if items.is_empty() {
        return Ok(done);
    }
    let txn = db.begin().await?;
    let guids = items.iter().filter_map(|i| i.guid.clone()).collect();
    let mut guids = repo::known_guids(&txn, space_id, feed_id, guids).await?;
    let urls = items.iter().map(|i| i.canonical_url.clone()).collect();
    let mut urls = repo::known_canonical_urls(&txn, space_id, urls).await?;
    let mut ignored: HashMap<String, bool> = HashMap::new();
    let mut rows = Vec::new();
    let now = Utc::now();
    for item in items {
        if item.guid.as_ref().is_some_and(|g| guids.contains(g))
            || urls.contains(&item.canonical_url)
        {
            done.duplicates += 1;
            continue;
        }
        guids.extend(item.guid.clone());
        urls.insert(item.canonical_url.clone());
        let ignore = match ignored.get(&item.domain) {
            Some(&i) => i,
            None => {
                let r = sources::service::relevance(&txn, space_id, &item.domain).await?;
                let i = r == SourceRelevance::Ignore;
                ignored.insert(item.domain.clone(), i);
                i
            }
        };
        let (status, article) = if ignore {
            (NewsStatus::Ignored, FeedArticle::None)
        } else {
            (NewsStatus::New, item.article)
        };
        let (article_status, article_markdown, article_source, article_error) = match article {
            FeedArticle::Content(md) => (
                ArticleStatus::Ok,
                Some(md),
                Some(ArticleSource::Feed),
                item.article_note.map(str::to_string),
            ),
            FeedArticle::Fetch => (ArticleStatus::Pending, None, None, None),
            FeedArticle::None => (ArticleStatus::None, None, None, None),
        };
        let n = NewsModel {
            id: Uuid::new_v4(),
            space_id,
            feed_id: Some(feed_id),
            guid: item.guid,
            url: item.url,
            canonical_url: item.canonical_url,
            domain: item.domain,
            title: item.title,
            summary: item.summary,
            published_at: Some(item.published_at),
            status,
            article_markdown,
            article_status,
            article_error,
            article_lease_until: None,
            article_source,
            tags: Vec::new(),
            created_at: now,
            updated_at: now,
        };
        rows.push(n);
    }
    let attempted: Vec<(Uuid, NewsStatus)> = rows.iter().map(|n| (n.id, n.status)).collect();
    let inserted: HashSet<Uuid> = repo::insert_many(&txn, rows).await?.into_iter().collect();
    txn.commit().await?;
    let stored = attempted.iter().filter(|(id, _)| inserted.contains(id));
    done.settle(attempted.len(), stored.map(|&(_, status)| status));
    Ok(done)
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

/// Replaces the item's topic links (and its tags when `tags` is given); a
/// non-empty set of topics makes a `new` item `triaged`.
pub async fn set_topics(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
    slugs: &[String],
    tags: Option<&[String]>,
) -> Result<(NewsModel, Vec<Warning>), AppError> {
    validate::at_most("topics", slugs, validate::TOPICS_MAX)?;
    let txn = db.begin().await?;
    // Lock order: topics before news.
    let linked = topics::service::for_link(&txn, space_id, "topics", slugs).await?;
    let n = find_for_update(&txn, space_id, id).await?;
    let (tags, warnings) = tags::service::keep_some(&txn, space_id, tags).await?;
    let ids: Vec<Uuid> = linked.iter().map(|t| t.id).collect();
    repo::replace_topics(&txn, space_id, n.id, &ids).await?;
    let triage = (n.status == NewsStatus::New && !linked.is_empty()).then_some(NewsStatus::Triaged);
    let saved = repo::set_status_and_tags(&txn, n, triage, tags, Utc::now()).await?;
    txn.commit().await?;
    Ok((saved, warnings))
}

pub async fn set_status(
    db: &DatabaseConnection,
    space_id: Uuid,
    id: Uuid,
    requested: NewsStatus,
) -> Result<NewsModel, AppError> {
    let txn = db.begin().await?;
    let n = find_for_update(&txn, space_id, id).await?;
    let linked = repo::has_topics(&txn, space_id, n.id).await?;
    let status = next_status(n.status, requested, linked)?;
    let saved = repo::set_status_and_tags(&txn, n, Some(status), None, Utc::now()).await?;
    txn.commit().await?;
    Ok(saved)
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
        tags: tags::service::refs(db, n.space_id, &n.tags).await?,
        topics,
        analyses,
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
    let filter = Filter {
        status: f.status,
        topic,
        tag,
        since: f.since,
        until: f.until,
        text: f.q.as_deref().map(str::trim).filter(|t| !t.is_empty()),
        ascending: f.sort.unwrap_or_default() == NewsSort::PublishedAsc,
    };
    let (items, total) = repo::list(db, space_id, filter, page.limit, page.offset).await?;
    Ok(Paged { items, total })
}
