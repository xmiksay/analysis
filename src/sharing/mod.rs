//! Public and shared spaces (phase 11, [`docs/api/spaces.md`]): a space's
//! visibility and indexing, read grants (the publisher's decision) and
//! follows (the reader's), reads of a followed space's topics, overview
//! pages and analyses ([`read`], through a [`scope::ReadScope`]), their texts
//! made readable outside the publisher ([`rewrite`]) and the public pages on
//! the base host ([`public`]). Trust is managed by owners over REST only
//! (sessions, never API tokens or MCP).
//!
//! Layers: [`repo`] (data access), [`service`] (the trust rules) + [`scope`]
//! + [`read`] (the shared views), [`routes`] and [`public`] (HTTP).
//!
//! [`docs/api/spaces.md`]: https://github.com/xmiksay/analysis/blob/master/docs/api/spaces.md

pub mod public;
pub mod read;
pub mod repo;
pub mod rewrite;
pub mod routes;
pub mod scope;
pub mod service;
pub mod views;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::patch::Patch;
use crate::space::visibility::Visibility;

/// Grants a publisher gives at most.
pub const MAX_GRANTS: u64 = 100;
/// Spaces a reader follows at most.
pub const MAX_FOLLOWS: u64 = 100;
/// Characters of a space's public description.
pub const DESCRIPTION_MAX: usize = 500;

/// Another space, as the trust lists show it.
#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct SpaceRef {
    pub slug: String,
    pub name: String,
}

/// Why a follow is valid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum FollowVia {
    /// The publisher granted read to the reader.
    Grant,
    /// The publisher is public (no grant).
    Public,
}

/// A read grant the space gave.
#[derive(Debug, Serialize, ToSchema)]
pub struct GrantView {
    /// The reader space's slug.
    pub reader: String,
    /// Its name, only once it follows (a grant must not disclose the name
    /// of a private space).
    pub name: Option<String>,
    /// The reader accepted it (follows the space).
    pub followed: bool,
    pub created_at: DateTime<Utc>,
}

/// A grant offered to the space that it does not follow yet.
#[derive(Debug, Serialize, ToSchema)]
pub struct OfferView {
    pub publisher: SpaceRef,
    pub description: String,
    pub created_at: DateTime<Utc>,
}

/// A space this one follows.
#[derive(Debug, Serialize, ToSchema)]
pub struct FollowView {
    pub publisher: SpaceRef,
    pub description: String,
    pub via: FollowVia,
    pub created_at: DateTime<Utc>,
}

/// A space that follows this one.
#[derive(Debug, Serialize, ToSchema)]
pub struct FollowerView {
    pub reader: SpaceRef,
    pub via: FollowVia,
    pub created_at: DateTime<Utc>,
}

/// A public space of the directory (an owner's view: whether it follows it).
#[derive(Debug, Serialize, ToSchema)]
pub struct DirectoryEntry {
    pub space: SpaceRef,
    pub description: String,
    pub followed: bool,
}

/// A public space on the base host's landing page.
#[derive(Debug, Serialize, ToSchema)]
pub struct PublicSpace {
    pub slug: String,
    pub name: String,
    pub description: String,
    /// Its public pages: `{base origin}/p/{slug}/`.
    pub url: String,
}

/// `PUT /api/sharing`: a merge (omitted kept).
#[derive(Debug, Default, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SharingInput {
    /// `private` / `public` (`null`: `private`). Back to private ends the
    /// follows that have no grant.
    #[serde(default)]
    #[schema(value_type = Option<Visibility>)]
    pub visibility: Patch<Visibility>,
    /// The public pages may be indexed (`null`: `false`).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub indexable: Patch<bool>,
    /// One line for the public directory, ≤ 500 chars (`null`: empty).
    #[serde(default)]
    #[schema(value_type = Option<String>)]
    pub description: Patch<String>,
    /// Followers (and the public pages) read the `triaged` / `analyzed` news
    /// as metadata + link (`null`: `false`).
    #[serde(default)]
    #[schema(value_type = Option<bool>)]
    pub share_news: Patch<bool>,
}

/// `POST /api/sharing/grants`.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct GrantInput {
    /// The reader space's slug.
    pub reader: String,
}
