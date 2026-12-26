use sea_orm::entity::prelude::*;

use crate::space::access::AccessMode;
use crate::space::role::Role;
use crate::space::visibility::Visibility;

/// A space with its own OIDC provider, optional SMTP and access policy.
/// `oidc_client_secret` and `smtp_url` are encrypted (`crypto.rs`).
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "spaces")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub id: Uuid,
    #[sea_orm(unique)]
    pub slug: String,
    pub name: String,
    pub oidc_issuer: String,
    pub oidc_client_id: String,
    pub oidc_client_secret: Vec<u8>,
    /// Set together with `smtp_from` (DB check).
    pub smtp_url: Option<Vec<u8>>,
    pub smtp_from: Option<String>,
    pub access_mode: AccessMode,
    /// `viewer` or `editor` (DB check): the role an `open` space gives on first access.
    pub default_role: Role,
    /// Lowercase; empty = any e-mail (`open` mode only).
    pub allowed_email_domains: Vec<String>,
    pub created_at: DateTimeUtc,
    /// The MCP server lists and allows its `remove_*` tools (default `false`).
    pub mcp_remove_tools: bool,
    /// The MCP server's `tools/list` carries output schemas (default `false`).
    pub mcp_output_schemas: bool,
    /// `private` (default) or `public`: readable by anyone on the web and by
    /// any space that follows it without a grant (phase 11).
    pub visibility: Visibility,
    /// The public pages may be indexed (`index`, canonical URLs, a sitemap).
    pub indexable: bool,
    /// One line for the public directory (≤ 500 chars).
    pub description: String,
    /// Followers (and the public pages) read its `triaged` / `analyzed` news
    /// (phase 15, default `false`).
    pub share_news: bool,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {
    #[sea_orm(has_many = "super::user::Entity")]
    User,
}

impl Related<super::user::Entity> for Entity {
    fn to() -> RelationDef {
        Relation::User.def()
    }
}

impl ActiveModelBehavior for ActiveModel {}
