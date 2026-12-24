//! Field paths (pure): `{slug}.{field}` names one field of a series' points
//! — `close` (= `value`), `open`, `high`, `low`, `volume` or `gap_pct` (the
//! open against the previous close, derived) —; a bare slug is `close`.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The field of a series' points a read takes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Deserialize, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum PointField {
    /// The point's `value`.
    #[default]
    Close,
    Open,
    High,
    Low,
    Volume,
    /// `(open − previous close) / |previous close| × 100`, derived.
    GapPct,
}

impl PointField {
    pub const ALL: [Self; 6] = [
        Self::Close,
        Self::Open,
        Self::High,
        Self::Low,
        Self::Volume,
        Self::GapPct,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Close => "close",
            Self::Open => "open",
            Self::High => "high",
            Self::Low => "low",
            Self::Volume => "volume",
            Self::GapPct => "gap_pct",
        }
    }

    pub fn parse(raw: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name() == raw)
    }

    /// The unit of this field of a series in `unit`: prices keep it, a
    /// volume has none, a gap is `%`.
    pub fn unit(self, unit: &str) -> String {
        match self {
            Self::Volume => String::new(),
            Self::GapPct => "%".into(),
            _ => unit.to_string(),
        }
    }
}

/// A series slug and one of its fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldPath {
    pub slug: String,
    pub field: PointField,
}

impl FieldPath {
    /// `slug` or `slug.field` (the slug is not checked here); an unknown
    /// field: `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        let (slug, field) = match raw.split_once('.') {
            Some((slug, f)) => (slug, PointField::parse(f)?),
            None => (raw, PointField::Close),
        };
        Some(Self {
            slug: slug.to_string(),
            field,
        })
    }
}

impl std::fmt::Display for FieldPath {
    /// The canonical form: `close` is the bare slug.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.field {
            PointField::Close => f.write_str(&self.slug),
            field => write!(f, "{}.{}", self.slug, field.name()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_name_a_field() {
        let p = |s: &str| FieldPath::parse(s).map(|p| (p.slug, p.field));
        assert_eq!(p("nvda"), Some(("nvda".into(), PointField::Close)));
        assert_eq!(p("nvda.close"), Some(("nvda".into(), PointField::Close)));
        assert_eq!(p("nvda.volume"), Some(("nvda".into(), PointField::Volume)));
        assert_eq!(p("a-b.gap_pct"), Some(("a-b".into(), PointField::GapPct)));
        for bad in ["nvda.vol", "nvda.", "nvda.close.x", "nvda.Close"] {
            assert_eq!(p(bad), None, "{bad}");
        }
        let canonical = |s: &str| FieldPath::parse(s).expect(s).to_string();
        assert_eq!(canonical("nvda.close"), "nvda");
        assert_eq!(canonical("nvda.high"), "nvda.high");
    }

    #[test]
    fn fields_have_wire_names_and_units() {
        for f in PointField::ALL {
            let wire = serde_json::to_value(f).expect("json");
            assert_eq!(wire, f.name());
            assert_eq!(PointField::parse(f.name()), Some(f));
        }
        assert_eq!(PointField::Open.unit("USD"), "USD");
        assert_eq!(PointField::Volume.unit("USD"), "");
        assert_eq!(PointField::GapPct.unit("USD"), "%");
    }
}
