//! Spaces (`{slug}.{base host}`): rename / MCP switch, delete, settings, members,
//! invitations, API tokens. Layers: [`repo`] (the only data access), [`service`]
//! (rules and transactions), [`routes`] (HTTP) and [`cli`] (the instance
//! admin's commands; spaces are created only there). Pure rules: [`slug`],
//! [`role`], [`access`]; [`scope`] holds the role extractors.

pub mod access;
pub mod cli;
pub mod repo;
pub mod role;
pub mod routes;
pub mod scope;
pub mod service;
pub mod slug;
pub mod visibility;

use serde::Serialize;
use utoipa::ToSchema;

use repo::SpaceModel;

pub const NAME_MAX: usize = 100;

#[derive(Debug, Serialize, ToSchema)]
pub struct SpaceInfo {
    pub slug: String,
    pub name: String,
    /// Roles come from the IdP (`idp` access mode): members and invitations
    /// cannot be managed in the app.
    pub managed_by_idp: bool,
    /// The MCP server lists and allows its `remove_*` tools (set by admins;
    /// REST deletes do not depend on it).
    pub mcp_remove_tools: bool,
    /// The MCP server's `tools/list` carries each tool's `outputSchema`
    /// (results are structured either way).
    pub mcp_output_schemas: bool,
    /// `private` or `public` (phase 11; set by owners).
    pub visibility: visibility::Visibility,
    /// The public pages may be indexed by search engines.
    pub indexable: bool,
    /// The public directory's line about the space.
    pub description: String,
    /// Followers (and the public pages) read its triaged news (phase 15; set
    /// by owners).
    pub share_news: bool,
}

impl From<&SpaceModel> for SpaceInfo {
    fn from(s: &SpaceModel) -> Self {
        Self {
            slug: s.slug.clone(),
            name: s.name.clone(),
            managed_by_idp: s.access_mode == access::AccessMode::Idp,
            mcp_remove_tools: s.mcp_remove_tools,
            mcp_output_schemas: s.mcp_output_schemas,
            visibility: s.visibility,
            indexable: s.indexable,
            description: s.description.clone(),
            share_news: s.share_news,
        }
    }
}
