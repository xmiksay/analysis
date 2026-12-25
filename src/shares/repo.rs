//! Data access of `shares`, `share_images` and `share_documents`. Times of
//! expiry and use are the database's `now()`.

use chrono::{DateTime, Utc};
use sea_orm::sea_query::{Expr, LockType, OnConflict};
use sea_orm::{
    ActiveEnum, ActiveModelTrait, ColumnTrait, Condition, ConnectionTrait, DbErr, EntityTrait,
    FromQueryResult, IntoActiveModel, PaginatorTrait, QueryFilter, QuerySelect, Set,
};
use uuid::Uuid;

use crate::domain::kinds::ShareKind;
use crate::entity::share::{self, Column};
use crate::entity::{share_document, share_image};
use crate::repo_util::Sql;

/// A `shares` row.
pub type ShareModel = share::Model;

/// A share's row in its space, unless it expired (an expired share is
/// gone for everyone, only not purged yet).
fn by_id(space_id: Uuid, id: Uuid) -> sea_orm::Select<share::Entity> {
    share::Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Id.eq(id))
        .filter(live())
}

/// Not expired (by the database's clock).
fn live() -> Condition {
    Condition::any()
        .add(Column::ExpiresAt.is_null())
        .add(Expr::col(Column::ExpiresAt).gt(Expr::cust("now()")))
}

pub async fn find(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
) -> Result<Option<ShareModel>, DbErr> {
    by_id(space_id, id).one(db).await
}

/// How [`lock`] holds the row.
#[derive(Clone, Copy, Debug)]
pub enum Hold {
    /// `FOR SHARE`: its snapshot stays as read (a document stored for it).
    Share,
    /// `FOR NO KEY UPDATE`: it is changed.
    Change,
}

/// The row, locked until the transaction ends.
pub async fn lock(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    id: Uuid,
    hold: Hold,
) -> Result<Option<ShareModel>, DbErr> {
    let lock = match hold {
        Hold::Share => LockType::Share,
        Hold::Change => LockType::NoKeyUpdate,
    };
    by_id(space_id, id).lock(lock).one(db).await
}

/// The share of `token`, unless it expired.
pub async fn by_token(
    db: &impl ConnectionTrait,
    token: &str,
) -> anyhow::Result<Option<ShareModel>> {
    let mut q = Sql::new("");
    let t = q.bind(token);
    q.push(&format!(
        "SELECT * FROM shares WHERE token = {t} AND (expires_at IS NULL OR expires_at > now())"
    ));
    let rows: Vec<ShareModel> = q.all(db).await?;
    Ok(rows.into_iter().next())
}

/// Records a public use: `last_used_at` moves at most once a minute.
pub async fn touch(db: &impl ConnectionTrait, id: Uuid) -> anyhow::Result<()> {
    let mut q = Sql::new("");
    let id = q.bind(id);
    q.push(&format!(
        "UPDATE shares SET last_used_at = now() WHERE id = {id} \
         AND (last_used_at IS NULL OR last_used_at < now() - interval '1 minute')"
    ));
    db.execute(q.stmt()).await?;
    Ok(())
}

pub async fn count(db: &impl ConnectionTrait, space_id: Uuid) -> Result<u64, DbErr> {
    share::Entity::find()
        .filter(Column::SpaceId.eq(space_id))
        .count(db)
        .await
}

/// One page of the space's live shares, newest first (their markdown left
/// empty), and their number.
pub async fn list(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    kind: Option<ShareKind>,
    origin: Option<&str>,
    limit: u64,
    offset: u64,
) -> anyhow::Result<(Vec<ShareModel>, u64)> {
    let mut q = Sql::new("");
    let mut cond = format!(
        "space_id = {} AND (expires_at IS NULL OR expires_at > now())",
        q.bind(space_id)
    );
    if let Some(kind) = kind {
        cond += &format!(" AND kind = {}", q.bind(kind.to_value()));
    }
    if let Some(origin) = origin {
        cond += &format!(" AND origin = {}", q.bind(origin));
    }
    let mut count = q.clone();
    count.push(&format!("SELECT count(*) FROM shares WHERE {cond}"));
    q.push(&format!(
        "SELECT id, space_id, token, kind, origin, title, '' AS markdown, source_url, \
           snapshot_at, expires_at, last_used_at, created_by_user_id, created_by_token_id, \
           created_by_label, created_at \
         FROM shares WHERE {cond} ORDER BY created_at DESC, id"
    ));
    q.paginate(limit, offset);
    let total = count.count(db).await?;
    Ok((q.all(db).await?, total))
}

pub async fn insert(db: &impl ConnectionTrait, s: ShareModel) -> Result<ShareModel, DbErr> {
    s.into_active_model().reset_all().insert(db).await
}

/// A new snapshot of a locked share: its text, title and source; its
/// images and documents are replaced by the caller.
pub async fn resnapshot(
    db: &impl ConnectionTrait,
    s: ShareModel,
    title: String,
    markdown: String,
    source_url: Option<String>,
    at: DateTime<Utc>,
) -> Result<ShareModel, DbErr> {
    let mut a = s.into_active_model();
    a.title = Set(title);
    a.markdown = Set(markdown);
    a.source_url = Set(source_url);
    a.snapshot_at = Set(at);
    a.update(db).await
}

