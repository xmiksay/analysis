//! Helpers for the repositories only: a raw SQL statement builder for what
//! SeaORM's builder cannot express (recursive topic subtrees, full-text search,
//! dynamic filters), pagination of such a statement, and transaction-scoped
//! advisory locks.

use anyhow::Context as _;
use sea_orm::{ConnectionTrait, DbBackend, FromQueryResult, Statement, Value};
use uuid::Uuid;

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

    /// Appends ` LIMIT … OFFSET …`.
    pub fn paginate(&mut self, limit: u64, offset: u64) -> &mut Self {
        let (l, o) = (
            self.bind(i64::try_from(limit).unwrap_or(i64::MAX)),
            self.bind(i64::try_from(offset).unwrap_or(i64::MAX)),
        );
        self.push(&format!(" LIMIT {l} OFFSET {o}"))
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

/// `pg_advisory_xact_lock` (`shared`: `…_shared`) on `hashtext('analysis:{what}:{space_id}')`,
/// held until the transaction ends.
pub async fn xact_lock(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    what: &str,
    shared: bool,
) -> anyhow::Result<()> {
    let function = if shared {
        "pg_advisory_xact_lock_shared"
    } else {
        "pg_advisory_xact_lock"
    };
    db.execute(Statement::from_sql_and_values(
        DbBackend::Postgres,
        format!("SELECT {function}(hashtext($1))"),
        [format!("analysis:{what}:{space_id}").into()],
    ))
    .await
    .context("take the content lock")?;
    Ok(())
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
        q.paginate(10, 0);
        assert_eq!(
            q.stmt().sql,
            "SELECT 1 WHERE a = $1 AND b = $2 LIMIT $3 OFFSET $4"
        );
    }
}
