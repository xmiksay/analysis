//! Space-global tags and the soft references to them. Topics, news, analyses
//! and pages carry `tags text[]` of slugs without a foreign key: a write keeps
//! only the slugs that exist at save time (the others are dropped with a
//! [`Warning`]), deleting a tag leaves the arrays alone, and every read
//! resolves them against `tags` (a deleted tag disappears; re-creating the
//! slug brings it back).

pub mod repo;
pub mod routes;
pub mod service;
mod soft;

pub use soft::{Lookup, Saved, TagRef, Warning};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::error::AppError;
use crate::patch::Patch;
use repo::TagModel;

/// Tag slugs: `[a-z0-9-]`, 1–40, no edge hyphen.
pub const SLUG_MAX: usize = 40;
pub const NAME_MAX: usize = 80;
/// Descriptions (bytes; also a DB check).
pub const DESCRIPTION_MAX_BYTES: usize = 4096;
/// Tags per space (`422 too_many_tags` beyond it).
pub const MAX_TAGS: u64 = 500;
/// The color of a tag created without one.
pub const DEFAULT_COLOR: &str = "#64748b";

/// A partial write: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct TagInput {
    /// 1–80 characters; required for a new tag (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub name: Patch<String>,
    /// Markdown, ≤ 4 KiB: tells the agent when to use the tag (`null`: empty).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub description: Patch<String>,
    /// `#rrggbb` (stored lowercase; `#64748b` for a new tag, `null` resets to it).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub color: Patch<String>,
}

/// A tag's fields after a write: the stored ones merged with the input, validated.
#[derive(Debug, PartialEq, Eq)]
pub struct TagFields {
    pub name: String,
    pub description: String,
    pub color: String,
}

impl TagInput {
    /// The input merged over `current` (`None`: a new tag), validated.
    pub fn merge(&self, current: Option<&TagModel>) -> Result<TagFields, AppError> {
        let name = self
            .name
            .clone()
            .required("name", current.map(|t| t.name.clone()))?;
        let name = crate::extract::text("name", &name, NAME_MAX)?;
        let description = self
            .description
            .clone()
            .or_empty(current.map(|t| t.description.clone()));
        let description = description.trim().to_string();
        if description.len() > DESCRIPTION_MAX_BYTES {
            return Err(AppError::field("description", "too_long"));
        }
        let raw = self
            .color
            .clone()
            .or_default(current.map(|t| t.color.clone()), || DEFAULT_COLOR.into());
        Ok(TagFields {
            name,
            description,
            color: color(&raw)?,
        })
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Tag {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub color: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<TagModel> for Tag {
    fn from(t: TagModel) -> Self {
        Self {
            slug: t.slug,
            name: t.name,
            description: t.description,
            color: t.color,
            created_at: t.created_at,
            updated_at: t.updated_at,
        }
    }
}

/// `#rrggbb`, lowercased; else 422 `color invalid`.
pub fn color(raw: &str) -> Result<String, AppError> {
    let c = raw.trim().to_lowercase();
    let ok = c.len() == 7 && c.starts_with('#') && c.bytes().skip(1).all(|b| b.is_ascii_hexdigit());
    if !ok {
        return Err(AppError::field("color", "invalid"));
    }
    Ok(c)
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

    #[test]
    fn merge_keeps_omitted_and_resets_null() {
        let now = chrono::Utc::now();
        let stored = TagModel {
            space_id: uuid::Uuid::nil(),
            slug: "ai".into(),
            name: "AI".into(),
            description: "When".into(),
            color: "#ff0000".into(),
            created_at: now,
            updated_at: now,
        };
        let parse = |j: &str| serde_json::from_str::<TagInput>(j).expect(j);
        let kept = parse("{}").merge(Some(&stored)).expect("kept");
        assert_eq!(
            (kept.name.as_str(), kept.description.as_str()),
            ("AI", "When")
        );
        assert_eq!(kept.color, "#ff0000");
        let reset = parse(r#"{"description": null, "color": null}"#)
            .merge(Some(&stored))
            .expect("reset");
        assert_eq!(
            (reset.description.as_str(), reset.color.as_str()),
            ("", DEFAULT_COLOR)
        );
        assert_eq!(
            reason(parse("{}").merge(None).expect_err("new")),
            "required"
        );
        let null = parse(r#"{"name": null}"#).merge(Some(&stored));
        assert_eq!(reason(null.expect_err("null name")), "required");
        let new = parse(r#"{"name": " X "}"#).merge(None).expect("new");
        assert_eq!(
            (new.name.as_str(), new.color.as_str()),
            ("X", DEFAULT_COLOR)
        );
    }

    #[test]
    fn colors() {
        assert_eq!(color(" #A1b2C3 ").expect("ok"), "#a1b2c3");
        for bad in ["a1b2c3", "#a1b2c", "#a1b2c3d", "#g1b2c3", ""] {
            assert_eq!(reason(color(bad).expect_err(bad)), "invalid", "{bad}");
        }
    }
}