pub async fn set_expiry(
    db: &impl ConnectionTrait,
    s: ShareModel,
    expires_at: Option<DateTime<Utc>>,
) -> Result<ShareModel, DbErr> {
    let mut a = s.into_active_model();
    a.expires_at = Set(expires_at);
    a.update(db).await
}

pub async fn delete(db: &impl ConnectionTrait, space_id: Uuid, id: Uuid) -> Result<u64, DbErr> {
    Ok(share::Entity::delete_many()
        .filter(Column::SpaceId.eq(space_id))
        .filter(Column::Id.eq(id))
        .exec(db)
        .await?
        .rows_affected)
}

/// The share's images: exactly `shas` (their blob rows held by the caller).
pub async fn replace_images(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    share_id: Uuid,
    shas: &[String],
) -> Result<(), DbErr> {
    share_image::Entity::delete_many()
        .filter(share_image::Column::SpaceId.eq(space_id))
        .filter(share_image::Column::ShareId.eq(share_id))
        .exec(db)
        .await?;
    if shas.is_empty() {
        return Ok(());
    }
    let rows = shas.iter().map(|sha| share_image::ActiveModel {
        space_id: Set(space_id),
        share_id: Set(share_id),
        sha256: Set(sha.clone()),
    });
    share_image::Entity::insert_many(rows)
        .on_conflict(
            OnConflict::columns([
                share_image::Column::SpaceId,
                share_image::Column::ShareId,
                share_image::Column::Sha256,
            ])
            .do_nothing()
            .to_owned(),
        )
        .do_nothing()
        .exec(db)
        .await?;
    Ok(())
}

/// The SHA-256s of the share's images.
pub async fn images(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    share_id: Uuid,
) -> Result<Vec<String>, DbErr> {
    Ok(share_image::Entity::find()
        .filter(share_image::Column::SpaceId.eq(space_id))
        .filter(share_image::Column::ShareId.eq(share_id))
        .all(db)
        .await?
        .into_iter()
        .map(|i| i.sha256)
        .collect())
}

/// The image `sha256` is one of the share's.
pub async fn has_image(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    share_id: Uuid,
    sha256: &str,
) -> Result<bool, DbErr> {
    Ok(share_image::Entity::find()
        .filter(share_image::Column::SpaceId.eq(space_id))
        .filter(share_image::Column::ShareId.eq(share_id))
        .filter(share_image::Column::Sha256.eq(sha256))
        .count(db)
        .await?
        > 0)
}

/// The stored document of the share in `format`: its blob.
pub async fn document(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    share_id: Uuid,
    format: &str,
) -> Result<Option<String>, DbErr> {
    Ok(share_document::Entity::find()
        .filter(share_document::Column::SpaceId.eq(space_id))
        .filter(share_document::Column::ShareId.eq(share_id))
        .filter(share_document::Column::Format.eq(format))
        .one(db)
        .await?
        .map(|d| d.sha256))
}

/// Records the document of the share in `format` unless one is recorded
/// (`ON CONFLICT DO NOTHING`: the first of concurrent downloads wins);
/// `true` when this one was.
pub async fn add_document(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    share_id: Uuid,
    format: &str,
    sha256: &str,
) -> Result<bool, DbErr> {
    let row = share_document::ActiveModel {
        space_id: Set(space_id),
        share_id: Set(share_id),
        format: Set(format.to_string()),
        sha256: Set(sha256.to_string()),
        created_at: Set(Utc::now()),
    };
    let res = share_document::Entity::insert(row)
        .on_conflict(
            OnConflict::columns([
                share_document::Column::SpaceId,
                share_document::Column::ShareId,
                share_document::Column::Format,
            ])
            .do_nothing()
            .to_owned(),
        )
        .do_nothing()
        .exec(db)
        .await?;
    Ok(matches!(res, sea_orm::TryInsertResult::Inserted(_)))
}

/// Drops the share's documents (a new snapshot, a missing object).
pub async fn drop_documents(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    share_id: Uuid,
) -> Result<(), DbErr> {
    share_document::Entity::delete_many()
        .filter(share_document::Column::SpaceId.eq(space_id))
        .filter(share_document::Column::ShareId.eq(share_id))
        .exec(db)
        .await?;
    Ok(())
}

#[derive(FromQueryResult)]
struct Expired {
    n: i64,
}

/// Deletes the expired shares of `space` (`None`: of every space), their
/// rows locked in id order (two purges take shared rows in one order); how
/// many.
pub async fn delete_expired(db: &impl ConnectionTrait, space: Option<Uuid>) -> anyhow::Result<u64> {
    let mut q = Sql::new("");
    let of_space = match space {
        Some(id) => format!(" AND space_id = {}", q.bind(id)),
        None => String::new(),
    };
    q.push(&format!(
        "WITH gone AS (DELETE FROM shares WHERE id IN (SELECT id FROM shares \
         WHERE expires_at <= now(){of_space} ORDER BY id FOR UPDATE) RETURNING 1) \
         SELECT count(*) AS n FROM gone"
    ));
    let rows: Vec<Expired> = q.all(db).await?;
    Ok(rows.first().map_or(0, |r| u64::try_from(r.n).unwrap_or(0)))
}
