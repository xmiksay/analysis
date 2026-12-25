//! The tools ([`TOOLS`], one table: `tools.rs`): name, who may call them, a short description, key arguments and
//! the REST operation whose inputs / response they share (`schema.rs`).

use crate::space::role::Role;

/// Who sees and may call a tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Access {
    /// viewer+
    Read,
    /// editor+
    Write,
    /// editor+, only while the space's `mcp_remove_tools` is on.
    Remove,
}

impl Access {
    pub fn allows(self, role: Role, remove_tools: bool) -> bool {
        match self {
            Self::Read => role >= Role::Viewer,
            Self::Write => role >= Role::Editor,
            Self::Remove => role >= Role::Editor && remove_tools,
        }
    }
}

pub struct ToolDef {
    pub name: &'static str,
    pub access: Access,
    pub description: &'static str,
    /// Required string arguments that name the record (REST: path segments).
    pub keys: &'static [(&'static str, &'static str)],
    /// The REST operation (`operationId`): its query parameters / body fields
    /// are the other arguments, its `200` body the result.
    pub op: Option<&'static str>,
    /// The reader operation of a followed space (`/api/shared/{space}/…`):
    /// with the optional `space` argument the tool calls it instead.
    pub shared: Option<&'static str>,
}

pub(super) const SLUG: (&str, &str) = ("slug", "Slug");
pub(super) const TOPIC: (&str, &str) = ("topic", "Topic slug");
pub(super) const PAGE: (&str, &str) = ("slug", "Overview page slug");
pub(super) const NEWS_ID: (&str, &str) = ("id", "News id (UUID)");
pub(super) const ATTACHMENT_ID: (&str, &str) = ("id", "Attachment id (UUID)");
pub(super) const SERIES: (&str, &str) = ("slug", "Series slug");
pub(super) const DOMAIN: (&str, &str) = ("domain", "Exact domain, e.g. `www.example.com`");
pub(super) const FEED_URL: (&str, &str) = ("url", "Feed URL");
pub(super) const RUN: (&str, &str) = (
    "run",
    "The run's start, RFC 3339 (e.g. `2026-12-25T06:00:00Z`)",
);

pub(super) const fn tool(
    name: &'static str,
    access: Access,
    description: &'static str,
    keys: &'static [(&'static str, &'static str)],
    op: Option<&'static str>,
) -> ToolDef {
    ToolDef {
        name,
        access,
        description,
        keys,
        op,
        shared: None,
    }
}

/// `def` with an optional `space` argument: a followed space's `op`.
pub(super) const fn with_space(def: ToolDef, op: &'static str) -> ToolDef {
    ToolDef {
        shared: Some(op),
        ..def
    }
}

mod tools;

pub use tools::TOOLS;

pub fn find(name: &str) -> Option<&'static ToolDef> {
    TOOLS.iter().find(|t| t.name == name)
}
