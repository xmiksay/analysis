//! Data access of the trust between spaces: grants, follows, the public
//! spaces; [`content`]: what a publisher shares (its visible records, the
//! texts an image or chart must come from, its news URLs, the sitemap);
//! [`news`]: the news it shares (phase 15).

pub mod content;
pub mod news;

use chrono::{DateTime, Utc};
use sea_orm::{ConnectionTrait, FromQueryResult};
use uuid::Uuid;

use crate::repo_util::Sql;
use crate::space::visibility::Visibility;

/// Locks the spaces rows `ids` (`FOR NO KEY UPDATE`) in id order, one
/// statement: a follow holds both its spaces, so two follows in opposite
/// directions take them in one order. Returns the ids found.
pub async fn lock_spaces(db: &impl ConnectionTrait, ids: &[Uuid]) -> anyhow::Result<Vec<Uuid>> {
    #[derive(FromQueryResult)]
    struct Row {
        id: Uuid,
    }
    let mut q = Sql::new("");
    let ids = q.bind(ids.to_vec());
    q.push(&format!(
        "SELECT id FROM spaces WHERE id = ANY({ids}::uuid[]) ORDER BY id FOR NO KEY UPDATE"
    ));
    let rows: Vec<Row> = q.all(db).await?;
    Ok(rows.into_iter().map(|r| r.id).collect())
}

/// A space on the other side of a grant or follow.
#[derive(Clone, Debug, FromQueryResult)]
pub struct PeerRow {
    pub id: Uuid,
    pub slug: String,
    pub name: String,
    pub description: String,
    pub visibility: Visibility,
    pub indexable: bool,
    pub share_news: bool,
    /// When the grant / follow was made (the directory: the space's creation).
    pub created_at: DateTime<Utc>,
    /// A grant exists (follows: publisher → reader; grants: whether followed).
    pub flag: bool,
}

const PEER: &str = "s.id, s.slug, s.name, s.description, s.visibility, s.indexable, s.share_news";

/// The publisher's grants: each reader, and whether it follows.
pub async fn grants(db: &impl ConnectionTrait, publisher: Uuid) -> anyhow::Result<Vec<PeerRow>> {
    let mut q = Sql::new("");
    let p = q.bind(publisher);
    q.push(&format!(
        "SELECT {PEER}, g.created_at, EXISTS (SELECT 1 FROM space_follows f \
           WHERE f.reader_space_id = g.reader_space_id AND f.publisher_space_id = {p}) AS flag \
         FROM space_grants g JOIN spaces s ON s.id = g.reader_space_id \
         WHERE g.publisher_space_id = {p} ORDER BY s.slug"
    ));
    q.all(db).await
}

pub async fn grant_count(db: &impl ConnectionTrait, publisher: Uuid) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let p = q.bind(publisher);
    q.push(&format!(
        "SELECT count(*) FROM space_grants WHERE publisher_space_id = {p}"
    ));
    q.count(db).await
}

