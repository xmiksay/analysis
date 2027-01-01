//! Sources: one space-global record per source domain — its relevance
//! (credibility) and what the article fetcher does for the site (CSS include /
//! exclude selectors, the `.md` URL variant, a `User-Agent` /
//! `Accept-Language`, or no fetching at all). Keyed by the normalized domain
//! and matched **exactly** (`news.example.com` does not use `example.com`'s
//! record); a domain without a record has the defaults (`normal`, fetched, no
//! selectors, no variant, no custom headers, images proxied). `ignore` stores new news of the
//! domain `ignored` and disables article fetching like `fetch_articles = false`.

pub mod repo;
pub mod routes;
mod rules;
pub mod service;
mod validate;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::domain::kinds::{SourceImages, SourceRelevance};
use crate::domain::urls;
use crate::error::AppError;
use crate::patch::Patch;
use repo::SourceModel;
pub use rules::{SiteRules, Sites};
pub use validate::{Valid, accept_language_ok, validate};

/// Include / exclude selectors per record.
pub const SELECTORS_MAX: usize = 20;
/// Characters of one selector.
pub const SELECTOR_MAX: usize = 200;
pub const USER_AGENT_MAX: usize = 200;
pub const ACCEPT_LANGUAGE_MAX: usize = 100;
/// Records per space (every poll loads all of them).
pub const MAX_SOURCES: u64 = 500;

/// A domain from a path: normalized, else 422 on `domain`.
pub fn domain(raw: &str) -> Result<String, AppError> {
    urls::normalize_domain(raw).ok_or_else(|| AppError::field("domain", "invalid"))
}

/// A partial write: an omitted field is kept (the default for a new record),
/// `null` resets it to the default (see [`Patch`]).
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SourceInput {
    /// Credibility of the source (default `normal`); `ignore` also disables
    /// article fetching.
    #[serde(default)]
    #[schema(value_type = Option<SourceRelevance>)]
    pub relevance: Patch<SourceRelevance>,
    /// CSS selectors (≤ 20, each ≤ 200 characters): only the content of
    /// matching elements of a fetched page is kept (not applied to feed
    /// content). Default none.
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub include: Patch<Vec<String>>,
    /// CSS selectors (≤ 20, each ≤ 200 characters): the content of matching
    /// elements is dropped (wins over `include`). Default none.
    #[serde(default)]
    #[schema(value_type = Option<Vec<String>>)]
    pub exclude: Patch<Vec<String>>,
    /// Request the page's `.md` URL first (default `false`).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub try_md_variant: Patch<bool>,
    /// Replaces the default `User-Agent` of article fetches and of polls of a
    /// feed on the domain (printable ASCII, ≤ 200; default none).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub user_agent: Patch<String>,
    /// Sent as `Accept-Language` with article fetches and feed polls (e.g. `cs, en;q=0.8`;
    /// ≤ 100; default none).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub accept_language: Patch<String>,
    /// `false`: articles of the site are never fetched (default `true`).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub fetch_articles: Patch<bool>,
    /// The images of the site's articles: `proxy` (default) — served through
    /// `/api/media/{key}`, `store` — the same, but downloaded once and served
    /// from the blob storage (without one: `proxy`), `link` — plain links.
    /// Applies to articles stored later (a refetch re-applies it).
    #[serde(default)]
    #[schema(value_type = Option<SourceImages>)]
    pub images: Patch<SourceImages>,
}

/// Every setting of a source record (a write's merged result, before [`validate`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceSettings {
    pub relevance: SourceRelevance,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub try_md_variant: bool,
    pub user_agent: Option<String>,
    pub accept_language: Option<String>,
    pub fetch_articles: bool,
    pub images: SourceImages,
}

impl Default for SourceSettings {
    fn default() -> Self {
        Self {
            relevance: SourceRelevance::Normal,
            include: Vec::new(),
            exclude: Vec::new(),
            try_md_variant: false,
            user_agent: None,
            accept_language: None,
            fetch_articles: true,
            images: SourceImages::Proxy,
        }
    }
}

impl From<SourceModel> for SourceSettings {
    fn from(m: SourceModel) -> Self {
        Self {
            relevance: m.relevance,
            include: m.include,
            exclude: m.exclude,
            try_md_variant: m.try_md_variant,
            user_agent: m.user_agent,
            accept_language: m.accept_language,
            fetch_articles: m.fetch_articles,
            images: m.images,
        }
    }
}

impl SourceInput {
    /// The input merged over `current` (the defaults for a new record).
    pub fn merge(self, current: Option<SourceSettings>) -> SourceSettings {
        let d = SourceSettings::default();
        let c = current.unwrap_or_default();
        SourceSettings {
            relevance: self.relevance.or_default(Some(c.relevance), || d.relevance),
            include: self.include.or_empty(Some(c.include)),
            exclude: self.exclude.or_empty(Some(c.exclude)),
            try_md_variant: self.try_md_variant.or_empty(Some(c.try_md_variant)),
            user_agent: self.user_agent.or_keep(c.user_agent),
            accept_language: self.accept_language.or_keep(c.accept_language),
            fetch_articles: self
                .fetch_articles
                .or_default(Some(c.fetch_articles), || d.fetch_articles),
            images: self.images.or_default(Some(c.images), || d.images),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct SourceView {
    /// The normalized domain (exactly this host, not its subdomains).
    pub domain: String,
    pub relevance: SourceRelevance,
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    pub try_md_variant: bool,
    pub user_agent: Option<String>,
    pub accept_language: Option<String>,
    pub fetch_articles: bool,
    pub images: SourceImages,
    /// `false`: no stored record, every field is the default (and the times null).
    pub configured: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

impl From<SourceModel> for SourceView {
    fn from(m: SourceModel) -> Self {
        Self {
            domain: m.domain,
            relevance: m.relevance,
            include: m.include,
            exclude: m.exclude,
            try_md_variant: m.try_md_variant,
            user_agent: m.user_agent,
            accept_language: m.accept_language,
            fetch_articles: m.fetch_articles,
            images: m.images,
            configured: true,
            created_at: Some(m.created_at),
            updated_at: Some(m.updated_at),
        }
    }
}

impl SourceView {
    /// The defaults of a domain without a record.
    pub fn unconfigured(domain: String) -> Self {
        let d = SourceSettings::default();
        Self {
            domain,
            relevance: d.relevance,
            include: d.include,
            exclude: d.exclude,
            try_md_variant: d.try_md_variant,
            user_agent: d.user_agent,
            accept_language: d.accept_language,
            fetch_articles: d.fetch_articles,
            images: d.images,
            configured: false,
            created_at: None,
            updated_at: None,
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct RefetchQueued {
    /// News items whose article became `pending`.
    pub count: u64,
}

#[cfg(test)]
mod tests;
