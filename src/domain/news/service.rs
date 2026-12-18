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
    NewsSummary, NewsView, TriageInput, next_status,
};
use crate::domain::kinds::{ArticleSource, ArticleStatus, NewsStatus, SourceRelevance};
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
/// for the dropped tags. A sent article's images follow the domain's source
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
            let saved = repo::update(&txn, n, update).await?;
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
            article_source: None,
            tags,
            created_at: now,
            updated_at: now,
        };
        // `None`: inserted concurrently meanwhile; the next round updates it.
        if let Some(saved) = repo::insert_new(&txn, n).await? {
            media::service::register(&txn, space_id, &refs).await?;
            txn.commit().await?;
            return Ok((saved, true, warnings));
        }
    }
    Err(AppError::Conflict("conflict"))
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

/// Inserts the feed's new items (one transaction, a few set-based
/// statements): an item known by `(feed, guid)` or by canonical URL —
/// stored, or earlier in this batch, or stored concurrently meanwhile (the
/// insert's `ON CONFLICT DO NOTHING`) — is a duplicate and skipped; a domain
/// whose source is `ignore` is stored `ignored` without an article, every
/// other item `new` with its [`FeedArticle`] (`ok` from the feed, `pending`
/// or `none`; a feed's content with its images as the source says, registered
/// for the items stored). An item that does not fit the columns is skipped,
/// so it cannot fail the batch.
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
    let mut settings: HashMap<String, sources::SourceSettings> = HashMap::new();
    let mut images: Vec<(Uuid, Vec<MediaRef>)> = Vec::new();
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
        let site = match settings.get(&item.domain) {
            Some(s) => s.clone(),
            None => {
                let s = sources::service::settings(&txn, space_id, &item.domain).await?;
                settings.insert(item.domain.clone(), s.clone());
                s
            }
        };
        let ignore = site.relevance == SourceRelevance::Ignore;
        let id = Uuid::new_v4();
        let (status, article) = if ignore {
            (NewsStatus::Ignored, FeedArticle::None)
        } else {
            (NewsStatus::New, item.article)
        };
        let (article_status, article_markdown, article_source, article_error) = match article {
            FeedArticle::Content(md) => (
                ArticleStatus::Ok,
                Some({
                    let (md, refs) = media::rewrite(&md, site.images);
                    images.push((id, refs));
                    md
                }),
                Some(ArticleSource::Feed),
                item.article_note.map(str::to_string),
            ),
            FeedArticle::Fetch => (ArticleStatus::Pending, None, None, None),
            FeedArticle::None => (ArticleStatus::None, None, None, None),
        };
        let n = NewsModel {
            id,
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
    let refs: Vec<MediaRef> = images
        .into_iter()
        .filter(|(id, _)| inserted.contains(id))
        .flat_map(|(_, refs)| refs)
        .collect();
    media::service::register(&txn, space_id, &refs).await?;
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

/// Triage of one item, in one transaction: replaces its topic links and / or
/// its tags (when sent) and applies an explicit `status` (`ignored`, or `new`
/// = restore, by [`next_status`]: `409 news_analyzed` / `news_not_ignored`).
/// Without a `status`, a `new` item linked to topics by this write becomes
/// `triaged` (other statuses stay).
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
    let saved = repo::set_status_and_tags(&txn, n, status, tags, Utc::now()).await?;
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
