//! Raw SQL for the queries SeaORM's builder cannot express (recursive topic
//! subtrees, full-text search, dynamic filters), plus pagination and the
//! per-space write locks.

use anyhow::Context as _;
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement, Value};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;

use crate::error::AppError;

pub const LIMIT_DEFAULT: u64 = 50;
pub const LIMIT_MAX: u64 = 200;

/// A statement built piece by piece; [`Sql::bind`] numbers the parameters.
#[derive(Clone, Debug, Default)]
pub struct Sql {
    text: String,
    values: Vec<Value>,
}

impl Sql {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            values: Vec::new(),
        }
    }

    /// Adds a parameter; returns its placeholder (`$n`).
    pub fn bind(&mut self, v: impl Into<Value>) -> String {
        self.values.push(v.into());
        format!("${}", self.values.len())
    }

    pub fn push(&mut self, text: &str) -> &mut Self {
        self.text.push_str(text);
        self
    }

    pub fn stmt(&self) -> Statement {
        Statement::from_sql_and_values(DbBackend::Postgres, &self.text, self.values.clone())
    }

    pub async fn all<T: FromQueryResult>(
        &self,
        db: &impl ConnectionTrait,
    ) -> anyhow::Result<Vec<T>> {
        T::find_by_statement(self.stmt())
            .all(db)
            .await
            .context("domain query")
    }

    pub async fn count(&self, db: &impl ConnectionTrait) -> anyhow::Result<u64> {
        let row = db.query_one(self.stmt()).await.context("count query")?;
        let n: i64 = match row {
            Some(r) => r.try_get_by_index(0).context("count column")?,
            None => 0,
        };
        Ok(u64::try_from(n).unwrap_or_default())
    }
}

/// `SELECT id` of topic `topic` and all its descendants in `space` (placeholders).
pub fn subtree(space: &str, topic: &str) -> String {
    format!(
        "(WITH RECURSIVE sub(id) AS (SELECT id FROM topics WHERE space_id = {space} AND id = {topic} \
         UNION ALL SELECT t.id FROM topics t JOIN sub ON t.parent_id = sub.id \
         WHERE t.space_id = {space}) SELECT id FROM sub)"
    )
}

/// Serializes content writes of one kind (`what`) in one space until the
/// transaction ends: tree moves, supersede chains and upserts by natural key
/// stay consistent under concurrent writers.
///
/// Lock order, to stay deadlock-free: `topics` → `news` → `analyses` → `pages`.
/// A write that only *references* rows of a kind takes that kind's lock shared
/// ([`lock_shared`]) — e.g. every writer linking topics takes `topics` shared
/// first, so a topic delete (exclusive) cannot remove a topic it has just read.
pub async fn lock(db: &impl ConnectionTrait, space_id: Uuid, what: &str) -> anyhow::Result<()> {
    advisory(db, "pg_advisory_xact_lock", space_id, what).await
}

/// The shared form of [`lock`]: concurrent with other shared holders, excludes
/// the exclusive one.
pub async fn lock_shared(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    what: &str,
) -> anyhow::Result<()> {
    advisory(db, "pg_advisory_xact_lock_shared", space_id, what).await
}

async fn advisory(
    db: &impl ConnectionTrait,
    function: &str,
    space_id: Uuid,
    what: &str,
) -> anyhow::Result<()> {
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!("SELECT {function}(hashtext($1))"),
        [format!("analysis:{what}:{space_id}").into()],
    ))
    .await
    .context("take the content lock")?;
    Ok(())
}

/// `limit` (1..=200, default 50) and `offset` of a list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Page {
    pub limit: u64,
    pub offset: u64,
}

impl Page {
    pub fn new(limit: Option<u64>, offset: Option<u64>) -> Result<Self, AppError> {
        Self::bounded(limit, offset, LIMIT_DEFAULT, LIMIT_MAX)
    }

    /// `limit` in 1..=`max`, `default` when omitted.
    pub fn bounded(
        limit: Option<u64>,
        offset: Option<u64>,
        default: u64,
        max: u64,
    ) -> Result<Self, AppError> {
        let limit = limit.unwrap_or(default);
        if limit == 0 || limit > max {
            return Err(AppError::field("limit", "out_of_range"));
        }
        Ok(Self {
            limit,
            offset: offset.unwrap_or(0),
        })
    }

    /// Appends ` LIMIT … OFFSET …` to `sql`.
    pub fn apply(&self, sql: &mut Sql) {
        let (l, o) = (
            sql.bind(i64::try_from(self.limit).unwrap_or(i64::MAX)),
            sql.bind(i64::try_from(self.offset).unwrap_or(i64::MAX)),
        );
        sql.push(&format!(" LIMIT {l} OFFSET {o}"));
    }
}

/// One page of a list and the number of all matching items.
#[derive(Debug, Serialize, Deserialize, ToSchema)]
pub struct Paged<T> {
    pub items: Vec<T>,
    pub total: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_number_the_placeholders() {
        let mut q = Sql::new("SELECT 1 WHERE a = ");
        let a = q.bind(1i64);
        q.push(&a).push(" AND b = ");
        let b = q.bind("x");
        q.push(&b);
        Page::new(Some(10), None).expect("page").apply(&mut q);
        assert_eq!(
            q.stmt().sql,
            "SELECT 1 WHERE a = $1 AND b = $2 LIMIT $3 OFFSET $4"
        );
    }

    #[test]
    fn page_bounds() {
        assert_eq!(
            Page::new(None, None).expect("default"),
            Page {
                limit: 50,
                offset: 0
            }
        );
        assert!(Page::new(Some(200), Some(5)).is_ok());
        assert!(Page::new(Some(0), None).is_err());
        assert!(Page::new(Some(201), None).is_err());
        assert_eq!(
            Page::bounded(None, None, 20, 50).expect("default").limit,
            20
        );
        assert!(Page::bounded(Some(51), None, 20, 50).is_err());
    }
}
