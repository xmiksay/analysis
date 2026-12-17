//! Source relevance: a space default per domain, overrides per topic
//! (inherited by subtopics). The effective value of a domain for a topic is
//! the nearest topic's (self, then ancestors) override, else the space
//! default, else `normal`; at each level the longest configured suffix of the
//! domain wins (`zpravy.hn.cz` matches `hn.cz`).

pub mod routes;

use std::collections::HashMap;

use sea_orm::sea_query::OnConflict;
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, EntityTrait, QueryFilter, QueryOrder,
    QuerySelect, TransactionTrait,
};
use uuid::Uuid;

use crate::domain::kinds::SourceRelevance;
use crate::domain::topics::tree::Tree;
use crate::domain::{sql, topics, urls};
use crate::entity::{source_relevance, topic, topic_source_relevance};
use crate::error::AppError;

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

    /// Loads the space's topic tree, overrides and defaults.
    pub async fn load(db: &impl ConnectionTrait, space_id: Uuid) -> Result<Self, AppError> {
        let edges: Vec<(Uuid, Option<Uuid>)> = topic::Entity::find()
            .select_only()
            .column(topic::Column::Id)
            .column(topic::Column::ParentId)
            .filter(topic::Column::SpaceId.eq(space_id))
            .into_tuple()
            .all(db)
            .await?;
        let overrides = topic_source_relevance::Entity::find()
            .filter(topic_source_relevance::Column::SpaceId.eq(space_id))
            .all(db)
            .await?
            .into_iter()
            .map(|o| (o.topic_id, o.domain, o.relevance));
        let defaults = space_defaults(db, space_id).await?;
        Ok(Self::new(edges, overrides, defaults))
    }
}

async fn space_defaults(
    db: &impl ConnectionTrait,
    space_id: Uuid,
) -> Result<Vec<(String, SourceRelevance)>, AppError> {
    Ok(source_relevance::Entity::find()
        .filter(source_relevance::Column::SpaceId.eq(space_id))
        .order_by_asc(source_relevance::Column::Domain)
        .all(db)
        .await?
        .into_iter()
        .map(|d| (d.domain, d.relevance))
        .collect())
}

/// The space default of `domain` (longest suffix), without topics: the ignore
/// rule at insert.
pub async fn space_default(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
) -> Result<SourceRelevance, AppError> {
    let found = source_relevance::Entity::find()
        .filter(source_relevance::Column::SpaceId.eq(space_id))
        .filter(source_relevance::Column::Domain.is_in(urls::suffixes(domain)))
        .all(db)
        .await?
        .into_iter()
        .max_by_key(|d| d.domain.len());
    Ok(found.map_or(SourceRelevance::Normal, |d| d.relevance))
}

/// A domain from a path or query: normalized, else 422 on `domain`.
pub fn domain(raw: &str) -> Result<String, AppError> {
    urls::normalize_domain(raw).ok_or_else(|| AppError::field("domain", "invalid"))
}

pub async fn set_default(
    db: &impl ConnectionTrait,
    space_id: Uuid,
    domain: &str,
    relevance: SourceRelevance,
) -> Result<source_relevance::Model, AppError> {
    let row = source_relevance::Model {
        space_id,
        domain: domain.to_string(),
        relevance,
        updated_at: chrono::Utc::now(),
    };
    source_relevance::Entity::insert(source_relevance::ActiveModel::from(row.clone()))
        .on_conflict(
            OnConflict::columns([
                source_relevance::Column::SpaceId,
                source_relevance::Column::Domain,
            ])
            .update_columns([
                source_relevance::Column::Relevance,
                source_relevance::Column::UpdatedAt,
            ])
            .to_owned(),
        )
        .exec(db)
        .await?;
    Ok(row)
}

/// Sets the override of `domain` in the topic `topic_slug`, holding `topics`
/// shared so the topic cannot be deleted in between.
pub async fn set_override(
    db: &DatabaseConnection,
    space_id: Uuid,
    topic_slug: &str,
    domain: &str,
    relevance: SourceRelevance,
) -> Result<topic_source_relevance::Model, AppError> {
    let txn = db.begin().await?;
    sql::lock_shared(&txn, space_id, "topics").await?;
    let topic_id = topics::find(&txn, space_id, topic_slug).await?.id;
    let row = topic_source_relevance::Model {
        space_id,
        topic_id,
        domain: domain.to_string(),
        relevance,
        updated_at: chrono::Utc::now(),
    };
    topic_source_relevance::Entity::insert(topic_source_relevance::ActiveModel::from(row.clone()))
        .on_conflict(
            OnConflict::columns([
                topic_source_relevance::Column::TopicId,
                topic_source_relevance::Column::Domain,
            ])
            .update_columns([
                topic_source_relevance::Column::Relevance,
                topic_source_relevance::Column::UpdatedAt,
            ])
            .to_owned(),
        )
        .exec(&txn)
        .await?;
    txn.commit().await?;
    Ok(row)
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
