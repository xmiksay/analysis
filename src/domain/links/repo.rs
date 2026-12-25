//! Data access of `links`: a source's rows replaced, the targets that exist,
//! the backlinks of a target (resolved to their source records), news by
//! canonical URL.

use std::collections::HashSet;

use sea_orm::{ActiveEnum, ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use super::{Backlink, CrossTarget, Source, Target};
use crate::domain::kinds::{LinkFrom, LinkTo};
use crate::repo_util::{Sql, run_key};

/// Inserts `rows` (source, target space — `""` for the own one —, target) in
/// one statement (arrays unnested: any number of rows).
pub async fn insert(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    rows: &[(Source, &str, &Target)],
) -> anyhow::Result<()> {
    if rows.is_empty() {
        return Ok(());
    }
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let fk = q.bind(
        rows.iter()
            .map(|(f, _, _)| f.kind.to_value())
            .collect::<Vec<_>>(),
    );
    let fi = q.bind(rows.iter().map(|(f, _, _)| f.id).collect::<Vec<_>>());
    let ts = q.bind(
        rows.iter()
            .map(|(_, s, _)| s.to_string())
            .collect::<Vec<_>>(),
    );
    let tk = q.bind(
        rows.iter()
            .map(|(_, _, t)| t.kind.to_value())
            .collect::<Vec<_>>(),
    );
    let key = q.bind(
        rows.iter()
            .map(|(_, _, t)| t.key.clone())
            .collect::<Vec<_>>(),
    );
    q.push(&format!(
        "INSERT INTO links (space_id, from_kind, from_id, to_space, to_kind, to_key) \
         SELECT {s}, u.fk, u.fi, u.ts, u.tk, u.key \
         FROM unnest({fk}::text[], {fi}::uuid[], {ts}::text[], {tk}::text[], {key}::text[]) \
           AS u(fk, fi, ts, tk, key)"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

/// Replaces the rows of `from` by links to `targets` and the records of
/// other spaces `cross` (each distinct).
pub async fn replace(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    from: Source,
    targets: &[Target],
    cross: &[CrossTarget],
) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let (s, k, id) = (q.bind(space_id), q.bind(from.kind), q.bind(from.id));
    q.push(&format!(
        "DELETE FROM links WHERE space_id = {s} AND from_kind = {k} AND from_id = {id}"
    ));
    db.execute(q.stmt()).await?;
    let rows: Vec<(Source, &str, &Target)> = targets
        .iter()
        .map(|t| (from, "", t))
        .chain(cross.iter().map(|c| (from, c.space.as_str(), &c.target)))
        .collect();
    insert(db, space_id, &rows).await
}

#[derive(Debug, FromQueryResult)]
struct Found {
    kind: LinkTo,
    key: String,
}

/// Which of `targets` exist in the space now.
pub async fn existing(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    targets: &[Target],
) -> anyhow::Result<HashSet<Target>> {
    if targets.is_empty() {
        return Ok(HashSet::new());
    }
    let keys = |kind: LinkTo| -> Vec<String> {
        targets
            .iter()
            .filter(|t| t.kind == kind)
            .map(|t| t.key.clone())
            .collect()
    };
    let ids = |kind: LinkTo| -> Vec<Uuid> {
        keys(kind)
            .iter()
            .filter_map(|k| Uuid::parse_str(k).ok())
            .collect()
    };
    let news = ids(LinkTo::News);
    let (page_topics, page_slugs): (Vec<String>, Vec<String>) = keys(LinkTo::OverviewPage)
        .iter()
        .filter_map(|k| k.split_once('/'))
        .map(|(t, p)| (t.to_string(), p.to_string()))
        .unzip();
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let (analyses, news, topics) = (
        q.bind(keys(LinkTo::Analysis)),
        q.bind(news),
        q.bind(keys(LinkTo::Topic)),
    );
    let (pt, ps, reviews) = (
        q.bind(page_topics),
        q.bind(page_slugs),
        q.bind(keys(LinkTo::Review)),
    );
    let attachments = q.bind(ids(LinkTo::Attachment));
    let (series, digests) = (q.bind(keys(LinkTo::Series)), q.bind(keys(LinkTo::Digest)));
    let run = run_key("run");
    q.push(&format!(
        "SELECT 'analysis' AS kind, slug AS key FROM analyses \
           WHERE space_id = {s} AND slug = ANY({analyses}::text[]) \
         UNION ALL SELECT 'news', id::text FROM news WHERE space_id = {s} AND id = ANY({news}::uuid[]) \
         UNION ALL SELECT 'topic', slug FROM topics WHERE space_id = {s} AND slug = ANY({topics}::text[]) \
         UNION ALL SELECT 'overview_page', t.slug || '/' || p.slug \
           FROM pages p JOIN topics t ON t.space_id = p.space_id AND t.id = p.topic_id \
           WHERE p.space_id = {s} AND p.kind = 'page' \
             AND (t.slug, p.slug) IN (SELECT * FROM unnest({pt}::text[], {ps}::text[])) \
         UNION ALL SELECT 'review', t.slug \
           FROM pages p JOIN topics t ON t.space_id = p.space_id AND t.id = p.topic_id \
           WHERE p.space_id = {s} AND p.kind = 'review' AND t.slug = ANY({reviews}::text[]) \
         UNION ALL SELECT 'attachment', id::text FROM attachments \
           WHERE space_id = {s} AND id = ANY({attachments}::uuid[]) \
         UNION ALL SELECT 'series', slug FROM series WHERE space_id = {s} AND slug = ANY({series}::text[]) \
         UNION ALL SELECT 'digest', {run} FROM digests WHERE space_id = {s} \
           AND run IN (SELECT k::timestamptz FROM unnest({digests}::text[]) AS k)"
    ));
    let found: Vec<Found> = q.all(db).await?;
    Ok(found
        .into_iter()
        .map(|f| Target::new(f.kind, f.key))
        .collect())
}

#[derive(Debug, FromQueryResult)]
struct BacklinkRow {
    kind: LinkFrom,
    key: String,
    title: String,
    total: i64,
}

/// The records linking to `target` (not `me`), resolved to their key and
/// title: by kind, title, key, at most `limit`; and their number.
pub async fn backlinks(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    target: &Target,
    me: Option<Source>,
    limit: u64,
) -> anyhow::Result<(Vec<Backlink>, u64)> {
    let mut q = Sql::new("");
    let (s, tk, key) = (
        q.bind(space_id),
        q.bind(target.kind),
        q.bind(target.key.clone()),
    );
    let mut cond =
        format!("l.space_id = {s} AND l.to_space = '' AND l.to_kind = {tk} AND l.to_key = {key}");
    if let Some(me) = me {
        let (k, id) = (q.bind(me.kind), q.bind(me.id));
        cond += &format!(" AND NOT (l.from_kind = {k} AND l.from_id = {id})");
    }
    // Every row has its source: the generated per-kind columns cascade from it.
    let run = run_key("d.run");
    q.push(&format!(
        "SELECT l.from_kind AS kind, \
           CASE l.from_kind WHEN 'analysis' THEN a.slug WHEN 'news' THEN n.id::text \
             WHEN 'attachment' THEN f.id::text WHEN 'digest' THEN {run} \
             WHEN 'overview_page' THEN t.slug || '/' || p.slug ELSE t.slug END AS key, \
           CASE l.from_kind WHEN 'analysis' THEN a.title WHEN 'news' THEN n.title \
             WHEN 'attachment' THEN f.title WHEN 'digest' THEN d.title \
             WHEN 'overview_page' THEN p.title ELSE t.title END AS title, \
           count(*) OVER () AS total \
         FROM links l \
         LEFT JOIN analyses a ON a.space_id = l.space_id AND a.id = l.analysis_id \
         LEFT JOIN news n ON n.space_id = l.space_id AND n.id = l.news_id \
         LEFT JOIN pages p ON p.space_id = l.space_id AND p.id = l.page_id \
         LEFT JOIN topics t ON t.space_id = p.space_id AND t.id = p.topic_id \
         LEFT JOIN attachments f ON f.space_id = l.space_id AND f.id = l.attachment_id \
         LEFT JOIN digests d ON d.space_id = l.space_id AND d.id = l.digest_id \
         WHERE {cond} ORDER BY kind, title, key"
    ));
    q.paginate(limit, 0);
    let rows: Vec<BacklinkRow> = q.all(db).await?;
    let total = rows
        .first()
        .map_or(0, |r| u64::try_from(r.total).unwrap_or_default());
    let items = rows
        .into_iter()
        .map(|r| Backlink {
            kind: r.kind,
            key: r.key,
            title: r.title,
        })
        .collect();
    Ok((items, total))
}

/// `(canonical_url, id, title)` of the space's news of these canonical URLs
/// (not `except`).
pub async fn news_by_canonical(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    urls: Vec<String>,
    except: Option<Uuid>,
) -> anyhow::Result<Vec<(String, Uuid, String)>> {
    #[derive(Debug, FromQueryResult)]
    struct Row {
        canonical_url: String,
        id: Uuid,
        title: String,
    }
    if urls.is_empty() {
        return Ok(Vec::new());
    }
    let mut q = Sql::new("");
    let (s, urls) = (q.bind(space_id), q.bind(urls));
    let mut cond = format!("space_id = {s} AND canonical_url = ANY({urls}::text[])");
    if let Some(id) = except {
        cond += &format!(" AND id <> {}", q.bind(id));
    }
    q.push(&format!(
        "SELECT canonical_url, id, title FROM news WHERE {cond}"
    ));
    let rows: Vec<Row> = q.all(db).await?;
    Ok(rows
        .into_iter()
        .map(|r| (r.canonical_url, r.id, r.title))
        .collect())
}
