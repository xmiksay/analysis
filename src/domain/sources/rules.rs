//! A source record as the article fetcher and the feed parser use it.

use std::collections::HashMap;

use super::repo::SourceModel;
use crate::domain::kinds::{SourceImages, SourceRelevance};
use crate::ingest::convert::{Filter, Selector};

/// One record as the fetcher uses it (the defaults for a domain without one).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiteRules {
    pub relevance: SourceRelevance,
    pub filter: Filter,
    pub try_md_variant: bool,
    pub user_agent: Option<String>,
    pub accept_language: Option<String>,
    pub fetch_articles: bool,
    pub images: SourceImages,
}

impl Default for SiteRules {
    fn default() -> Self {
        Self {
            relevance: SourceRelevance::Normal,
            filter: Filter::default(),
            try_md_variant: false,
            user_agent: None,
            accept_language: None,
            fetch_articles: true,
            images: SourceImages::Proxy,
        }
    }
}

impl SiteRules {
    /// Articles of the site are fetched: not disabled, not an ignored source.
    pub fn fetches(&self) -> bool {
        self.fetch_articles && self.relevance != SourceRelevance::Ignore
    }
}

impl From<SourceModel> for SiteRules {
    fn from(m: SourceModel) -> Self {
        // Validated at save: a selector refused now (a stricter parser) is left out.
        let parse = |list: &[String]| {
            list.iter()
                .filter_map(|s| match Selector::parse(s) {
                    Ok(sel) => Some(sel),
                    Err(e) => {
                        tracing::warn!(domain = %m.domain, error = %e, "stored selector skipped");
                        None
                    }
                })
                .collect::<Vec<_>>()
        };
        let filter = Filter {
            include: parse(&m.include),
            exclude: parse(&m.exclude),
        };
        Self {
            relevance: m.relevance,
            filter,
            try_md_variant: m.try_md_variant,
            user_agent: m.user_agent,
            accept_language: m.accept_language,
            fetch_articles: m.fetch_articles,
            images: m.images,
        }
    }
}

/// Every record of a space by domain, loaded once (a feed poll).
#[derive(Clone, Debug, Default)]
pub struct Sites(HashMap<String, SiteRules>);

impl Sites {
    pub fn new(rules: impl IntoIterator<Item = (String, SiteRules)>) -> Self {
        Self(rules.into_iter().collect())
    }

    /// The record of exactly the normalized `domain`.
    pub fn for_domain(&self, domain: &str) -> Option<&SiteRules> {
        self.0.get(domain)
    }
}
