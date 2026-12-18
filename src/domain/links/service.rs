//! Writing a record's links (in its write's transaction, after the record's
//! row: the row lock its write holds orders concurrent replacements) and the
//! link fields of the detail views.

use std::collections::{HashMap, HashSet};

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::extract::{Extracted, extract};
use super::{BACKLINKS_MAX, Backlink, LINKED_URLS_MAX, LinkInfo, LinkedNews, Source, Target, repo};
use crate::domain::kinds::LinkFrom;
use crate::domain::tags::Warning;
use crate::domain::urls;
use crate::error::AppError;

/// The distinct internal targets of `texts`, in text order.
fn targets<'a>(texts: impl IntoIterator<Item = &'a Extracted>) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    for t in texts.into_iter().flat_map(|e| &e.internal) {
        if !out.contains(t) {
            out.push(t.clone());
        }
    }
    out
}

/// Replaces the links of `from` by those of its texts (`(field, markdown)`);
/// a [`Warning::link_unknown`] per field and link that does not resolve now
/// (a malformed record path, or a target missing in the space: still stored).
pub async fn replace(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    from: Source,
    texts: &[(&str, &str)],
) -> Result<Vec<Warning>, AppError> {
    let found: Vec<(&str, Extracted)> = texts.iter().map(|(f, md)| (*f, extract(md))).collect();
    let all = targets(found.iter().map(|(_, e)| e));
    let known = repo::existing(txn, space_id, &all).await?;
    repo::replace(txn, space_id, from, &all).await?;
    let mut warnings = Vec::new();
    for (field, e) in &found {
        let unknown = e.internal.iter().filter(|t| !known.contains(t));
        let paths = unknown.map(Target::path).chain(e.malformed.iter().cloned());
        warnings.extend(paths.map(|p| Warning::link_unknown(field, &p)));
    }
    Ok(warnings)
}

/// The distinct internal targets of `texts` (a record's markdown).
pub fn targets_of(texts: &[&str]) -> Vec<Target> {
    let found: Vec<Extracted> = texts.iter().map(|md| extract(md)).collect();
    targets(&found)
}

/// Stores the links of new records (no rows yet, no warnings): a feed's batch.
pub async fn insert_new(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    records: Vec<(Source, Vec<Target>)>,
) -> Result<(), AppError> {
    let rows: Vec<(Source, Target)> = records
        .into_iter()
        .flat_map(|(from, targets)| targets.into_iter().map(move |t| (from, t)))
        .collect();
    Ok(repo::insert(txn, space_id, &rows).await?)
}

/// The records linking to `target` (not `me`): at most [`BACKLINKS_MAX`],
/// and their number.
pub async fn backlinks(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    target: &Target,
    me: Option<Source>,
) -> Result<(Vec<Backlink>, u64), AppError> {
    Ok(repo::backlinks(db, space_id, target, me, BACKLINKS_MAX).await?)
}

/// The external URLs of `texts` that are stored news of the space (not
/// `except`), in text order; the first [`LINKED_URLS_MAX`] distinct canonical
/// URLs are looked up, in one query.
pub async fn linked_news(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    texts: &[&str],
    except: Option<Uuid>,
) -> Result<Vec<LinkedNews>, AppError> {
    let mut raw: Vec<String> = Vec::new();
    for e in texts.iter().map(|md| extract(md)) {
        for u in e.external {
            if !raw.contains(&u) {
                raw.push(u);
            }
        }
    }
    let mut lookup: HashSet<String> = HashSet::new();
    let pairs: Vec<(String, String)> = raw
        .into_iter()
        .filter_map(|u| {
            let (canonical, _) = urls::canonical_url(&u)?;
            if !lookup.contains(&canonical) {
                if lookup.len() >= LINKED_URLS_MAX {
                    return None;
                }
                lookup.insert(canonical.clone());
            }
            Some((u, canonical))
        })
        .collect();
    let news: HashMap<String, (Uuid, String)> =
        repo::news_by_canonical(db, space_id, lookup.into_iter().collect(), except)
            .await?
            .into_iter()
            .map(|(c, id, title)| (c, (id, title)))
            .collect();
    Ok(pairs
        .into_iter()
        .filter_map(|(url, c)| {
            let (id, title) = news.get(&c)?.clone();
            Some(LinkedNews { url, id, title })
        })
        .collect())
}

/// The link fields of a record's view: the backlinks of `target` and the
/// news its `texts` link.
pub async fn info(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    target: &Target,
    me: Source,
    texts: &[&str],
) -> Result<LinkInfo, AppError> {
    let (backlinks, backlinks_total) = backlinks(db, space_id, target, Some(me)).await?;
    let except = (me.kind == LinkFrom::News).then_some(me.id);
    let linked_news = linked_news(db, space_id, texts, except).await?;
    Ok(LinkInfo {
        backlinks,
        backlinks_total,
        linked_news,
    })
}
