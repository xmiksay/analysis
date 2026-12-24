//! The write DTOs of a series' own fields and their merge over the stored row.

use serde::Deserialize;
use utoipa::ToSchema;

use super::repo::SeriesModel;
use super::{DESCRIPTION_MAX, UNIT_MAX};
use crate::connectors::ConnectorInput;
use crate::domain::kinds::SeriesPolarity;
use crate::domain::validate;
use crate::error::AppError;
use crate::patch::Patch;

/// A partial write: an omitted field is kept (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesInput {
    /// ≤ 200 characters; required for a new series (`null`: 422 `required`).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub name: Patch<String>,
    /// Free text, one line, ≤ 40 characters (`CZK`, `%`, `USD bn`; `null`: none).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub unit: Patch<String>,
    /// Markdown, ≤ 2000 characters (`null`: empty).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub description: Patch<String>,
    /// Topic slugs (≤ 100; unknown: 422; `null` / `[]`: none).
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub topics: Patch<Vec<String>>,
    /// The source that keeps it current, replaced whole (`null`: none; the
    /// points stay). A new or changed one syncs at once, 10 years back.
    #[serde(default)]
    #[schema(value_type = Option<ConnectorInput>)]
    pub connector: Patch<ConnectorInput>,
    /// Shown on the dashboard's markets widget (`null`: `false`, the default).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub pinned: Patch<bool>,
    /// Whether a rise is good: `up_good`, `up_bad` or `neutral` (`null`:
    /// `neutral`, the default); colours the changes.
    #[serde(default)]
    #[schema(value_type = Option<SeriesPolarity>)]
    pub polarity: Patch<SeriesPolarity>,
}

/// `POST /api/series`: a new series only (its slug taken: 409 `exists`).
#[derive(Clone, Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SeriesCreate {
    /// The new series' slug.
    pub slug: String,
    /// ≤ 200 characters (missing / `null`: 422 `required`).
    #[serde(default)]
    pub name: Option<String>,
    /// As in [`SeriesInput`].
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    /// Topic slugs (≤ 100; unknown: 422).
    #[serde(default)]
    pub topics: Option<Vec<String>>,
    /// As in [`SeriesInput`].
    #[serde(default)]
    pub connector: Option<ConnectorInput>,
    /// As in [`SeriesInput`] (default `false`).
    #[serde(default)]
    pub pinned: Option<bool>,
    /// As in [`SeriesInput`] (default `neutral`).
    #[serde(default)]
    pub polarity: Option<SeriesPolarity>,
}

impl SeriesCreate {
    /// The slug and the fields as a write of a new series.
    pub fn split(self) -> (String, SeriesInput) {
        let input = SeriesInput {
            name: self.name.map_or(Patch::Null, Patch::Value),
            unit: self.unit.map_or(Patch::Missing, Patch::Value),
            description: self.description.map_or(Patch::Missing, Patch::Value),
            topics: self.topics.map_or(Patch::Missing, Patch::Value),
            connector: self.connector.map_or(Patch::Missing, Patch::Value),
            pinned: self.pinned.map_or(Patch::Missing, Patch::Value),
            polarity: self.polarity.map_or(Patch::Missing, Patch::Value),
        };
        (self.slug, input)
    }
}

/// A series' own fields after a write: the stored ones merged with the input, validated.
#[derive(Debug, PartialEq, Eq)]
pub struct SeriesFields {
    pub name: String,
    pub unit: String,
    pub description: String,
    pub pinned: bool,
    pub polarity: SeriesPolarity,
}

impl SeriesInput {
    /// The input merged over `current` (`None`: a new series), validated.
    pub fn merge(&self, current: Option<&SeriesModel>) -> Result<SeriesFields, AppError> {
        let c = current;
        let name = self
            .name
            .clone()
            .required("name", c.map(|s| s.name.clone()))?;
        let unit = validate::stored_line(self.unit.clone().or_empty(c.map(|s| s.unit.clone())));
        let description = self
            .description
            .clone()
            .or_empty(c.map(|s| s.description.clone()));
        Ok(SeriesFields {
            name: crate::extract::text("name", &validate::stored_line(name), validate::TITLE_MAX)?,
            unit: validate::optional("unit", Some(&unit), UNIT_MAX)?,
            description: validate::optional("description", Some(&description), DESCRIPTION_MAX)?,
            pinned: self.pinned.or_empty(c.map(|s| s.pinned)),
            polarity: self.polarity.or_empty(c.map(|s| s.polarity)),
        })
    }
}
