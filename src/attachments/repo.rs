//! Data access of `attachments` and `attachment_figures`: lookups and row
//! locks, the writes, the list, and the extraction queue (claims under a
//! lease, `FOR UPDATE SKIP LOCKED`, fair across spaces like the article
//! claims; results written only under the claim's lease).

use chrono::{DateTime, Utc};
use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveEnum, ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait,
    FromQueryResult, PaginatorTrait, QueryFilter, QuerySelect, Set,
};
use uuid::Uuid;

use super::AttachmentSummary;
use crate::domain::kinds::ExtractStatus;
use crate::domain::tags::repo::live_slugs;
use crate::entity::attachment::{self, Column};
use crate::entity::attachment_figure;
use crate::repo_util::Sql;

/// An `attachments` row.
pub type AttachmentModel = attachment::Model;

fn by_id(space_id: Uuid, id: Uuid) -> sea_orm::Select<attachment::Entity> {
    attachment::Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Id.eq(id))
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<AttachmentModel>, DbErr> {
    by_id(space_id, id).one(db).await
}

/// How [`lock`] holds the row.
#[derive(Clone, Copy, Debug)]
pub enum Hold {
    /// `FOR SHARE`: it stays and does not change (its state is acted on).
    Share,
    /// `FOR NO KEY UPDATE`: it is changed.
    Change,
    /// `FOR UPDATE`: it is deleted.
    Delete,
}

/// The row, locked until the transaction ends.
pub async fn lock(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    hold: Hold,
) -> Result<Option<AttachmentModel>, DbErr> {
    let lock = match hold {
        Hold::Share => LockType::Share,
        Hold::Change => LockType::NoKeyUpdate,
        Hold::Delete => LockType::Update,
    };
    by_id(space_id, id).lock(lock).one(db).await
}

/// The attachment of these bytes, locked `FOR NO KEY UPDATE`.
pub async fn lock_by_sha(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    sha256: &str,
) -> Result<Option<AttachmentModel>, DbErr> {
    attachment::Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Sha256.eq(sha256))
        .lock(LockType::NoKeyUpdate)
        .one(db)
        .await
}

pub async fn count(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    attachment::Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .count(db)
        .await
}

pub async fn insert(
    db: &impl ConnectionTrait,
    a: AttachmentModel,
) -> Result<AttachmentModel, DbErr> {
    attachment::ActiveModel {
        id: Set(a.id),
        space_id: Set(a.space_id),
        title: Set(a.title),
        description: Set(a.description),
        filename: Set(a.filename),
        content_type: Set(a.content_type),
        size: Set(a.size),
        sha256: Set(a.sha256),
        blob_sha256: Set(a.blob_sha256),
        tags: Set(a.tags),
        source: Set(a.source),
        origin_url: Set(a.origin_url),
        extract_status: Set(a.extract_status),
        extract_error: Set(a.extract_error),
        extract_lease_until: Set(a.extract_lease_until),
        extract_attempts: Set(a.extract_attempts),
        markdown: Set(a.markdown),
        file_deleted_at: Set(a.file_deleted_at),
        created_by_user_id: Set(a.created_by_user_id),
        created_by_token_id: Set(a.created_by_token_id),
        created_by_label: Set(a.created_by_label),
        created_at: Set(a.created_at),
        updated_at: Set(a.updated_at),
    }
    .insert(db)
    .await
}

/// What a write of a locked row changes.
pub enum Change {
    /// The metadata (`PUT`).
    Meta {
        title: String,
        description: String,
        tags: Vec<String>,
    },
    /// The file is stored again (its blob row is held).
    RestoreFile,
    /// The file is dropped ("keep only the markdown").
    DropFile,
    /// The extraction is queued again (any running one loses its lease).
    Extract,
}

