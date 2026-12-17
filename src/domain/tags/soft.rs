//! Soft references to tags: what a write keeps (unknown slugs dropped with a
//! [`Warning`]) and how reads resolve stored arrays against `tags`.

use std::collections::{HashMap, HashSet};

use sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::validate;
use crate::entity::tag;
use crate::error::AppError;

/// Tags kept on one row (also a DB check).
pub const KEPT_MAX: usize = 20;
/// Raw `tags` entries accepted in one write, before any work.
pub const INPUT_MAX: usize = 100;

/// A tag as a record shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct TagRef {
    pub slug: String,
    pub name: String,
    pub color: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WarningCode {
    /// The tag does not exist in the space (it was dropped).
    UnknownTag,
}

/// Something a successful write ignored.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Warning {
    pub field: String,
    pub code: WarningCode,
    pub value: String,
}

impl Warning {
    fn unknown_tag(value: &str) -> Self {
        Self {
            field: "tags".into(),
            code: WarningCode::UnknownTag,
            value: value.into(),
        }
    }
}

/// The response of a write carrying tags: the record and what was dropped.
#[derive(Debug, Serialize, ToSchema)]
pub struct Saved<T> {
    #[serde(flatten)]
    pub item: T,
    /// Empty when nothing was dropped.
    pub warnings: Vec<Warning>,
}

/// Raw tags of a write: at most [`INPUT_MAX`] entries, trimmed, lowercased,
/// deduplicated (first occurrence kept).
pub fn normalize(raw: &[String]) -> Result<Vec<String>, AppError> {
    validate::at_most("tags", raw, INPUT_MAX)?;
    let mut out: Vec<String> = Vec::new();
    for r in raw {
        let t = r.trim().to_lowercase();
        if !out.contains(&t) {
            out.push(t);
        }
    }
    Ok(out)
}

/// Keeps the `known` slugs of `candidates` (in order), a warning per other
/// one; more than [`KEPT_MAX`] kept → 422 `tags too_many`.
pub fn split(
    candidates: Vec<String>,
    known: &HashSet<String>,
) -> Result<(Vec<String>, Vec<Warning>), AppError> {
    let (kept, unknown): (Vec<String>, Vec<String>) =
        candidates.into_iter().partition(|t| known.contains(t));
    if kept.len() > KEPT_MAX {
        return Err(AppError::field("tags", "too_many"));
    }
    Ok((
        kept,
        unknown.iter().map(|t| Warning::unknown_tag(t)).collect(),
    ))
}

/// The tags of a write as stored, and the warnings for the dropped ones.
pub async fn keep(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: &[String],
) -> Result<(Vec<String>, Vec<Warning>), AppError> {
    let candidates = normalize(raw)?;
    if candidates.is_empty() {
        return Ok((Vec::new(), Vec::new()));
    }
    let known: HashSet<String> = tag::Entity::find()
        .filter(tag::Column::SpaceId.eq(space_id))
        .filter(tag::Column::Slug.is_in(candidates.iter().map(String::as_str)))
        .all(db)
        .await?
        .into_iter()
        .map(|t| t.slug)
        .collect();
    split(candidates, &known)
}

/// [`keep`] for an optional `tags` (omitted: `None`, nothing to change).
pub async fn keep_some(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: Option<&[String]>,
) -> Result<(Option<Vec<String>>, Vec<Warning>), AppError> {
    match raw {
        Some(r) => {
            let (kept, warnings) = keep(db, space_id, r).await?;
            Ok((Some(kept), warnings))
        }
        None => Ok((None, Vec::new())),
    }
}

/// The slug of a `tag` filter; one that does not exist in the space → 422
/// `tag unknown` (as a `topic` filter).
pub async fn filter(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    raw: &str,
) -> Result<String, AppError> {
    let t = raw.trim().to_lowercase();
    let found = tag::Entity::find_by_id((space_id, t.clone()))
        .one(db)
        .await?;
    found
        .map(|t| t.slug)
        .ok_or_else(|| AppError::field("tag", "unknown"))
}

/// SQL: the slugs of the array `col` that still exist in space `space` (a
/// placeholder), in stored order.
pub fn live_slugs(col: &str, space: &str) -> String {
    format!(
        "ARRAY(SELECT x.slug FROM unnest({col}) WITH ORDINALITY x(slug, i) \
         JOIN tags g ON g.space_id = {space} AND g.slug = x.slug ORDER BY x.i)"
    )
}

