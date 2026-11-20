//! WP-72S: an MCP client for a real `assetarium-cli mcp` child over stdio, and the small JSON
//! Schema validator of `wp71_mcp` (the subset schemars emits), so structured content is checked
//! against each tool's generated output schema.
#![allow(dead_code)]

use std::process::Command;

use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde_json::Value;

use super::env::Env;

const BIN: &str = env!("CARGO_BIN_EXE_assetarium-cli");

pub async fn connect(env: &Env, extra: &[&str]) -> RunningService<RoleClient, ()> {
    let mut std_cmd = Command::new(BIN);
    std_cmd.arg("mcp").args(extra);
    env.apply_env(&mut std_cmd);
    ().serve(TokioChildProcess::new(tokio::process::Command::from(std_cmd)).unwrap())
        .await
        .expect("client connects")
}

pub async fn call(
    c: &RunningService<RoleClient, ()>,
    name: &'static str,
    v: Value,
) -> CallToolResult {
    c.call_tool(CallToolRequestParams::new(name).with_arguments(v.as_object().unwrap().clone()))
        .await
        .unwrap_or_else(|e| panic!("{name} failed at protocol level: {e}"))
}

pub fn text(r: &CallToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| serde_json::to_value(c).ok())
        .filter(|v| v["type"] == "text")
        .map(|v| v["text"].as_str().unwrap_or_default().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The base64 data of the first image block.
pub fn image_data(r: &CallToolResult) -> Option<String> {
    r.content
        .iter()
        .filter_map(|c| serde_json::to_value(c).ok())
        .find(|v| v["type"] == "image")
        .and_then(|v| v["data"].as_str().map(str::to_owned))
}

// ------------------------------------------------------------ a small JSON Schema validator
// The subset schemars emits (as in wp21_mcp): $ref/$defs, type, properties, required, items,
// enum, const, anyOf/oneOf/allOf.

pub fn resolve<'a>(root: &'a Value, r: &str) -> &'a Value {
    let path = r.strip_prefix("#/").expect("local $ref");
    path.split('/').fold(root, |v, k| &v[k])
}

pub fn type_ok(t: &str, v: &Value) -> bool {
    match t {
        "null" => v.is_null(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "array" => v.is_array(),
        "object" => v.is_object(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        _ => true,
    }
}

pub fn validate(root: &Value, s: &Value, v: &Value, at: &str) -> Result<(), String> {
    if s.is_boolean() {
        return if s == &Value::Bool(false) {
            Err(format!("{at}: false schema"))
        } else {
            Ok(())
        };
    }
    if let Some(r) = s.get("$ref").and_then(Value::as_str) {
        return validate(root, resolve(root, r), v, at);
    }
    if let Some(t) = s.get("type") {
        let ok = match t {
            Value::String(t) => type_ok(t, v),
            Value::Array(ts) => ts.iter().any(|t| type_ok(t.as_str().unwrap_or(""), v)),
            _ => true,
        };
        if !ok {
            return Err(format!("{at}: expected {t}, got {v}"));
        }
    }
    if let Some(e) = s.get("enum").and_then(Value::as_array) {
        if !e.contains(v) {
            return Err(format!("{at}: {v} not in enum {e:?}"));
        }
    }
    if let Some(c) = s.get("const") {
        if c != v {
            return Err(format!("{at}: expected const {c}"));
        }
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(alts) = s.get(key).and_then(Value::as_array) {
            let errs: Vec<String> = alts
                .iter()
                .filter_map(|a| validate(root, a, v, at).err())
                .collect();
            if errs.len() == alts.len() {
                return Err(format!("{at}: matches no {key} alternative: {errs:?}"));
            }
        }
    }
    if let Some(all) = s.get("allOf").and_then(Value::as_array) {
        for a in all {
            validate(root, a, v, at)?;
        }
    }
    if let Some(obj) = v.as_object() {
        for r in s
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let k = r.as_str().unwrap();
            if !obj.contains_key(k) {
                return Err(format!("{at}: missing required property {k}"));
            }
        }
        for (k, ps) in s
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            if let Some(x) = obj.get(k) {
                validate(root, ps, x, &format!("{at}.{k}"))?;
            }
        }
    }
    if let (Some(arr), Some(items)) = (v.as_array(), s.get("items")) {
        for (i, x) in arr.iter().enumerate() {
            validate(root, items, x, &format!("{at}[{i}]"))?;
        }
    }
    Ok(())
}

/// The structured content matches the tool's output schema (generated from the DTO at build).
pub async fn assert_schema_valid(
    c: &RunningService<RoleClient, ()>,
    tool: &str,
    r: &CallToolResult,
) {
    let tools = c.list_all_tools().await.unwrap();
    let t = tools.iter().find(|t| t.name == tool).unwrap();
    let schema = Value::Object(t.output_schema.as_ref().unwrap().as_ref().clone());
    let sc = r.structured_content.clone().expect("structured content");
    validate(&schema, &schema, &sc, tool).unwrap_or_else(|e| panic!("{tool}: {e}\n{sc}"));
}
