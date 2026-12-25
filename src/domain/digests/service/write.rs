//! The digest upsert (a merge by `run`) and delete, each in one transaction.
//!
//! Locks: the digest row by key — an existing one `FOR NO KEY UPDATE`, a new
//! one inserted `ON CONFLICT DO NOTHING` (a concurrent create of the same run
//! waits for it, then updates the row it made) — then its link rows. The
//! markets snapshot is read once before the transaction (no lock held while
//! it runs). The link targets are keys, not foreign keys: they are checked
//! at the write and not locked (a target deleted later stays listed without
//! its title).

use std::collections::{HashMap, HashSet};

use chrono::Utc;
use sea_orm::{ConnectionTrait, DatabaseConnection, TransactionTrait};
use uuid::Uuid;

use super::{link_targets, page_row, stored_pages};
use crate::domain::UPSERT_ATTEMPTS;
use crate::domain::digests::input::{self, PageRef};
use crate::domain::digests::repo::{self, DigestModel};
use crate::domain::digests::{ANALYSES_MAX, DigestInput, SERIES_MAX, StoredPage, parse_run};
use crate::domain::kinds::{LinkFrom, LinkTo};
use crate::domain::links::{self, Source};
use crate::domain::series::service::snapshot as snapshots;
use crate::domain::series::snapshot::SeriesSnapshotQuery;
use crate::domain::series::snapshot_cache::SnapshotCache;
use crate::domain::tags::Warning;
use crate::error::AppError;
use crate::patch::Patch;
use crate::sharing::read::media;

/// The pages sent, each found in the space with the version it names (the
/// current one when omitted), each page once; else 422 `pages[i]` /
/// `pages[i].version_id` `unknown`, `pages[i]` `invalid` (two versions).
async fn check_pages(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    refs: Vec<PageRef>,
) -> Result<Vec<StoredPage>, AppError> {
    let keys: Vec<(String, Option<String>)> = refs
        .iter()
        .map(|r| (r.topic.clone(), r.page.clone()))
        .collect();
    let rows = repo::pages(db, space_id, &keys).await?;
    let sent = refs.iter().filter_map(|r| r.version_id).collect();
    let versions: HashMap<Uuid, Uuid> = repo::versions(db, space_id, sent)
        .await?
        .into_iter()
        .map(|v| (v.id, v.page_id))
        .collect();
    let resolved = refs
        .into_iter()
        .map(|r| {
            let i = r.index;
            let row = page_row(&rows, &r.topic, r.page.as_deref())
                .ok_or_else(|| AppError::field(&format!("pages[{i}]"), "unknown"))?;
            let version_id = match r.version_id {
                None => row.version_id,
                Some(v) if versions.get(&v) == Some(&row.page_id) => v,
                Some(_) => {
                    return Err(AppError::field(
                        &format!("pages[{i}].version_id"),
                        "unknown",
                    ));
                }
            };
            let page = StoredPage {
                topic: r.topic,
                page: r.page,
                version_id,
            };
            Ok((i, page))
        })
        .collect::<Result<Vec<_>, AppError>>()?;
    input::distinct_pages(resolved)
}

/// `slugs` all among `found`; else 422 `{field}[i]` `unknown` (`i` as sent).
fn check_slugs(
    field: &str,
    sent: &Patch<Vec<String>>,
    slugs: &[String],
    found: &HashSet<String>,
) -> Result<(), AppError> {
    let Some(missing) = slugs.iter().find(|s| !found.contains(*s)) else {
        return Ok(());
    };
    let i = match sent {
        Patch::Value(raw) => raw.iter().position(|r| r.trim() == missing),
        _ => None,
    };
    Err(AppError::field(
        &format!("{field}[{}]", i.unwrap_or_default()),
        "unknown",
    ))
}

/// The link lists of a write: those sent, checked (`None`: omitted).
struct Sent {
    pages: Option<Vec<StoredPage>>,
    analyses: Option<Vec<String>>,
    series: Option<Vec<String>>,
}