/// Existing tags by slug, to resolve stored arrays.
#[derive(Debug, Default)]
pub struct Lookup(HashMap<String, TagRef>);

impl Lookup {
    /// Every tag of the space.
    pub async fn all(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Self, AppError> {
        Self::query(db, space_id, None).await
    }

    /// The tags among `slugs`.
    pub async fn of(
        db: &impl ConnectionTrait,
        space_id: Uuid,
        slugs: &[String],
    ) -> Result<Self, AppError> {
        if slugs.is_empty() {
            return Ok(Self::default());
        }
        Self::query(db, space_id, Some(slugs)).await
    }

    async fn query(
        db: &impl ConnectionTrait,
        space_id: Uuid,
        slugs: Option<&[String]>,
    ) -> Result<Self, AppError> {
        let mut q = tag::Entity::find().filter(tag::Column::SpaceId.eq(space_id));
        if let Some(s) = slugs {
            q = q.filter(tag::Column::Slug.is_in(s.iter().map(String::as_str)));
        }
        Ok(Self(
            q.all(db)
                .await?
                .into_iter()
                .map(|t| {
                    let r = TagRef {
                        slug: t.slug.clone(),
                        name: t.name,
                        color: t.color,
                    };
                    (t.slug, r)
                })
                .collect(),
        ))
    }

    /// The existing tags of `slugs`, in their order.
    pub fn refs(&self, slugs: &[String]) -> Vec<TagRef> {
        slugs
            .iter()
            .filter_map(|s| self.0.get(s).cloned())
            .collect()
    }
}

/// The existing tags of one record's `slugs`.
pub async fn refs(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    slugs: &[String],
) -> Result<Vec<TagRef>, AppError> {
    Ok(Lookup::of(db, space_id, slugs).await?.refs(slugs))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(e: AppError) -> String {
        match e {
            AppError::Validation(f) => f.into_values().next().unwrap_or_default(),
            other => format!("{other:?}"),
        }
    }

    fn strings(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn normalize_trims_lowercases_and_dedupes() {
        let got = normalize(&strings(&[" AI ", "ai", "Chips", ""])).expect("ok");
        assert_eq!(got, ["ai", "chips", ""]);
        assert!(normalize(&vec!["x".into(); INPUT_MAX]).is_ok());
        let over = vec!["x".to_string(); INPUT_MAX + 1];
        assert_eq!(reason(normalize(&over).expect_err("raw cap")), "too_many");
    }

    #[test]
    fn split_drops_unknown_with_warnings() {
        let known: HashSet<String> = strings(&["ai", "chips"]).into_iter().collect();
        let (kept, warnings) = split(strings(&["chips", "nope", "ai", ""]), &known).expect("ok");
        assert_eq!(kept, ["chips", "ai"], "input order");
        assert_eq!(
            warnings,
            [Warning::unknown_tag("nope"), Warning::unknown_tag("")]
        );
        let many: Vec<String> = (0..=KEPT_MAX).map(|i| format!("t{i}")).collect();
        let all: HashSet<String> = many.iter().cloned().collect();
        assert_eq!(reason(split(many, &all).expect_err("21")), "too_many");
        let fits: Vec<String> = (0..KEPT_MAX).map(|i| format!("t{i}")).collect();
        assert!(split(fits, &all).is_ok());
    }

    #[test]
    fn lookup_keeps_order_and_skips_missing() {
        let r = |s: &str| TagRef {
            slug: s.into(),
            name: s.to_uppercase(),
            color: crate::domain::tags::DEFAULT_COLOR.into(),
        };
        let l = Lookup(HashMap::from([("a".into(), r("a")), ("b".into(), r("b"))]));
        assert_eq!(l.refs(&strings(&["b", "gone", "a"])), [r("b"), r("a")]);
    }

    #[test]
    fn live_slugs_sql() {
        let s = live_slugs("a.tags", "$1");
        assert!(s.contains("unnest(a.tags) WITH ORDINALITY"), "{s}");
        assert!(s.contains("g.space_id = $1"), "{s}");
    }
}
