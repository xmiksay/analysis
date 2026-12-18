//! The catalog and its schemas.

use std::collections::HashSet;

use super::catalog::{Access, TOOLS};
use super::{build, schema};
use crate::space::role::Role;

#[test]
fn names_are_unique_and_described() {
    let mut seen = HashSet::new();
    for t in TOOLS {
        assert!(seen.insert(t.name), "duplicate tool {}", t.name);
        assert!(
            !t.description.trim().is_empty(),
            "{}: no description",
            t.name
        );
        assert!(
            t.description.len() <= 200,
            "{}: description too long",
            t.name
        );
        if let Some(op) = t.op {
            assert!(schema::has_operation(op), "{}: no operation {op}", t.name);
        }
    }
}

#[test]
fn schemas_are_valid_json_schema() {
    for t in TOOLS {
        let input = serde_json::Value::Object(schema::input(t));
        assert!(jsonschema::meta::is_valid(&input), "{}: {input}", t.name);
        assert_eq!(input["type"], "object", "{}", t.name);
        assert_eq!(input["additionalProperties"], false, "{}", t.name);
        for (key, _) in t.keys {
            assert_eq!(input["properties"][key]["type"], "string", "{}", t.name);
        }
        jsonschema::validator_for(&input).unwrap_or_else(|e| panic!("{}: {e}", t.name));
        if let Some(output) = schema::output(t) {
            let output = serde_json::Value::Object(output);
            assert!(jsonschema::meta::is_valid(&output), "{}: {output}", t.name);
            assert_eq!(output["type"], "object", "{}", t.name);
            assert!(
                !output.to_string().contains("\"description\":\""),
                "{}",
                t.name
            );
            jsonschema::validator_for(&output).unwrap_or_else(|e| panic!("{}: {e}", t.name));
        } else {
            assert_eq!(t.access, Access::Remove, "{}: no output schema", t.name);
        }
        assert!(build::tool(t, true).is_some(), "{}", t.name);
    }
}

#[test]
fn write_inputs_come_from_the_rest_bodies() {
    let find = |n: &str| TOOLS.iter().find(|t| t.name == n).expect(n);
    let topic = serde_json::Value::Object(schema::input(find("upsert_topic")));
    for k in ["slug", "title", "parent", "description", "position", "tags"] {
        assert!(topic["properties"].get(k).is_some(), "upsert_topic: {k}");
    }
    assert_eq!(topic["required"], serde_json::json!(["slug"]));
    let triage = serde_json::Value::Object(schema::input(find("triage_news")));
    assert!(triage["$defs"].get("NewsStatus").is_some(), "{triage}");
    let news = serde_json::Value::Object(schema::input(find("list_news")));
    for k in ["status", "topic", "limit", "offset"] {
        assert!(news["properties"].get(k).is_some(), "list_news: {k}");
    }
}

#[test]
fn access_follows_role_and_switch() {
    use Access::*;
    assert!(Read.allows(Role::Viewer, false));
    assert!(!Write.allows(Role::Viewer, true));
    assert!(Write.allows(Role::Editor, false));
    assert!(!Remove.allows(Role::Owner, false));
    assert!(Remove.allows(Role::Editor, true));
    assert!(!Remove.allows(Role::Viewer, true));
}

#[test]
fn annotations_follow_the_effect() {
    let hints = |n: &str| {
        let t = TOOLS.iter().find(|t| t.name == n).expect(n);
        let a = build::annotations(t);
        assert_eq!(a.open_world_hint, Some(false), "{n}");
        (a.read_only_hint, a.destructive_hint, a.idempotent_hint)
    };
    for t in TOOLS {
        let want = match t.access {
            Access::Read => (Some(true), None, None),
            Access::Write if t.name.starts_with("refetch_") => {
                (Some(false), Some(true), Some(false))
            }
            Access::Write | Access::Remove => (Some(false), Some(true), Some(true)),
        };
        assert_eq!(hints(t.name), want, "{}", t.name);
    }
    // Pinned by name: the merges clear with `null` / `[]`.
    for n in ["upsert_topic", "triage_news", "set_source", "upsert_news"] {
        assert_eq!(hints(n), (Some(false), Some(true), Some(true)), "{n}");
    }
    assert_eq!(hints("refetch_article").2, Some(false));
    assert_eq!(hints("list_news").0, Some(true));
    assert_eq!(hints("remove_tag"), (Some(false), Some(true), Some(true)));
}

#[test]
fn output_schemas_are_listed_only_when_asked() {
    let size = |with: bool| -> usize {
        TOOLS
            .iter()
            .filter_map(|t| build::tool(t, with))
            .map(|t| serde_json::to_string(&t).expect("json").len())
            .sum()
    };
    for t in TOOLS {
        let without = build::tool(t, false).expect("built");
        assert!(without.output_schema.is_none(), "{}", t.name);
        let with = build::tool(t, true).expect("built");
        assert_eq!(
            with.output_schema,
            super::output_schema(t.name),
            "{}",
            t.name
        );
        assert_eq!(with.input_schema, without.input_schema, "{}", t.name);
    }
    let (with, without) = (size(true), size(false));
    assert!(without * 3 < with * 2, "with {with} B, without {without} B");
}
