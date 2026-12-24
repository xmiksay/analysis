//! Skills: procedures the agent loads (per space, keyed by slug): a name, a
//! one-line description telling the agent when to load it, and a markdown
//! body. Editors write them; the MCP server lists them and points the agent
//! to them in its instructions. Each write that changes the name, description
//! or body stores a version (as the overview pages do); an older version can be
//! restored. At most [`MAX_SKILLS`] per space.

pub mod repo;
pub mod routes;
pub mod service;

use chrono::{DateTime, Utc};
use sea_orm::FromQueryResult;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use uuid::Uuid;

use crate::domain::authors::Author;
use crate::domain::validate;
use crate::error::AppError;
use crate::patch::Patch;
use repo::{SkillModel, SkillRow, SkillVersionModel};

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

impl SkillFields {
    /// Whether these fields are the stored skill's text (a write of them stores
    /// no version).
    pub fn same_as(&self, s: &SkillModel) -> bool {
        self.name == s.name && self.description == s.description && self.body == s.body
    }
}

impl SkillInput {
    /// A write of a version's whole text (a restore).
    pub fn of_version(v: &SkillVersionModel) -> Self {
        Self {
            name: Patch::Value(v.name.clone()),
            description: Patch::Value(v.description.clone()),
            body: Patch::Value(v.body.clone()),
        }
    }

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
    /// The current version.
    pub version_id: Uuid,
    /// Its author.
    pub author: Author,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl From<SkillRow> for Skill {
    fn from(r: SkillRow) -> Self {
        Self {
            slug: r.slug,
            name: r.name,
            description: r.description,
            body: r.body,
            version_id: r.version_id,
            author: Author::new(r.author_user_id, r.author_token_id, r.author_label),
            created_at: r.created_at,
            updated_at: r.updated_at,
        }
    }
}

/// A version in the list: no description or body.
#[derive(Debug, Serialize, ToSchema)]
pub struct SkillVersionSummary {
    pub id: Uuid,
    pub name: String,
    pub created_at: DateTime<Utc>,
    pub author: Author,
    pub current: bool,
}

/// One version with its text.
#[derive(Debug, Serialize, ToSchema)]
pub struct SkillVersionView {
    pub id: Uuid,
    pub name: String,
    pub description: String,
    /// Markdown.
    pub body: String,
    pub created_at: DateTime<Utc>,
    pub author: Author,
    pub current: bool,
}

fn author(v: &SkillVersionModel) -> Author {
    Author::new(v.author_user_id, v.author_token_id, v.author_label.clone())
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
            version_id: uuid::Uuid::nil(),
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

    #[test]
    fn a_version_is_stored_only_for_a_changed_text() {
        let now = Utc::now();
        let stored = SkillModel {
            space_id: Uuid::nil(),
            slug: "triage".into(),
            name: "Triage".into(),
            description: "When triaging".into(),
            body: "1. Read".into(),
            version_id: Uuid::nil(),
            created_at: now,
            updated_at: now,
        };
        let same = |json: &str| {
            parse(json)
                .merge(Some(&stored))
                .expect(json)
                .same_as(&stored)
        };
        assert!(same("{}"));
        assert!(
            same(r#"{"name": "Triage", "description": " When\ntriaging "}"#),
            "as stored"
        );
        assert!(!same(r#"{"name": "Triage 2"}"#));
        assert!(!same(r#"{"description": "Other"}"#));
        assert!(!same(r#"{"body": "2. Write"}"#));
        let v = SkillVersionModel {
            id: Uuid::nil(),
            space_id: Uuid::nil(),
            skill_slug: "triage".into(),
            name: "Old".into(),
            description: "D".into(),
            body: "B".into(),
            author_user_id: None,
            author_token_id: None,
            author_label: "unknown".into(),
            created_at: now,
        };
        let restored = SkillInput::of_version(&v).merge(Some(&stored)).expect("v");
        assert_eq!(
            (restored.name, restored.description, restored.body),
            ("Old".into(), "D".into(), "B".into())
        );
    }
}
