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
use repo::TagModel;

/// Tag slugs: `[a-z0-9-]`, 1–40, no edge hyphen.
pub const SLUG_MAX: usize = 40;
pub const NAME_MAX: usize = 80;
/// Descriptions (bytes; also a DB check).
pub const DESCRIPTION_MAX_BYTES: usize = 4096;
/// The color of a tag created without one.
pub const DEFAULT_COLOR: &str = "#64748b";

#[derive(Debug, Deserialize, ToSchema)]
pub struct TagInput {
    /// 1–80 characters.
    pub name: String,
    /// Markdown, ≤ 4 KiB: tells the agent when to use the tag. Omitted: empty.
    #[serde(default)]
    pub description: Option<String>,
    /// `#rrggbb` (stored lowercase); omitted: kept (`#64748b` for a new tag).
    #[serde(default)]
    pub color: Option<String>,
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
    fn colors() {
        assert_eq!(color(" #A1b2C3 ").expect("ok"), "#a1b2c3");
        for bad in ["a1b2c3", "#a1b2c", "#a1b2c3d", "#g1b2c3", ""] {
            assert_eq!(reason(color(bad).expect_err(bad)), "invalid", "{bad}");
        }
    }
}
