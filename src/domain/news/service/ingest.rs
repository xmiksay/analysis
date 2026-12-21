//! A feed's batch of new items.

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use sea_orm::{DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::super::repo::{self, NewsModel};
use super::super::{BATCH_IMAGES_MAX, FeedArticle, FeedItem, Ingested};
use crate::domain::kinds::{ArticleSource, ArticleStatus, NewsStatus, SourceRelevance};
use crate::domain::sources;
use crate::error::AppError;
use crate::media::{self, MediaRef};

/// Inserts the feed's new items (one transaction, a few set-based
/// statements): an item known by `(feed, guid)` or by canonical URL —
/// stored, or earlier in this batch, or stored concurrently meanwhile (the
/// insert's `ON CONFLICT DO NOTHING`) — is a duplicate and skipped; a domain
/// whose source is `ignore` is stored `ignored` without an article, every
/// other item `new` with its [`FeedArticle`] (`ok` from the feed, `pending`
/// or `none`; a feed's content with its images as the source says, registered
/// for the items stored). An item that does not fit the columns is skipped,
/// so it cannot fail the batch. A batch whose new items would register more
/// than [`BATCH_IMAGES_MAX`] distinct image URLs stores nothing
/// ([`Ingested::too_many_images`]). No links are stored: the converter makes
/// every link of feed content absolute, so it never links a record.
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
            article_attempts: 0,
            article_attachment: None,
            article_source,
            tags: Vec::new(),
            created_at: now,
            updated_at: now,
        };
        rows.push(n);
    }
    let distinct: HashSet<&str> = images
        .iter()
        .flat_map(|(_, refs)| refs.iter().map(|r| r.url.as_str()))
        .collect();
    if distinct.len() > BATCH_IMAGES_MAX {
        // Dropping the transaction rolls it back: nothing of the batch stays.
        return Ok(Ingested {
            too_many_images: true,
            ..Ingested::default()
        });
    }
    let attempted: Vec<(Uuid, NewsStatus)> = rows.iter().map(|n| (n.id, n.status)).collect();
    let inserted: HashSet<Uuid> = repo::insert_many(&txn, rows).await?.into_iter().collect();
    let refs: Vec<MediaRef> = images
        .into_iter()
        .filter(|(id, _)| inserted.contains(id))
        .flat_map(|(_, refs)| refs)
        .collect();
    // At most `BATCH_IMAGES_MAX` distinct URLs (`register` merges repeats):
    // one statement within the bind limit.
    media::service::register(&txn, space_id, &refs).await?;
    txn.commit().await?;
    let stored = attempted.iter().filter(|(id, _)| inserted.contains(id));
    done.settle(attempted.len(), stored.map(|&(_, status)| status));
    Ok(done)
}