/// Inserts the grant unless it exists; `true` when inserted.
pub async fn insert_grant(
    db: &impl ConnectionTrait,
    publisher: Uuid,
    reader: Uuid,
    by: Option<Uuid>,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (p, r, b) = (q.bind(publisher), q.bind(reader), q.bind(by));
    q.push(&format!(
        "INSERT INTO space_grants (publisher_space_id, reader_space_id, created_by) \
         VALUES ({p}, {r}, {b}) ON CONFLICT DO NOTHING"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() > 0)
}

/// Deletes the grant; `true` when there was one.
pub async fn delete_grant(
    db: &impl ConnectionTrait,
    publisher: Uuid,
    reader: Uuid,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (p, r) = (q.bind(publisher), q.bind(reader));
    q.push(&format!(
        "DELETE FROM space_grants WHERE publisher_space_id = {p} AND reader_space_id = {r}"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() > 0)
}

pub async fn has_grant(
    db: &impl ConnectionTrait,
    publisher: Uuid,
    reader: Uuid,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (p, r) = (q.bind(publisher), q.bind(reader));
    q.push(&format!(
        "SELECT count(*) FROM space_grants WHERE publisher_space_id = {p} AND reader_space_id = {r}"
    ));
    Ok(q.count(db).await? > 0)
}

/// The grants to `reader` it does not follow yet (its offers).
pub async fn offers(db: &impl ConnectionTrait, reader: Uuid) -> anyhow::Result<Vec<PeerRow>> {
    let mut q = Sql::new("");
    let r = q.bind(reader);
    q.push(&format!(
        "SELECT {PEER}, g.created_at, true AS flag \
         FROM space_grants g JOIN spaces s ON s.id = g.publisher_space_id \
         WHERE g.reader_space_id = {r} AND NOT EXISTS (SELECT 1 FROM space_follows f \
           WHERE f.reader_space_id = {r} AND f.publisher_space_id = g.publisher_space_id) \
         ORDER BY s.slug"
    ));
    q.all(db).await
}

/// The public spaces (but `except`); `flag`: `except` follows it.
pub async fn public_spaces(
    db: &impl ConnectionTrait,
    except: Option<Uuid>,
) -> anyhow::Result<Vec<PeerRow>> {
    let mut q = Sql::new("");
    let me = q.bind(except);
    q.push(&format!(
        "SELECT {PEER}, s.created_at, EXISTS (SELECT 1 FROM space_follows f \
           WHERE f.reader_space_id = {me} AND f.publisher_space_id = s.id) AS flag \
         FROM spaces s WHERE s.visibility = 'public' AND s.id IS DISTINCT FROM {me} \
         ORDER BY s.name, s.slug"
    ));
    q.all(db).await
}

/// The still valid follows (a grant or a public publisher) between the
/// `side` spaces and the given space: `reader`'s publishers, or a
/// publisher's readers. `flag`: a grant exists.
async fn follows(
    db: &impl ConnectionTrait,
    space: Uuid,
    of_reader: bool,
) -> anyhow::Result<Vec<PeerRow>> {
    let mut q = Sql::new("");
    let me = q.bind(space);
    let (mine, other) = if of_reader {
        ("reader_space_id", "publisher_space_id")
    } else {
        ("publisher_space_id", "reader_space_id")
    };
    q.push(&format!(
        "SELECT {PEER}, f.created_at, g.publisher_space_id IS NOT NULL AS flag \
         FROM space_follows f JOIN spaces s ON s.id = f.{other} \
         JOIN spaces p ON p.id = f.publisher_space_id \
         LEFT JOIN space_grants g ON g.publisher_space_id = f.publisher_space_id \
           AND g.reader_space_id = f.reader_space_id \
         WHERE f.{mine} = {me} \
           AND (g.publisher_space_id IS NOT NULL OR p.visibility = 'public') \
         ORDER BY s.slug"
    ));
    q.all(db).await
}

/// The publishers `reader` follows (valid follows only).
pub async fn followed(db: &impl ConnectionTrait, reader: Uuid) -> anyhow::Result<Vec<PeerRow>> {
    follows(db, reader, true).await
}

/// The spaces that follow `publisher` (valid follows only).
pub async fn followers(db: &impl ConnectionTrait, publisher: Uuid) -> anyhow::Result<Vec<PeerRow>> {
    follows(db, publisher, false).await
}

pub async fn follow_count(db: &impl ConnectionTrait, reader: Uuid) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let r = q.bind(reader);
    q.push(&format!(
        "SELECT count(*) FROM space_follows WHERE reader_space_id = {r}"
    ));
    q.count(db).await
}

/// Inserts the follow unless it exists; `true` when inserted.
pub async fn insert_follow(
    db: &impl ConnectionTrait,
    reader: Uuid,
    publisher: Uuid,
    by: Option<Uuid>,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (r, p, b) = (q.bind(reader), q.bind(publisher), q.bind(by));
    q.push(&format!(
        "INSERT INTO space_follows (reader_space_id, publisher_space_id, created_by) \
         VALUES ({r}, {p}, {b}) ON CONFLICT DO NOTHING"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() > 0)
}

/// Deletes the follow; `true` when there was one.
pub async fn delete_follow(
    db: &impl ConnectionTrait,
    reader: Uuid,
    publisher: Uuid,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (r, p) = (q.bind(reader), q.bind(publisher));
    q.push(&format!(
        "DELETE FROM space_follows WHERE reader_space_id = {r} AND publisher_space_id = {p}"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() > 0)
}

/// Deletes the follows of `publisher` that no grant backs (it turned
/// private); their number.
pub async fn delete_ungranted_follows(
    db: &impl ConnectionTrait,
    publisher: Uuid,
) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let p = q.bind(publisher);
    q.push(&format!(
        "DELETE FROM space_follows f WHERE f.publisher_space_id = {p} AND NOT EXISTS \
           (SELECT 1 FROM space_grants g WHERE g.publisher_space_id = {p} \
            AND g.reader_space_id = f.reader_space_id)"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected())
}
