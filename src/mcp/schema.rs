//! The tools' JSON Schemas, taken from the OpenAPI document (the one
//! description of the REST inputs and DTOs): a tool's arguments are its key
//! fields plus the query parameters / request body of its REST operation, its
//! output schema is that operation's `200` body. Component `$ref`s become
//! `$defs` of each schema (only those it reaches).

use std::collections::BTreeSet;
use std::sync::OnceLock;

use serde_json::{Map, Value, json};
use utoipa::OpenApi;

use super::catalog::ToolDef;
use crate::openapi::ApiDoc;

const COMPONENTS: &str = "#/components/schemas/";
const DEFS: &str = "#/$defs/";

fn doc() -> &'static Value {
    static DOC: OnceLock<Value> = OnceLock::new();
    DOC.get_or_init(|| serde_json::to_value(ApiDoc::openapi()).unwrap_or(Value::Null))
}

fn component(name: &str) -> Option<&'static Value> {
    doc().pointer(&format!("/components/schemas/{}", name.replace('/', "~1")))
}

/// The operation with this `operationId`.
fn operation(id: &str) -> Option<&'static Value> {
    doc()["paths"]
        .as_object()?
        .values()
        .filter_map(Value::as_object)
        .flat_map(|item| item.values())
        .find(|op| op["operationId"] == id)
}

/// A `$ref` to a component resolved one level (else the schema itself).
fn deref(schema: &'static Value) -> Option<&'static Value> {
    match schema["$ref"].as_str() {
        Some(r) => component(r.strip_prefix(COMPONENTS)?),
        None => Some(schema),
    }
}

/// [`deref`] of a schema that is not the document's own.
fn deref_owned(schema: &Value) -> Option<Value> {
    match schema["$ref"].as_str() {
        Some(r) => component(r.strip_prefix(COMPONENTS)?).cloned(),
        None => Some(schema.clone()),
    }
}

/// `value` with component refs pointed at `$defs`; collects their names.
fn relink(value: &Value, refs: &mut BTreeSet<String>) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| match (k.as_str(), v.as_str()) {
                    ("$ref", Some(r)) if r.starts_with(COMPONENTS) => {
                        let name = &r[COMPONENTS.len()..];
                        refs.insert(name.to_string());
                        (k.clone(), Value::String(format!("{DEFS}{name}")))
                    }
                    _ => (k.clone(), relink(v, refs)),
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(|v| relink(v, refs)).collect()),
        v => v.clone(),
    }
}

/// `root` (relinked) as a standalone schema: `type: object`, every component
/// it reaches under `$defs`.
fn standalone(root: &Value) -> Map<String, Value> {
    let mut refs = BTreeSet::new();
    let Value::Object(mut out) = relink(root, &mut refs) else {
        return Map::new();
    };
    out.entry("type").or_insert_with(|| json!("object"));
    let mut defs = Map::new();
    let mut todo: Vec<String> = refs.iter().cloned().collect();
    while let Some(name) = todo.pop() {
        if defs.contains_key(&name) {
            continue;
        }
        let mut more = BTreeSet::new();
        let schema = component(&name).map_or(Value::Null, |c| relink(c, &mut more));
        todo.extend(more.into_iter().filter(|n| !defs.contains_key(n)));
        defs.insert(name, schema);
    }
    if !defs.is_empty() {
        out.insert("$defs".into(), Value::Object(defs));
    }
    out
}

/// The tool's arguments: keys (required strings), then the operation's query
/// parameters and request body properties. No other argument is accepted.
pub fn input(tool: &ToolDef) -> Map<String, Value> {
    let mut props = Map::new();
    let mut required: Vec<Value> = Vec::new();
    for (name, description) in tool.keys {
        props.insert(
            (*name).into(),
            json!({"type": "string", "description": description}),
        );
        required.push(json!(name));
    }
    if let Some(op) = tool.op.and_then(operation) {
        for p in op["parameters"].as_array().into_iter().flatten() {
            if p["in"] != "query" {
                continue;
            }
            let mut schema = p["schema"].clone();
            if let (Some(obj), Some(d)) = (schema.as_object_mut(), p["description"].as_str()) {
                obj.insert("description".into(), json!(d));
            }
            let name = p["name"].as_str().unwrap_or_default().to_string();
            if p["required"] == true {
                required.push(json!(name));
            }
            props.insert(name, schema);
        }
        let body = op.pointer("/requestBody/content/application~1json/schema");
        if let Some(body) = body.and_then(deref) {
            for (k, v) in body["properties"].as_object().into_iter().flatten() {
                props.insert(k.clone(), v.clone());
            }
            required.extend(body["required"].as_array().into_iter().flatten().cloned());
        }
    }
    if tool.shared.is_some() {
        props.insert(
            "space".into(),
            json!({"type": "string", "description": "A followed space's slug \
                (`list_followed_spaces`): read its shared record instead (read-only)"}),
        );
    }
    let mut root = json!({"type": "object", "properties": props, "additionalProperties": false});
    if !required.is_empty() {
        root["required"] = Value::Array(required);
    }
    standalone(&root)
}

/// The operation's `200` (or `202`) body as the tool's output schema (`None`: no body),
/// without descriptions: the structure is what a client validates, and every
/// listed tool's schema costs the agent context.
pub fn output(tool: &ToolDef) -> Option<Map<String, Value>> {
    let body = |id: &str| {
        let op = operation(id)?;
        op.pointer("/responses/200/content/application~1json/schema")
            .or_else(|| op.pointer("/responses/202/content/application~1json/schema"))
            .cloned()
    };
    let own = body(tool.op?)?;
    let root = match tool.shared {
        // With `space` the result is the reader operation's body.
        Some(shared) => json!({"anyOf": [own, body(shared)?]}),
        None => deref_owned(&own)?,
    };
    let mut out = Value::Object(standalone(&root));
    undescribed(&mut out);
    match out {
        Value::Object(map) => Some(map),
        _ => None,
    }
}

/// Drops every schema `description` (not a property named so: those sit
/// under `properties`, whose keys are names, not keywords).
fn undescribed(v: &mut Value) {
    match v {
        Value::Object(map) => {
            if let Some(Value::String(_)) = map.get("description") {
                map.remove("description");
            }
            for (k, child) in map.iter_mut() {
                if k == "properties" || k == "$defs" {
                    for prop in child
                        .as_object_mut()
                        .into_iter()
                        .flat_map(|m| m.values_mut())
                    {
                        undescribed(prop);
                    }
                } else {
                    undescribed(child);
                }
            }
        }
        Value::Array(items) => items.iter_mut().for_each(undescribed),
        _ => {}
    }
}

/// Whether the operation exists (the catalog's unit test).
#[cfg(test)]
pub fn has_operation(id: &str) -> bool {
    operation(id).is_some()
}