/// Applies `change` to the locked row `a`.
pub async fn update(
    db: &impl ConnectionTrait,
    a: AttachmentModel,
    change: Change,
    now: DateTime<Utc>,
) -> Result<AttachmentModel, DbErr> {
    let sha = a.sha256.clone();
    let mut am: attachment::ActiveModel = a.into();
    match change {
        Change::Meta {
            title,
            description,
            tags,
        } => {
            am.title = Set(title);
            am.description = Set(description);
            am.tags = Set(tags);
        }
        Change::RestoreFile => {
            am.blob_sha256 = Set(Some(sha));
            am.file_deleted_at = Set(None);
        }
        Change::DropFile => {
            am.blob_sha256 = Set(None);
            am.file_deleted_at = Set(Some(now));
        }
        Change::Extract => {
            am.extract_status = Set(ExtractStatus::Pending);
            am.extract_error = Set(None);
            am.extract_lease_until = Set(None);
            am.extract_attempts = Set(0);
        }
    }
    am.updated_at = Set(now);
    am.update(db).await
}

pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<u64, DbErr> {
    Ok(attachment::Entity::delete_many()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Id.eq(id))
        .exec(db)
        .await?
        .rows_affected)
}

/// The list's filters, resolved.
pub struct Filter<'a> {
    pub text: Option<&'a str>,
    pub tag: Option<String>,
    pub content_type: Option<String>,
}

/// One page of the space's attachments, newest first, and their number.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    f: Filter<'_>,
    limit: u64,
    offset: u64,
) -> anyhow::Result<(Vec<AttachmentSummary>, u64)> {
    let mut q = Sql::new("");
    let s = q.bind(space_id);
    let mut cond = format!("a.space_id = {s}");
    if let Some(text) = f.text {
        let t = q.bind(text);
        cond += &format!(" AND a.tsv @@ websearch_to_tsquery('simple', fts_unaccent({t}))");
    }
    if let Some(tag) = f.tag {
        cond += &format!(" AND a.tags @> ARRAY[{}]::text[]", q.bind(tag));
    }
    if let Some(prefix) = f.content_type {
        let p = q.bind(prefix);
        cond += &format!(" AND left(a.content_type, char_length({p})) = {p}");
    }
    let mut count = q.clone();
    count.push(&format!("SELECT count(*) FROM attachments a WHERE {cond}"));
    q.push(&format!(
        "SELECT a.id, a.title, a.filename, a.content_type, a.size, a.source, a.extract_status, \
           a.file_deleted_at, {} AS tags, a.created_at, a.updated_at \
         FROM attachments a WHERE {cond} ORDER BY a.created_at DESC, a.id",
        live_slugs("a.tags", &s)
    ));
    q.paginate(limit, offset);
    let total = count.count(db).await?;
    Ok((q.all(db).await?, total))
}

/// A claimed extraction; the result is written only while the row still
/// carries `lease_until` (microseconds, as stored).
#[derive(Clone, Debug, PartialEq, Eq, FromQueryResult)]
pub struct ExtractClaim {
    pub id: Uuid,
    pub space_id: Uuid,
    /// The stored file.
    pub sha256: String,
    pub lease_until: DateTime<Utc>,
}

/// Claims up to `limit` `pending` extractions of stored files that no live
/// lease holds and that were claimed fewer than `attempts` times (fairly
/// across spaces, oldest first within one) for `lease`; each claim counts as
/// an attempt.
pub async fn claim_extracts(
    db: &impl ConnectionTrait,
    lease: chrono::Duration,
    attempts: i16,
    limit: u64,
) -> anyhow::Result<Vec<ExtractClaim>> {
    let mut q = Sql::new("");
    let lease = format!(
        "now() + make_interval(secs => {}::float8)",
        q.bind(lease.num_seconds())
    );
    let limit = q.bind(i64::try_from(limit).unwrap_or(i64::MAX));
    let free = format!(
        "a.extract_status = 'pending' AND a.blob_sha256 IS NOT NULL \
         AND (a.extract_lease_until IS NULL OR a.extract_lease_until <= now()) \
         AND a.extract_attempts < {}",
        q.bind(attempts)
    );
    q.push(&format!(
        "WITH due AS (SELECT id, space_id, created_at, row_number() OVER \
           (PARTITION BY space_id ORDER BY created_at, id) AS rn FROM attachments a WHERE {free}), \
         busy AS (SELECT space_id, count(*) AS n FROM attachments WHERE extract_status = 'pending' \
           AND extract_lease_until > now() GROUP BY space_id) \
         UPDATE attachments SET extract_lease_until = {lease}, \
           extract_attempts = extract_attempts + 1 WHERE id IN (SELECT a.id \
           FROM attachments a JOIN due d ON d.id = a.id LEFT JOIN busy b ON b.space_id = d.space_id \
           WHERE d.rn <= {limit} AND {free} \
           ORDER BY d.rn + coalesce(b.n, 0), d.created_at LIMIT {limit} \
           FOR UPDATE OF a SKIP LOCKED) \
         RETURNING id, space_id, sha256, extract_lease_until AS lease_until"
    ));
    q.all(db).await
}

