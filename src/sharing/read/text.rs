//! A publisher's text made readable outside its space: its links to news
//! become the items' original URLs, to attachments and reviews plain text,
//! to its topics / pages / analyses / digests the reader's `/@{space}/…` or the web's
//! `/p/{space}/…` form; links to other spaces (`/@{space}/…`) resolve with
//! the reader's permission. Images of its attachments and media point to
//! the routes that serve them for this context only.

use std::collections::{HashMap, HashSet};

use sea_orm::ConnectionTrait;
use uuid::Uuid;

use super::Style;
use crate::domain::kinds::LinkTo;
use crate::domain::links::extract::{Href, classify, extract};
use crate::domain::links::{CrossLink, CrossTarget, Target};
use crate::error::AppError;
use crate::shares::snapshot::{ImageRef, public_link, record_image, safe_url};
use crate::sharing::repo::content;
use crate::sharing::rewrite::{Action, rewrite};
use crate::sharing::scope::{self, Publisher, ReadScope};

/// Where each cross-space link of a text leads for the reader (`None`: it may
/// not open it).
type Resolved = HashMap<CrossTarget, Option<String>>;

/// Resolves `cross` for a space reading as `scope` (its own records, those of
/// the spaces it follows): the path to open each, or `None`.
async fn for_reader(
    db: &impl ConnectionTrait,
    scope: &ReadScope,
    cross: &[CrossTarget],
) -> Result<Resolved, AppError> {
    let mut out = Resolved::new();
    for (space, targets) in by_space(cross) {
        let found: HashSet<Target> = if space == scope.own_slug() {
            crate::domain::links::repo::existing(db, scope.own(), &targets).await?
        } else if let Some(p) = scope.find(&space) {
            content::visible(db, p.id(), &targets).await?
        } else {
            HashSet::new()
        };
        for t in targets {
            let dest = found.contains(&t).then(|| {
                if space == scope.own_slug() {
                    t.path()
                } else {
                    format!("/@{space}{}", t.path())
                }
            });
            out.insert(
                CrossTarget {
                    space: space.clone(),
                    target: t,
                },
                dest,
            );
        }
    }
    Ok(out)
}

/// Resolves `cross` for the public web: records of public spaces only.
async fn for_web(db: &impl ConnectionTrait, cross: &[CrossTarget]) -> Result<Resolved, AppError> {
    let mut out = Resolved::new();
    for (space, targets) in by_space(cross) {
        let found = match scope::public(db, &space).await {
            Ok(p) => content::visible(db, p.id(), &targets).await?,
            Err(AppError::NotFound) => HashSet::new(),
            Err(e) => return Err(e),
        };
        for t in targets {
            let dest = found
                .contains(&t)
                .then(|| format!("/p/{space}{}", t.path()));
            out.insert(
                CrossTarget {
                    space: space.clone(),
                    target: t,
                },
                dest,
            );
        }
    }
    Ok(out)
}

fn by_space(cross: &[CrossTarget]) -> Vec<(String, Vec<Target>)> {
    let mut out: Vec<(String, Vec<Target>)> = Vec::new();
    for c in cross {
        match out.iter_mut().find(|(s, _)| *s == c.space) {
            Some((_, ts)) => ts.push(c.target.clone()),
            None => out.push((c.space.clone(), vec![c.target.clone()])),
        }
    }
    out
}

fn report(cross: &[CrossTarget], resolved: &Resolved) -> Vec<CrossLink> {
    cross
        .iter()
        .map(|c| CrossLink {
            path: c.path(),
            space: c.space.clone(),
            kind: c.target.kind,
            key: c.target.key.clone(),
            available: resolved.get(c).is_some_and(Option::is_some),
        })
        .collect()
}

/// The cross-space links of `texts` (the own space's records) and whether
/// space `own` may open each now.
pub async fn cross_links(
    db: &impl ConnectionTrait,
    own: Uuid,
    texts: &[&str],
) -> Result<Vec<CrossLink>, AppError> {
    let mut seen = HashSet::new();
    let cross: Vec<CrossTarget> = texts
        .iter()
        .flat_map(|t| extract(t).cross)
        .filter(|c| seen.insert(c.clone()))
        .collect();
    if cross.is_empty() {
        return Ok(Vec::new());
    }
    let scope = ReadScope::load(db, own).await?;
    let resolved = for_reader(db, &scope, &cross).await?;
    Ok(report(&cross, &resolved))
}

/// A text of publisher `p` made readable in `style`, and its cross-space
/// links with whether the reader may open them.
pub async fn shared(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    md: &str,
) -> Result<(String, Vec<CrossLink>), AppError> {
    Ok(shared_all(db, p, style, &[md])
        .await?
        .pop()
        .unwrap_or_default())
}

/// [`shared`] for each of `mds` (a page of a list), with one news lookup and
/// one cross-link resolution for all of them.
pub async fn shared_all(
    db: &impl ConnectionTrait,
    p: &Publisher,
    style: &Style<'_>,
    mds: &[&str],
) -> Result<Vec<(String, Vec<CrossLink>)>, AppError> {
    let found: Vec<_> = mds.iter().map(|md| extract(md)).collect();
    let news: Vec<Uuid> = found
        .iter()
        .flat_map(|f| &f.internal)
        .filter(|t| t.kind == LinkTo::News)
        .filter_map(|t| Uuid::parse_str(&t.key).ok())
        .collect();
    let urls = content::news_urls(db, p.id(), &news).await?;
    let mut seen = HashSet::new();
    let cross: Vec<CrossTarget> = found
        .iter()
        .flat_map(|f| f.cross.iter().cloned())
        .filter(|c| seen.insert(c.clone()))
        .collect();
    let resolved = match style {
        Style::Reader(scope) => for_reader(db, scope, &cross).await?,
        Style::Web => for_web(db, &cross).await?,
    };
    let (links, images) = match style {
        Style::Reader(_) => (
            format!("/@{}", p.slug()),
            format!("/api/shared/{}", p.slug()),
        ),
        Style::Web => (format!("/p/{}", p.slug()), format!("/p/{}", p.slug())),
    };
    let reader = matches!(style, Style::Reader(_));
    let link = |dest: &str| match classify(dest) {
        Href::Internal(t) => match t.kind {
            LinkTo::Analysis | LinkTo::Topic | LinkTo::OverviewPage | LinkTo::Digest => {
                Action::Dest(format!("{links}{}", t.path()))
            }
            LinkTo::News => Uuid::parse_str(&t.key)
                .ok()
                .and_then(|id| urls.get(&id))
                .and_then(|u| safe_url(u))
                .map_or(Action::Text, Action::Dest),
            LinkTo::Review | LinkTo::Attachment | LinkTo::Series => Action::Text,
        },
        Href::Cross(c) => match resolved.get(&c) {
            Some(Some(d)) => Action::Dest(d.clone()),
            // The reader's UI marks it unavailable (`cross_links`).
            _ if reader => Action::Keep,
            _ => Action::Text,
        },
        Href::External(_) => Action::Keep,
        Href::Other if public_link(dest) => Action::Keep,
        Href::Malformed(_) | Href::Other => Action::Text,
    };
    let image = |src: &str| match record_image(src) {
        Some(ImageRef::Media(key)) => Action::Dest(format!("{images}/media/{key}")),
        Some(ImageRef::Figure { attachment, sha256 }) => {
            Action::Dest(format!("{images}/figures/{attachment}/{sha256}"))
        }
        _ => Action::Text,
    };
    Ok(mds
        .iter()
        .zip(&found)
        .map(|(md, f)| (rewrite(md, &link, &image), report(&f.cross, &resolved)))
        .collect())
}
