//! Writing a record's links (in its write's transaction, after the record's
//! row: the row lock its write holds orders concurrent replacements) and the
//! link fields of the detail views.

use std::collections::{HashMap, HashSet};

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::extract::{Extracted, extract};
use super::{
    BACKLINKS_MAX, Backlink, CrossTarget, LINKED_URLS_MAX, LinkInfo, LinkedNews, Source, Target,
    repo,
};
use crate::domain::kinds::LinkFrom;
use crate::domain::tags::Warning;
use crate::domain::urls;
use crate::error::AppError;

/// The distinct internal targets of `texts`, in text order.
fn targets<'a>(texts: impl IntoIterator<Item = &'a Extracted>) -> Vec<Target> {
    let mut seen: HashSet<&Target> = HashSet::new();
    texts
        .into_iter()
        .flat_map(|e| &e.internal)
        .filter(|t| seen.insert(t))
        .cloned()
        .collect()
}

/// Replaces the links of `from` by those of its texts (`(field, markdown)`)
/// when they `changed` (else the stored ones are theirs already); a
/// [`Warning::link_unknown`] per field and link that does not resolve now (a
/// malformed record path, a target missing in the space, a record of another
/// space the space cannot read: still stored).
pub async fn replace(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    from: Source,
    texts: &[(&str, &str)],
    changed: bool,
) -> Result<Vec<Warning>, AppError> {
    replace_all(txn, space_id, from, texts, &[], changed).await
}

/// [`replace`] (always) with `extra` targets beside those of the texts: a
/// digest's structured links, checked by its write (no warnings for them).
pub async fn replace_with(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    from: Source,
    texts: &[(&str, &str)],
    extra: &[Target],
) -> Result<Vec<Warning>, AppError> {
    replace_all(txn, space_id, from, texts, extra, true).await
}

async fn replace_all(
    txn: &impl ConnectionTrait,
    space_id: Uuid,
    from: Source,
    texts: &[(&str, &str)],
    extra: &[Target],
    changed: bool,
) -> Result<Vec<Warning>, AppError> {
    let found: Vec<(&str, Extracted)> = texts.iter().map(|(f, md)| (*f, extract(md))).collect();
    let all = targets(found.iter().map(|(_, e)| e));
    let mut seen: HashSet<&CrossTarget> = HashSet::new();
    let cross: Vec<CrossTarget> = found
        .iter()
        .flat_map(|(_, e)| &e.cross)
        .filter(|c| seen.insert(c))
        .cloned()
        .collect();
    let known = repo::existing(txn, space_id, &all).await?;
    if changed {
        let (own, other) = own_space(txn, space_id, &cross).await?;
        let mut stored = all.clone();
        let mut seen: HashSet<Target> = all.iter().cloned().collect();
        for t in own.into_iter().chain(extra.iter().cloned()) {
            if seen.insert(t.clone()) {
                stored.push(t);
            }
        }
        repo::replace(txn, space_id, from, &stored, &other).await?;
    }
    let texts: Vec<&str> = texts.iter().map(|(_, md)| *md).collect();
    let unavailable: HashSet<String> =
        crate::sharing::read::text::cross_links(txn, space_id, &texts)
            .await?
            .into_iter()
            .filter(|c| !c.available)
            .map(|c| c.path)
            .collect();
    let mut warnings = Vec::new();
    for (field, e) in &found {
        let unknown = e.internal.iter().filter(|t| !known.contains(t));
        let cross = e.cross.iter().map(CrossTarget::path);
        let paths = unknown
            .map(Target::path)
            .chain(cross.filter(|p| unavailable.contains(p)))
            .chain(e.malformed.iter().cloned());
        warnings.extend(paths.map(|p| Warning::link_unknown(field, &p)));
    }
    Ok(warnings)
}

/// `cross` split into links to the own space's records (`/@{own slug}/…`,
/// stored as internal links so they count as backlinks) and the others.
async fn own_space(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    cross: &[CrossTarget],
) -> Result<(Vec<Target>, Vec<CrossTarget>), AppError> {
    if cross.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let slug = crate::space::service::load(db, space_id).await?.slug;
    let (own, other): (Vec<CrossTarget>, Vec<CrossTarget>) =
        cross.iter().cloned().partition(|c| c.space == slug);
    Ok((own.into_iter().map(|c| c.target).collect(), other))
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
    let mut seen: HashSet<String> = HashSet::new();
    let raw: Vec<String> = texts
        .iter()
        .flat_map(|md| extract(md).external)
        .filter(|u| seen.insert(u.clone()))
        .collect();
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
    let cross_links = crate::sharing::read::text::cross_links(db, space_id, texts).await?;
    Ok(LinkInfo {
        backlinks,
        backlinks_total,
        linked_news,
        cross_links,
    })
}
