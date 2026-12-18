//! Sources: one space-global record per source domain — its relevance
//! (credibility) and what the article fetcher does for the site (CSS include /
//! exclude selectors, the `.md` URL variant, a `User-Agent` /
//! `Accept-Language`, or no fetching at all). Keyed by the normalized domain
//! and matched **exactly** (`news.example.com` does not use `example.com`'s
//! record); a domain without a record has the defaults (`normal`, fetched, no
//! selectors, no variant, no custom headers). `ignore` stores new news of the
//! domain `ignored` and disables article fetching like `fetch_articles = false`.

pub mod repo;
pub mod routes;
mod rules;
pub mod service;
mod validate;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::domain::kinds::SourceRelevance;
use crate::domain::urls;
use crate::error::AppError;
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

fn yes() -> bool {
    true
}

fn normal() -> SourceRelevance {
    SourceRelevance::Normal
}

/// A domain from a path: normalized, else 422 on `domain`.
pub fn domain(raw: &str) -> Result<String, AppError> {
    urls::normalize_domain(raw).ok_or_else(|| AppError::field("domain", "invalid"))
}

/// A whole record (`PUT` replaces every field; omitted ones take the default).
#[derive(Debug, Deserialize, ToSchema)]
pub struct SourceInput {
    /// Credibility of the source (default `normal`); `ignore` also disables
    /// article fetching.
    #[serde(default = "normal")]
    pub relevance: SourceRelevance,
    /// CSS selectors (≤ 20, each ≤ 200 characters): only the content of
    /// matching elements of a fetched page is kept (not applied to feed content).
    #[serde(default)]
    pub include: Vec<String>,
    /// CSS selectors (≤ 20, each ≤ 200 characters): the content of matching
    /// elements is dropped (wins over `include`).
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Request the page's `.md` URL first (default `false`).
    #[serde(default)]
    pub try_md_variant: bool,
    /// Replaces the default `User-Agent` of article fetches (printable ASCII, ≤ 200).
    #[serde(default)]
    pub user_agent: Option<String>,
    /// Sent as `Accept-Language` with article fetches (e.g. `cs, en;q=0.8`; ≤ 100).
    #[serde(default)]
    pub accept_language: Option<String>,
    /// `false`: articles of the site are never fetched (default `true`).
    #[serde(default = "yes")]
    pub fetch_articles: bool,
}

impl Default for SourceInput {
    fn default() -> Self {
        Self {
            relevance: normal(),
            include: Vec::new(),
            exclude: Vec::new(),
            try_md_variant: false,
            user_agent: None,
            accept_language: None,
            fetch_articles: true,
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
            configured: true,
            created_at: Some(m.created_at),
            updated_at: Some(m.updated_at),
        }
    }
}

impl SourceView {
    /// The defaults of a domain without a record.
    pub fn unconfigured(domain: String) -> Self {
        let d = SourceInput::default();
        Self {
            domain,
            relevance: d.relevance,
            include: d.include,
            exclude: d.exclude,
            try_md_variant: d.try_md_variant,
            user_agent: d.user_agent,
            accept_language: d.accept_language,
            fetch_articles: d.fetch_articles,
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
