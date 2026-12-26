//! The MCP server at `/api/mcp` on a space host: `rmcp`'s Streamable HTTP
//! transport, stateless (no sessions; a fresh server per request) with JSON
//! responses. The request passes the auth layer like any route (Bearer API
//! token or session cookie), [`serve`] resolves the caller's scope (viewer+)
//! and the space's switches once, and every tool calls the REST handler of
//! the same operation (`dispatch.rs`). A route layer: no business logic here.

mod build;
mod catalog;
mod dispatch;
mod schema;
#[cfg(test)]
mod tests;

use std::sync::Arc;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::response::{IntoResponse, Response};
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, Implementation, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};

pub use self::build::output_schema;
use self::catalog::{TOOLS, ToolDef};
use self::dispatch::{Args, Failure};
use crate::app::AppState;
use crate::space::role::Role;
use crate::space::scope::{self, SpaceScope};

const INSTRUCTIONS: &str = "Analysis storage of one space: topics (a tree), news \
ingested from RSS feeds, sourced analyses, per-topic overview pages and a review \
digest (versioned, flagged stale when newer analyses exist), and per-domain source \
settings. The system never runs an LLM: you do the reading and writing. Procedures \
are stored as skills: start with `list_skills` and load the relevant one with \
`get_skill`. Writes merge: an omitted field keeps its value, `null` clears it. \
Link records in markdown with these relative paths: `/analyses/{slug}`, `/news/{id}`, \
`/topics/{slug}`, `/topics/{slug}/overview/{page}`, `/topics/{slug}/review`, \
`/attachments/{id}`, `/digests/{run}` (checked on write, shown as backlinks). After a \
routine run, `upsert_digest` records what it changed (pages with the version written, \
analyses, series; the pinned series' snapshot is frozen into it). Numbers over time live in \
series (`list_series`, `series_snapshot` for a topic's numbers at a glance, `query_series` \
to cite a value with its dates); draw them in markdown with a ```chart block (`series: a, \
b.volume`, `from: -1y`, `to`, `bucket`, `fn`, `title`, `style: line|step|candle`, \
`rebase: true`, `bars: b.volume`), \
diagrams with ```mermaid. Spaces this one follows (`list_followed_spaces`) share their \
topics, overview pages, analyses and digests read-only, some also their triaged news: pass \
`space` to the topic, page, analysis, digest and news read tools, `spaces` to `search`; link them as `/@{space}/analyses/{slug}`, \
`/@{space}/topics/{slug}`, `/@{space}/topics/{slug}/overview/{page}`. Writes never \
reach another space.";

/// As much as the REST JSON bodies (axum's default limit).
const MAX_BODY: usize = 2 * 1024 * 1024;

/// Who calls, resolved once per HTTP request.
#[derive(Clone)]
struct Caller {
    scope: SpaceScope,
    /// The space's `mcp_remove_tools`, read with the scope.
    remove_tools: bool,
    /// The space's `mcp_output_schemas`, read with the scope.
    output_schemas: bool,
}

impl Caller {
    fn allows(&self, tool: &ToolDef) -> bool {
        tool.access.allows(self.scope.role, self.remove_tools)
    }
}

/// `POST /api/mcp` (GET / DELETE: 405, no sessions).
pub async fn serve(State(state): State<AppState>, req: Request) -> Response {
    let (parts, body) = req.into_parts();
    let caller = match scope::resolve_with_space(&parts, &state, Role::Viewer).await {
        Ok((scope, space)) => Caller {
            scope,
            remove_tools: space.mcp_remove_tools,
            output_schemas: space.mcp_output_schemas,
        },
        Err(e) => return e.into_response(),
    };
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_sse_retry(None)
        // The auth layer already admitted only this instance's hosts.
        .disable_allowed_hosts()
        .with_max_request_body_bytes(MAX_BODY);
    let service = StreamableHttpService::new(
        move || {
            Ok(Server {
                state: state.clone(),
                caller: caller.clone(),
            })
        },
        Arc::new(NeverSessionManager::default()),
        config,
    );
    service
        .handle(Request::from_parts(parts, body))
        .await
        .map(Body::new)
}

struct Server {
    state: AppState,
    caller: Caller,
}

/// The JSON-RPC error of an unknown tool, also of one the caller may not see.
fn unknown_tool() -> ErrorData {
    ErrorData::invalid_params("tool not found", None)
}

impl Server {
    fn visible(&self, name: &str) -> Option<&'static ToolDef> {
        catalog::find(name).filter(|t| self.caller.allows(t))
    }

    fn tool(&self, def: &ToolDef) -> Option<Tool> {
        build::tool(def, self.caller.output_schemas)
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("analysis", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let tools = TOOLS
            .iter()
            .filter(|t| self.caller.allows(t))
            .filter_map(|t| self.tool(t))
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.visible(name).and_then(|t| self.tool(t))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let def = self.visible(&request.name).ok_or_else(unknown_tool)?;
        let args = Args::new(request.arguments);
        let known = build::arguments(def)?;
        if let Some(extra) = args.names().find(|n| !known.contains_key(*n)) {
            let e = crate::error::AppError::field(extra, "unknown");
            return Ok(error_result(e).into());
        }
        let result = match dispatch::call(&self.state, &self.caller.scope, def.name, args).await {
            Ok(out) => {
                let mut r = CallToolResult::structured(out.value);
                if let Some(text) = out.text {
                    r.content = vec![rmcp::model::ContentBlock::text(text)];
                }
                r
            }
            Err(Failure::Tool(e)) => error_result(e),
            Err(Failure::Protocol(e)) => return Err(e),
        };
        Ok(result.into())
    }
}

/// The REST error body as the tool's error result.
fn error_result(e: crate::error::AppError) -> CallToolResult {
    let body = serde_json::to_value(e.into_body())
        .unwrap_or_else(|_| serde_json::json!({"code": "internal"}));
    CallToolResult::structured_error(body)
}
