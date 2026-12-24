//! The listed `Tool`s, built once from the catalog and the OpenAPI document
//! (schemas never change at runtime), then trimmed per request.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use rmcp::ErrorData;
use rmcp::model::{JsonObject, Tool, ToolAnnotations};
use serde_json::Value;

use super::catalog::{Access, TOOLS, ToolDef};
use super::schema;

fn built() -> &'static HashMap<&'static str, Tool> {
    static BUILT: OnceLock<HashMap<&'static str, Tool>> = OnceLock::new();
    BUILT.get_or_init(|| TOOLS.iter().map(|d| (d.name, full(d))).collect())
}

fn full(def: &ToolDef) -> Tool {
    let mut t = Tool::new(def.name, def.description, Arc::new(schema::input(def)));
    if let Some(output) = schema::output(def) {
        t = t.with_raw_output_schema(Arc::new(output));
    }
    t.with_annotations(annotations(def))
}

/// Hints for the client's confirmations. Every write merges, so `null` /
/// `[]` clear stored data (destructive), and the same arguments twice leave
/// the same state (idempotent) — except a refetch, which queues a new fetch
/// that replaces the stored article each time, and a sync, which fetches again.
pub(super) fn annotations(def: &ToolDef) -> ToolAnnotations {
    let write = ToolAnnotations::new().read_only(false).destructive(true);
    let hints = match def.access {
        Access::Read => ToolAnnotations::new().read_only(true),
        Access::Write if refetches(def.name) => write.idempotent(false),
        Access::Write | Access::Remove => write.idempotent(true),
    };
    hints.open_world(false)
}

/// The tool as listed; without its output schema unless `output_schemas`
/// (the space's `mcp_output_schemas`): results stay structured either way.
pub fn tool(def: &ToolDef, output_schemas: bool) -> Option<Tool> {
    let mut t = built().get(def.name)?.clone();
    if !output_schemas {
        t.output_schema = None;
    }
    Some(t)
}

/// The argument names the tool accepts.
pub fn arguments(def: &ToolDef) -> Result<&'static JsonObject, ErrorData> {
    built()
        .get(def.name)
        .and_then(|t| t.input_schema.get("properties"))
        .and_then(Value::as_object)
        .ok_or_else(|| ErrorData::internal_error("tool input schema has no properties", None))
}

/// The tool's full output schema, as listed while the space's
/// `mcp_output_schemas` is on (the integration tests validate every result
/// against it, whatever the switch).
pub fn output_schema(name: &str) -> Option<Arc<JsonObject>> {
    built().get(name)?.output_schema.clone()
}

/// A write that fetches again each time it is called.
pub(super) fn refetches(name: &str) -> bool {
    name.starts_with("refetch_") || name == "sync_series"
}
