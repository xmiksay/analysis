//! Source relevance: a space default per domain, overrides per topic
//! (inherited by subtopics). The effective value of a domain for a topic is
//! the nearest topic's (self, then ancestors) override, else the space
//! default, else `normal`; at each level the longest configured suffix of the
//! domain wins (`zpravy.hn.cz` matches `hn.cz`).

pub mod repo;
pub mod routes;
pub mod service;

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use utoipa::ToSchema;
use uuid::Uuid;

use crate::domain::kinds::SourceRelevance;
use crate::domain::topics::tree::Tree;
use crate::domain::urls;
use crate::error::AppError;
use repo::{DefaultModel, OverrideModel};

/// Where an effective relevance comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Origin {
    /// An override of this topic (the asked one or an ancestor).
    Topic(Uuid),
    Space,
    Default,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Effective {
    pub relevance: SourceRelevance,
    pub origin: Origin,
    /// The configured domain that matched (`None` for the default).
    pub matched: Option<String>,
}

/// Everything needed to resolve relevance in one space, loaded once.
#[derive(Debug, Default)]
pub struct Resolver {
    tree: Tree,
    overrides: HashMap<Uuid, Vec<(String, SourceRelevance)>>,
    defaults: Vec<(String, SourceRelevance)>,
}

/// The entry with the longest domain that `domain` equals or is a subdomain of.
fn longest<'a>(
    domain: &str,
    entries: &'a [(String, SourceRelevance)],
) -> Option<&'a (String, SourceRelevance)> {
    entries
        .iter()
        .filter(|(d, _)| urls::matches_suffix(domain, d))
        .max_by_key(|(d, _)| d.len())
}

impl Resolver {
    pub fn new(
        edges: impl IntoIterator<Item = (Uuid, Option<Uuid>)>,
        overrides: impl IntoIterator<Item = (Uuid, String, SourceRelevance)>,
        defaults: Vec<(String, SourceRelevance)>,
    ) -> Self {
        let mut by_topic: HashMap<Uuid, Vec<(String, SourceRelevance)>> = HashMap::new();
        for (t, d, r) in overrides {
            by_topic.entry(t).or_default().push((d, r));
        }
        Self {
            tree: Tree::new(edges),
            overrides: by_topic,
            defaults,
        }
    }

    /// The effective relevance of a normalized `domain` in `topic` (`None`: space-wide).
    pub fn resolve(&self, domain: &str, topic: Option<Uuid>) -> Effective {
        let chain = topic.map(|t| self.tree.ancestry(t)).unwrap_or_default();
        for t in chain {
            let found = self.overrides.get(&t).and_then(|o| longest(domain, o));
            if let Some((d, r)) = found {
                return Effective {
                    relevance: *r,
                    origin: Origin::Topic(t),
                    matched: Some(d.clone()),
                };
            }
        }
        match longest(domain, &self.defaults) {
            Some((d, r)) => Effective {
                relevance: *r,
                origin: Origin::Space,
                matched: Some(d.clone()),
            },
            None => Effective {
                relevance: SourceRelevance::Normal,
                origin: Origin::Default,
                matched: None,
            },
        }
    }
}

/// A domain from a path or query: normalized, else 422 on `domain`.
pub fn domain(raw: &str) -> Result<String, AppError> {
    urls::normalize_domain(raw).ok_or_else(|| AppError::field("domain", "invalid"))
}

#[derive(Debug, Serialize, ToSchema)]
pub struct DomainRelevance {
    pub domain: String,
    pub relevance: SourceRelevance,
    pub updated_at: DateTime<Utc>,
}

impl From<DefaultModel> for DomainRelevance {
    fn from(r: DefaultModel) -> Self {
        Self {
            domain: r.domain,
            relevance: r.relevance,
            updated_at: r.updated_at,
        }
    }
}

impl From<OverrideModel> for DomainRelevance {
    fn from(r: OverrideModel) -> Self {
        Self {
            domain: r.domain,
            relevance: r.relevance,
            updated_at: r.updated_at,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OriginKind {
    Topic,
    Space,
    Default,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct EffectiveRelevance {
    /// The normalized domain.
    pub domain: String,
    pub relevance: SourceRelevance,
    /// `topic`: an override of `topic` (the asked one or an ancestor); `space`:
    /// the space default; `default`: nothing configured (`normal`).
    pub origin: OriginKind,
    pub topic: Option<String>,
    /// The configured domain that matched (a suffix of `domain`).
    pub matched: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use SourceRelevance as R;

    #[test]
    fn nearest_topic_then_space_then_normal() {
        let (root, child, leaf, other) = (
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
            Uuid::new_v4(),
        );
        let r = Resolver::new(
            [
                (root, None),
                (child, Some(root)),
                (leaf, Some(child)),
                (other, None),
            ],
            [
                (root, "hn.cz".to_string(), R::High),
                (child, "cz".to_string(), R::Low),
            ],
            vec![
                ("hn.cz".into(), R::Ignore),
                ("example.com".into(), R::Primary),
            ],
        );
        // The child's `cz` is nearer than the root's longer `hn.cz`.
        let e = r.resolve("zpravy.hn.cz", Some(leaf));
        assert_eq!((e.relevance, e.origin), (R::Low, Origin::Topic(child)));
        let e = r.resolve("zpravy.hn.cz", Some(root));
        assert_eq!(e.relevance, R::High);
        assert_eq!(e.matched.as_deref(), Some("hn.cz"));
        // No override in this branch → the space default.
        let e = r.resolve("hn.cz", Some(other));
        assert_eq!((e.relevance, e.origin), (R::Ignore, Origin::Space));
        let e = r.resolve("x.example.com", None);
        assert_eq!(e.relevance, R::Primary);
        let e = r.resolve("seznam.cz", Some(other));
        assert_eq!(
            (e.relevance, e.origin, e.matched),
            (R::Normal, Origin::Default, None)
        );
        // `ihn.cz` is not a subdomain of `hn.cz`.
        assert_eq!(r.resolve("ihn.cz", None).origin, Origin::Default);
    }

    #[test]
    fn longest_suffix_wins_within_a_level() {
        let r = Resolver::new(
            [],
            [],
            vec![
                ("cz".into(), R::Low),
                ("hn.cz".into(), R::High),
                ("zpravy.hn.cz".into(), R::Primary),
            ],
        );
        assert_eq!(r.resolve("a.zpravy.hn.cz", None).relevance, R::Primary);
        assert_eq!(r.resolve("byznys.hn.cz", None).relevance, R::High);
        assert_eq!(r.resolve("seznam.cz", None).relevance, R::Low);
    }
}
