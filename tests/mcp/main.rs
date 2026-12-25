//! Phase 5 — the MCP server (`/api/mcp`), as one test binary: JSON-RPC over
//! the router, as an MCP client sends it.

#[path = "../common/mod.rs"]
mod common;

mod access;
mod attachments;
mod digests;
mod links;
mod series;
mod shared;
mod skills;
mod tools;

use axum::Router;
use axum::http::{Method, StatusCode};
use common::request::{Req, req};
use common::seed::Fixture;
use common::{TestDb, TestResponse};
use serde_json::{Value, json};

/// How a request authenticates.
#[derive(Clone)]
pub enum Cred {
    None,
    Bearer(String),
    Session(String),
}

/// A test schema, the router and one space with a member per role.
pub struct Ctx {
    pub db: TestDb,
    pub app: Router,
    pub f: Fixture,
}

impl Ctx {
    pub async fn new(slug: &str) -> Self {
        let db = TestDb::new().await;
        let app = db.app();
        let f = Fixture::new(&db.conn, slug).await;
        Self { db, app, f }
    }

    /// An MCP client of this space with `cred`.
    pub fn mcp(&self, cred: Cred) -> Client<'_> {
        Client {
            app: &self.app,
            host: self.f.host(),
            cred,
        }
    }

    pub fn editor(&self) -> Client<'_> {
        self.mcp(Cred::Bearer(self.f.editor_token.clone()))
    }

    pub fn viewer(&self) -> Client<'_> {
        self.mcp(Cred::Bearer(self.f.viewer_token.clone()))
    }

    /// A REST request as the space's editor (session).
    pub fn rest(&self, method: Method, path: &str) -> Req {
        req(method, &self.f.host(), path).session(&self.f.editor.session)
    }

    /// `GET path` as the editor → 200 JSON.
    pub async fn get(&self, path: &str) -> Value {
        let res = self.rest(Method::GET, path).send(&self.app).await;
        assert_eq!(res.status, StatusCode::OK, "GET {path}: {}", res.text());
        res.json()
    }

    /// `PUT /api/space` as the admin: the remove tools' switch.
    pub async fn remove_tools(&self, on: bool) {
        self.switch("mcp_remove_tools", on).await;
    }

    /// `PUT /api/space` as the admin: an MCP switch of the space.
    pub async fn switch(&self, name: &str, on: bool) {
        let res = req(Method::PUT, &self.f.host(), "/api/space")
            .session(&self.f.admin.session)
            .json(json!({name: on}))
            .send(&self.app)
            .await;
        assert_eq!(res.status, StatusCode::OK, "{}", res.text());
    }
}

pub struct Client<'a> {
    app: &'a Router,
    pub host: String,
    cred: Cred,
}

impl Client<'_> {
    /// One JSON-RPC request.
    pub async fn rpc(&self, method: &str, params: Value) -> TestResponse {
        let body = json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params});
        let mut r = req(Method::POST, &self.host, "/api/mcp")
            .header("accept", "application/json, text/event-stream")
            .json(body);
        r = match &self.cred {
            Cred::None => r,
            Cred::Bearer(t) => r.bearer(t),
            Cred::Session(s) => r.session(s),
        };
        r.send(self.app).await
    }

    /// The JSON-RPC `result` (fails on an HTTP or JSON-RPC error).
    pub async fn result(&self, method: &str, params: Value) -> Value {
        let res = self.rpc(method, params).await;
        assert_eq!(res.status, StatusCode::OK, "{method}: {}", res.text());
        let v = res.json();
        assert!(v.get("error").is_none(), "{method}: {v}");
        v["result"].clone()
    }

    /// The JSON-RPC `error` (the call did not reach a tool).
    pub async fn rpc_error(&self, method: &str, params: Value) -> Value {
        let res = self.rpc(method, params).await;
        assert_eq!(res.status, StatusCode::OK, "{method}: {}", res.text());
        let v = res.json();
        assert!(
            v.get("error").is_some(),
            "{method}: expected an error, got {v}"
        );
        v["error"].clone()
    }

    /// The tools this caller sees, by name.
    pub async fn tools(&self) -> Vec<Value> {
        let r = self.result("tools/list", json!({})).await;
        r["tools"].as_array().expect("tools").clone()
    }

    pub async fn tool_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .tools()
            .await
            .iter()
            .map(|t| t["name"].as_str().unwrap_or_default().to_string())
            .collect();
        names.sort();
        names
    }

    /// `tools/call` → the result (`isError` either way).
    pub async fn call(&self, name: &str, args: Value) -> Value {
        self.result("tools/call", json!({"name": name, "arguments": args}))
            .await
    }

    /// A successful call: its `structuredContent`, checked against the tool's
    /// full output schema (whether `tools/list` carries it or not) and equal
    /// to the text content (`series_snapshot`: its last line, after the table).
    pub async fn ok(&self, name: &str, args: Value) -> Value {
        let r = self.call(name, args).await;
        assert_eq!(r["isError"], false, "{name}: {r}");
        let structured = r["structuredContent"].clone();
        let mut text = r["content"][0]["text"].as_str().expect("text content");
        if name == "series_snapshot" {
            let (table, json) = text.rsplit_once('\n').expect("table, then JSON");
            assert!(table.starts_with("Series snapshot as of "), "{table}");
            text = json;
        }
        assert_eq!(
            serde_json::from_str::<Value>(text).expect("json text"),
            structured
        );
        let tools = self.tools().await;
        let tool = tools.iter().find(|t| t["name"] == name).expect("listed");
        let schema = analysis::mcp::output_schema(name).map(|s| Value::Object((*s).clone()));
        assert_eq!(
            tool.get("outputSchema").or(schema.as_ref()),
            schema.as_ref()
        );
        // A remove has none: `{"removed": true}`.
        let Some(schema) = schema else {
            assert_eq!(structured, json!({"removed": true}), "{name}");
            return structured;
        };
        let v = jsonschema::validator_for(&schema).expect("output schema");
        let errors: Vec<String> = v.iter_errors(&structured).map(|e| e.to_string()).collect();
        assert!(errors.is_empty(), "{name}: {errors:?}\n{structured}");
        structured
    }

    /// A failed call: its error body (`{code, fields?}`).
    pub async fn err(&self, name: &str, args: Value) -> Value {
        let r = self.call(name, args).await;
        assert_eq!(r["isError"], true, "{name}: {r}");
        r["structuredContent"].clone()
    }
}
