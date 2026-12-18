//! Skills: procedures the agent loads (per space, keyed by slug): a name, a
//! one-line description telling the agent when to load it, and a markdown
//! body. Editors write them; the MCP server lists them and points the agent
//! to them in its instructions. No versions. At most [`MAX_SKILLS`] per space.

pub mod repo;
pub mod routes;
pub mod service;

use chrono::{DateTime, Utc};
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::domain::validate;
use crate::error::AppError;
use crate::patch::Patch;
use repo::SkillModel;

pub const NAME_MAX: usize = validate::TITLE_MAX;
/// Characters of the one-line description.
pub const DESCRIPTION_MAX: usize = 300;
/// Skills per space (the MCP server lists them all).
pub const MAX_SKILLS: u64 = 200;

/// A partial write: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SkillInput {
    /// ≤ 200 characters; required for a new skill (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub name: Patch<String>,
    /// One line (line breaks become spaces), 1–300 characters: when to load
    /// the skill. Required for a new skill (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub description: Patch<String>,
    /// The procedure, markdown, ≤ 200 KiB, not blank. Required for a new
    /// skill (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub body: Patch<String>,
}

/// A skill's fields after a write: the stored ones merged with the input, validated.
#[derive(Debug, PartialEq, Eq)]
pub struct SkillFields {
    pub name: String,
    pub description: String,
    pub body: String,
}

impl SkillInput {
    /// The input merged over `current` (`None`: a new skill), validated.
    pub fn merge(&self, current: Option<&SkillModel>) -> Result<SkillFields, AppError> {
        let c = current;
        let name = self
            .name
            .clone()
            .required("name", c.map(|s| s.name.clone()))?;
        let description = self
            .description
            .clone()
            .required("description", c.map(|s| s.description.clone()))?;
        let description = validate::stored_line(description);
        let body = self
            .body
            .clone()
            .required("body", c.map(|s| s.body.clone()))?;
        Ok(SkillFields {
            name: crate::extract::text("name", &name, NAME_MAX)?,
            description: crate::extract::text("description", &description, DESCRIPTION_MAX)?,
            body: validate::body("body", &body)?,
        })
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct Skill {
    pub slug: String,
    pub name: String,
    pub description: String,
    /// Markdown.
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<SkillModel> for Skill {
    fn from(s: SkillModel) -> Self {
        Self {
            slug: s.slug,
            name: s.name,
            description: s.description,
            body: s.body,
            created_at: s.created_at,
            updated_at: s.updated_at,
        }
    }
}

/// A list item: no body.
#[derive(Debug, Serialize, ToSchema, FromQueryResult)]
pub struct SkillSummary {
    pub slug: String,
    pub name: String,
    pub description: String,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SkillsQuery {
    /// 1–200, default 50.
    pub limit: Option<u64>,
    pub offset: Option<u64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reason(e: AppError) -> String {
        match e {
            AppError::Validation(f) => f.into_iter().map(|(k, v)| format!("{k} {v}")).collect(),
            other => format!("{other:?}"),
        }
    }

    fn parse(json: &str) -> SkillInput {
        serde_json::from_str(json).expect(json)
    }

    #[test]
    fn merge_validates_the_merged_skill() {
        let now = Utc::now();
        let stored = SkillModel {
            space_id: uuid::Uuid::nil(),
            slug: "triage".into(),
            name: "Triage".into(),
            description: "When triaging".into(),
            body: "1. Read".into(),
            created_at: now,
            updated_at: now,
        };
        let kept = parse(r#"{"body": "2. Write"}"#)
            .merge(Some(&stored))
            .expect("kept");
        assert_eq!(
            (kept.name.as_str(), kept.body.as_str()),
            ("Triage", "2. Write")
        );
        let new = parse(r#"{"name": "N", "description": " a\nb ", "body": "B"}"#);
        assert_eq!(new.merge(None).expect("new").description, "a b");
        assert_eq!(
            reason(parse("{}").merge(None).expect_err("new")),
            "name required"
        );
        let missing_body = parse(r#"{"name": "N", "description": "D"}"#).merge(None);
        assert_eq!(reason(missing_body.expect_err("body")), "body required");
        let null = parse(r#"{"description": null}"#).merge(Some(&stored));
        assert_eq!(reason(null.expect_err("null")), "description required");
        let long = format!(
            r#"{{"description": "{}"}}"#,
            "d".repeat(DESCRIPTION_MAX + 1)
        );
        let long = parse(&long).merge(Some(&stored));
        assert_eq!(reason(long.expect_err("long")), "description too_long");
        let blank = parse(r#"{"body": " "}"#).merge(Some(&stored));
        assert_eq!(reason(blank.expect_err("blank")), "body required");
    }
}