async fn check(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    input: &DigestInput,
) -> Result<Sent, AppError> {
    let pages = match input::pages(&input.pages)? {
        Some(refs) => Some(check_pages(db, space_id, refs).await?),
        None => None,
    };
    let analyses = input::slugs("analyses", ANALYSES_MAX, &input.analyses)?;
    let series = input::slugs("series", SERIES_MAX, &input.series)?;
    let targets = link_targets(
        &[],
        analyses.as_deref().unwrap_or_default(),
        series.as_deref().unwrap_or_default(),
    );
    // One statement for both lists (none when both are empty or omitted).
    let found = links::repo::existing(db, space_id, &targets).await?;
    let keys = |kind: LinkTo| -> HashSet<String> {
        found
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| t.key.clone())
            .collect()
    };
    if let Some(a) = &analyses {
        check_slugs("analyses", &input.analyses, a, &keys(LinkTo::Analysis))?;
    }
    if let Some(s) = &series {
        check_slugs("series", &input.series, s, &keys(LinkTo::Series))?;
    }
    Ok(Sent {
        pages,
        analyses,
        series,
    })
}

/// What the texts show of the space (`digests.refs`: the shared image and
/// chart checks look it up instead of scanning bodies).
fn refs(summary: &str, body: &str) -> Vec<String> {
    let mut out = media::references(summary);
    for r in media::references(body) {
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

fn json(v: &impl serde::Serialize) -> Result<serde_json::Value, AppError> {
    serde_json::to_value(v).map_err(|e| AppError::Internal(e.into()))
}

/// Creates the digest of `run` or changes the fields and link lists sent
/// (merged over the stored digest); either way the markets table is frozen
/// anew from the pinned series. `true` when created, and the warnings (links
/// of the texts that do not resolve).
pub async fn upsert(
    db: &DatabaseConnection,
    cache: &SnapshotCache,
    space_id: Uuid,
    run: &str,
    input: DigestInput,
) -> Result<(DigestModel, bool, Vec<Warning>), AppError> {
    let run = parse_run(run).ok_or_else(|| AppError::field("run", "invalid"))?;
    let pinned = SeriesSnapshotQuery {
        pinned: Some(true),
        spark: Some(true),
        ..SeriesSnapshotQuery::default()
    };
    // Once, before the transaction: no lock or second connection is held
    // while it runs. A concurrent write of the same run may so store a table
    // a few seconds older than the one before it (accepted).
    let markets = json(&*snapshots::snapshot(db, cache, space_id, &pinned).await?)?;
    let txn = db.begin().await?;
    let sent = check(&txn, space_id, &input).await?;
    for _ in 0..UPSERT_ATTEMPTS {
        let current = repo::find_for_update(&txn, space_id, run).await?;
        let fields = input.merge(current.as_ref())?;
        let pages = match (&sent.pages, &current) {
            (Some(p), _) => p.clone(),
            (None, Some(c)) => stored_pages(c)?,
            (None, None) => Vec::new(),
        };
        let keep = |sent: &Option<Vec<String>>, stored: Option<&Vec<String>>| {
            sent.clone().or_else(|| stored.cloned()).unwrap_or_default()
        };
        let analyses = keep(&sent.analyses, current.as_ref().map(|c| &c.analyses));
        let series = keep(&sent.series, current.as_ref().map(|c| &c.series));
        let now = Utc::now();
        let next = DigestModel {
            id: current.as_ref().map_or_else(Uuid::new_v4, |c| c.id),
            space_id,
            run,
            refs: refs(&fields.summary, &fields.body),
            title: fields.title,
            summary: fields.summary,
            body: fields.body,
            pages: json(&pages)?,
            analyses,
            series,
            markets: markets.clone(),
            created_at: now,
            updated_at: now,
        };
        let (saved, created) = match current {
            Some(c) => (repo::update(&txn, c, next).await?, false),
            // `None`: inserted concurrently meanwhile; the next round updates it.
            None => match repo::insert_new(&txn, next).await? {
                Some(d) => (d, true),
                None => continue,
            },
        };
        // Last in the lock order: the digest's link rows.
        let from = Source {
            kind: LinkFrom::Digest,
            id: saved.id,
        };
        let texts = [("summary", saved.summary.as_str()), ("body", &saved.body)];
        let extra = link_targets(&pages, &saved.analyses, &saved.series);
        let warnings = links::service::replace_with(&txn, space_id, from, &texts, &extra).await?;
        txn.commit().await?;
        return Ok((saved, created, warnings));
    }
    Err(AppError::Conflict("conflict"))
}

/// Deletes the digest of a path's run (its link rows cascade); else 404.
pub async fn delete(db: &DatabaseConnection, space_id: Uuid, run: &str) -> Result<(), AppError> {
    let run = parse_run(run).ok_or(AppError::NotFound)?;
    if repo::delete(db, space_id, run).await? == 0 {
        return Err(AppError::NotFound);
    }
    Ok(())
}
