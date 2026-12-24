//! The tools: name, who may call them, a short description, key arguments and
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

const SLUG: (&str, &str) = ("slug", "Slug");
const TOPIC: (&str, &str) = ("topic", "Topic slug");
const PAGE: (&str, &str) = ("slug", "Overview page slug");
const NEWS_ID: (&str, &str) = ("id", "News id (UUID)");
const ATTACHMENT_ID: (&str, &str) = ("id", "Attachment id (UUID)");
const SERIES: (&str, &str) = ("slug", "Series slug");
const DOMAIN: (&str, &str) = ("domain", "Exact domain, e.g. `www.example.com`");
const FEED_URL: (&str, &str) = ("url", "Feed URL");

const fn tool(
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
const fn with_space(def: ToolDef, op: &'static str) -> ToolDef {
    ToolDef {
        shared: Some(op),
        ..def
    }
}

use Access::{Read, Remove, Write};

/// Writes merge: omitted fields keep their value, `null` clears (or resets to
/// the default), `[]` empties a list.
pub static TOOLS: &[ToolDef] = &[
    // Read
    tool(
        "list_skills",
        Read,
        "Stored procedures for this space (no bodies). Load the one that fits the task with get_skill.",
        &[],
        Some("list_skills"),
    ),
    tool(
        "get_skill",
        Read,
        "A skill with its markdown body.",
        &[SLUG],
        Some("get_skill"),
    ),
    tool(
        "list_tags",
        Read,
        "All tags; each description says when to use the tag.",
        &[],
        Some("list_tags"),
    ),
    with_space(
        tool(
            "list_topics",
            Read,
            "The whole topic tree as a flat list (`parent_id` links it); `space`: a followed space's.",
            &[],
            Some("list_topics"),
        ),
        "list_shared_topics",
    ),
    with_space(
        tool(
            "get_topic",
            Read,
            "A topic with its overview page summaries, review and their staleness; `space`: a followed space's topic.",
            &[SLUG],
            Some("get_topic"),
        ),
        "get_shared_topic",
    ),
    with_space(
        tool(
            "get_overview_page",
            Read,
            "An overview page's current version and staleness; `space`: a followed space's page.",
            &[TOPIC, PAGE],
            Some("get_overview_page"),
        ),
        "get_shared_page",
    ),
    tool(
        "list_news",
        Read,
        "News items, newest first, filtered (limit 1–200, default 50).",
        &[],
        Some("list_news"),
    ),
    tool(
        "get_news",
        Read,
        "A news item with its article, topics and analyses.",
        &[NEWS_ID],
        Some("get_news"),
    ),
    tool(
        "get_attachment",
        Read,
        "An attachment: metadata, backlinks and a document's (PDF, text, HTML) extracted markdown in pages (offset/limit in chars, default 40000; next_offset). No file bytes.",
        &[ATTACHMENT_ID],
        Some("get_attachment"),
    ),
    with_space(
        tool(
            "list_analyses",
            Read,
            "Analyses, newest update first (default status active; limit 1–200, default 50); `space`: a followed space's, then only topic, q, limit, offset (any other filter is refused).",
            &[],
            Some("list_analyses"),
        ),
        "list_shared_analyses",
    ),
    with_space(
        tool(
            "get_analysis",
            Read,
            "An analysis with topics, cited sources, news and supersede links; `space`: a followed space's.",
            &[SLUG],
            Some("get_analysis"),
        ),
        "get_shared_analysis",
    ),
    tool(
        "search",
        Read,
        "Full-text search over analyses, news, overview pages, attachments, topics; `spaces`: followed ones too (limit 1–50, default 20).",
        &[],
        Some("search"),
    ),
    tool(
        "list_followed_spaces",
        Read,
        "The spaces this one follows: their slugs are the `space` of the read tools and the `spaces` of search.",
        &[],
        Some("list_follows"),
    ),
    tool(
        "work_queue",
        Read,
        "What needs work: untriaged news, stale overview pages and reviews.",
        &[],
        Some("work_queue"),
    ),
    tool(
        "list_feeds",
        Read,
        "All RSS / Atom feeds with poll state.",
        &[],
        Some("list_feeds"),
    ),
    tool(
        "list_sources",
        Read,
        "Stored source records (relevance, fetch settings) by domain (limit 1–200, default 50).",
        &[],
        Some("list_sources"),
    ),
    tool(
        "get_source",
        Read,
        "The source record of exactly this domain, or its defaults (`configured: false`).",
        &[DOMAIN],
        Some("get_source"),
    ),
    tool(
        "list_series",
        Read,
        "Time series (slug, name, unit, topics, point count); `topic` filter incl. subtopics.",
        &[],
        Some("list_series"),
    ),
    tool(
        "get_series",
        Read,
        "A time series with its topics, point count and first / last point.",
        &[SERIES],
        Some("get_series"),
    ),
    tool(
        "get_points",
        Read,
        "A series' points (with OHLCV) in a period (from/to: date, RFC 3339, now, -30d/-1y), raw or bucketed (day/week/month, fn); `field` close/open/high/low/volume/gap_pct.",
        &[SERIES],
        Some("get_points"),
    ),
    tool(
        "query_series",
        Read,
        "One number over a period (fn avg/min/max/first/last/change/change_pct of a `field`; gap_max; gaps ≥ `threshold` %) with the points it rests on, to cite.",
        &[SERIES],
        Some("query_series"),
    ),
    tool(
        "series_snapshot",
        Read,
        "≤ 50 series as a table: last value, change 1d/1m/1y/5y (`%` series in pb), 52w range, volume ×3m avg, max gap 1m. `topic` (incl. subtopics) or `series` (a,b).",
        &[],
        Some("series_snapshot"),
    ),
    // Write
    tool(
        "upsert_tag",
        Write,
        "Create or update a tag (merge). `name` is required for a new tag.",
        &[SLUG],
        Some("upsert_tag"),
    ),
    tool(
        "upsert_topic",
        Write,
        "Create or update a topic (merge). `title` is required for a new topic.",
        &[SLUG],
        Some("upsert_topic"),
    ),
    tool(
        "triage_news",
        Write,
        "Set a news item's topics, tags and/or status (`ignored`, or `new` to restore); omitted fields kept. Linking topics marks a new item triaged.",
        &[NEWS_ID],
        Some("triage_news"),
    ),
    tool(
        "upsert_news",
        Write,
        "Insert or update a news item keyed by its canonical URL (merge).",
        &[],
        Some("upsert_news"),
    ),
    tool(
        "refetch_article",
        Write,
        "Queue the news item's article for fetching again.",
        &[NEWS_ID],
        Some("refetch_article"),
    ),
    tool(
        "upsert_analysis",
        Write,
        "Create or update an analysis (merge, link sets included). A new one needs title, body, relevance, impact, confidence, topics.",
        &[SLUG],
        Some("upsert_analysis"),
    ),
    tool(
        "upsert_overview_page",
        Write,
        "Create or update a topic's overview page (merge); a changed summary or body stores a new version.",
        &[TOPIC, PAGE],
        Some("upsert_overview_page"),
    ),
    tool(
        "upsert_review",
        Write,
        "Create or update a topic's review digest (merge); a changed summary or body stores a new version.",
        &[TOPIC],
        Some("upsert_review"),
    ),
    tool(
        "upsert_feed",
        Write,
        "Create or update a feed keyed by URL (merge). A new feed is polled at once.",
        &[],
        Some("upsert_feed"),
    ),
    tool(
        "set_source",
        Write,
        "Set a domain's relevance and fetch settings (merge; `null` resets a field to its default).",
        &[DOMAIN],
        Some("put_source"),
    ),
    tool(
        "refetch_source_articles",
        Write,
        "Queue the articles of every non-ignored news item of exactly this domain for fetching again.",
        &[DOMAIN],
        Some("refetch_source_articles"),
    ),
    tool(
        "upsert_series",
        Write,
        "Create or update a time series (merge). `name` is required for a new series; `topics` replaces the links.",
        &[SERIES],
        Some("upsert_series"),
    ),
    tool(
        "write_points",
        Write,
        "Upsert up to 10000 points `{ts, value, open?, high?, low?, volume?}` of a series by time, whole (ts: RFC 3339 or YYYY-MM-DD = 00:00 UTC; value = close).",
        &[SERIES],
        Some("write_points"),
    ),
    // Remove
    tool("remove_tag", Remove, "Delete a tag.", &[SLUG], None),
    tool(
        "remove_series",
        Remove,
        "Delete a time series with all its points.",
        &[SERIES],
        None,
    ),
    tool(
        "delete_points",
        Remove,
        "Delete a series' points in a period (`from` and/or `to`).",
        &[SERIES],
        Some("delete_points"),
    ),
    tool(
        "remove_topic",
        Remove,
        "Delete a topic (no children) with its overview pages and review; linked news / analyses stay.",
        &[SLUG],
        None,
    ),
    tool(
        "remove_analysis",
        Remove,
        "Delete an analysis.",
        &[SLUG],
        None,
    ),
    tool(
        "remove_overview_page",
        Remove,
        "Delete an overview page with its versions.",
        &[TOPIC, PAGE],
        None,
    ),
    tool(
        "remove_feed",
        Remove,
        "Delete a feed; its news stay.",
        &[FEED_URL],
        None,
    ),
    tool(
        "remove_source",
        Remove,
        "Delete a domain's source record (back to the defaults).",
        &[DOMAIN],
        None,
    ),
];

pub fn find(name: &str) -> Option<&'static ToolDef> {
    TOOLS.iter().find(|t| t.name == name)
}