/// Records an extraction if the row is still `pending` under `claim`'s
/// lease: `Ok(markdown)` or `Err(error)` (a failure keeps the previous
/// markdown); `false` when it is not (requeued or deleted meanwhile).
pub async fn record_extract(
    db: &impl ConnectionTrait,
    claim: &ExtractClaim,
    result: Result<&str, &str>,
) -> anyhow::Result<bool> {
    let mut q = Sql::new("");
    let (status, markdown, error) = match result {
        Ok(md) => (ExtractStatus::Ok, Some(md.to_string()), None),
        Err(e) => (ExtractStatus::Failed, None, Some(e.to_string())),
    };
    let (id, lease, status, markdown, error) = (
        q.bind(claim.id),
        q.bind(claim.lease_until),
        q.bind(status.to_value()),
        q.bind(markdown),
        q.bind(error),
    );
    q.push(&format!(
        "UPDATE attachments SET extract_status = {status}, \
         markdown = coalesce({markdown}, markdown), extract_error = {error}, \
         extract_lease_until = NULL, extract_attempts = 0, updated_at = now() \
         WHERE id = {id} AND extract_status = 'pending' AND extract_lease_until = {lease}"
    ));
    Ok(db.execute(q.stmt()).await?.rows_affected() == 1)
}

/// An extraction given up on.
#[derive(Debug, FromQueryResult)]
pub struct Interrupted {
    pub id: Uuid,
    pub space_id: Uuid,
}

/// Fails with `error` up to 100 `pending` extractions claimed `attempts`
/// times without a recorded result whose last lease ran out (rows another
/// writer holds are skipped).
pub async fn fail_interrupted(
    db: &impl ConnectionTrait,
    attempts: i16,
    error: &str,
) -> anyhow::Result<Vec<Interrupted>> {
    let mut q = Sql::new("");
    let (attempts, error) = (q.bind(attempts), q.bind(error));
    q.push(&format!(
        "UPDATE attachments SET extract_status = 'failed', extract_error = {error}, \
           extract_lease_until = NULL, extract_attempts = 0, updated_at = now() \
         WHERE id IN (SELECT id FROM attachments WHERE extract_status = 'pending' \
           AND extract_attempts >= {attempts} \
           AND (extract_lease_until IS NULL OR extract_lease_until <= now()) \
           ORDER BY id LIMIT 100 FOR UPDATE SKIP LOCKED) \
         RETURNING id, space_id"
    ));
    q.all(db).await
}

/// Replaces the figure rows of an attachment (their blob rows are held).
pub async fn replace_figures(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    sha256s: Vec<String>,
) -> Result<(), DbErr> {
    attachment_figure::Entity::delete_many()
        .filter(attachment_figure::Column::SpaceId.eq(space_id))
        .filter(attachment_figure::Column::AttachmentId.eq(id))
        .exec(db)
        .await?;
    if sha256s.is_empty() {
        return Ok(());
    }
    let rows = sha256s
        .into_iter()
        .map(|sha| attachment_figure::ActiveModel {
            space_id: Set(space_id),
            attachment_id: Set(id),
            sha256: Set(sha),
        });
    attachment_figure::Entity::insert_many(rows)
        .exec_without_returning(db)
        .await
        .map(drop)
}

/// Whether `sha256` is a figure of the attachment.
pub async fn has_figure(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    sha256: &str,
) -> Result<bool, DbErr> {
    let n = attachment_figure::Entity::find()
        .filter(attachment_figure::Column::SpaceId.eq(space_id))
        .filter(attachment_figure::Column::AttachmentId.eq(id))
        .filter(attachment_figure::Column::Sha256.eq(sha256))
        .count(db)
        .await?;
    Ok(n > 0)
}
