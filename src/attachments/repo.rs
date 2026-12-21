//! Data access of `attachments` and `attachment_figures`: lookups and row
//! locks, the writes, the list.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::LockType;
use sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DbErr, EntityTrait, PaginatorTrait,
    QueryFilter, QuerySelect, Set,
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

/// The attachment of these bytes.
pub async fn find_by_sha(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    sha256: &str,
) -> Result<Option<AttachmentModel>, DbErr> {
    attachment::Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Sha256.eq(sha256))
        .one(db)
        .await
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

/// The metadata of the locked row `a` (`PUT`).
pub async fn update_meta(
    db: &impl ConnectionTrait,
    a: AttachmentModel,
    title: String,
    description: String,
    tags: Vec<String>,
    now: DateTime<Utc>,
) -> Result<AttachmentModel, DbErr> {
    let mut am: attachment::ActiveModel = a.into();
    am.title = Set(title);
    am.description = Set(description);
    am.tags = Set(tags);
    am.updated_at = Set(now);
    am.update(db).await
}

/// The locked legacy row `a` extracted at last: `ok` with `markdown`, its
/// stored file dropped (the blob is the GC's once no row holds it).
pub async fn set_extracted(
    db: &impl ConnectionTrait,
    a: AttachmentModel,
    markdown: String,
    now: DateTime<Utc>,
) -> Result<AttachmentModel, DbErr> {
    let mut am: attachment::ActiveModel = a.into();
    am.extract_status = Set(ExtractStatus::Ok);
    am.extract_error = Set(None);
    am.markdown = Set(Some(markdown));
    am.blob_sha256 = Set(None);
    am.file_deleted_at = Set(Some(now));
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

/// The figure rows of a new attachment (their blob rows are held).
pub async fn insert_figures(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    sha256s: Vec<String>,
) -> Result<(), DbErr> {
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
