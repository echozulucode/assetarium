//! WP-43: `preview_assets` and the thumbnail resources as an MCP client sees them.

#[path = "fixtures/wp43/env.rs"]
mod env;

use std::collections::HashSet;
use std::process::Command;

use base64::Engine;
use env::Env;
use rmcp::model::{CallToolRequestParams, CallToolResult, ReadResourceRequestParams};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

async fn connect(e: &Env, extra: &[&str]) -> RunningService<RoleClient, ()> {
    let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
    c.arg("mcp").args(extra);
    e.apply_env(&mut c);
    ().serve(TokioChildProcess::new(tokio::process::Command::from(c)).unwrap())
        .await
        .unwrap()
}

async fn call(c: &RunningService<RoleClient, ()>, name: &'static str, v: Value) -> CallToolResult {
    c.call_tool(CallToolRequestParams::new(name).with_arguments(v.as_object().unwrap().clone()))
        .await
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn blocks(r: &CallToolResult) -> Vec<Value> {
    r.content
        .iter()
        .map(|c| serde_json::to_value(c).unwrap())
        .collect()
}

/// Every `required` property of the schema (through `$ref`) is present with the right JSON type.
fn check(root: &Value, s: &Value, v: &Value, at: &str) {
    if let Some(r) = s.get("$ref").and_then(Value::as_str) {
        let t = r
            .strip_prefix("#/")
            .unwrap()
            .split('/')
            .fold(root, |x, k| &x[k]);
        return check(root, t, v, at);
    }
    if let Some(t) = s.get("type") {
        let ts: Vec<&str> = match t {
            Value::String(t) => vec![t.as_str()],
            Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
            _ => vec![],
        };
        let ok = ts.iter().any(|t| match *t {
            "null" => v.is_null(),
            "string" => v.is_string(),
            "boolean" => v.is_boolean(),
            "array" => v.is_array(),
            "object" => v.is_object(),
            "integer" => v.is_i64() || v.is_u64(),
            "number" => v.is_number(),
            _ => true,
        });
        assert!(ok, "{at}: expected {t}, got {v}");
    }
    if let Some(obj) = v.as_object() {
        for k in s
            .get("required")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            assert!(obj.contains_key(k.as_str().unwrap()), "{at}: missing {k}");
        }
        for (k, ps) in s
            .get("properties")
            .and_then(Value::as_object)
            .into_iter()
            .flatten()
        {
            if let Some(x) = obj.get(k) {
                check(root, ps, x, &format!("{at}.{k}"));
            }
        }
    }
    if let (Some(a), Some(items)) = (v.as_array(), s.get("items")) {
        for (i, x) in a.iter().enumerate() {
            check(root, items, x, &format!("{at}[{i}]"));
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_tools_list() {
    let e = Env::new();
    e.build();
    let c = connect(&e, &[]).await;
    let names: HashSet<String> = c
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    assert!(names.contains("preview_assets"));
    assert!(!names.contains("tag_assets"));
    c.cancel().await.unwrap();
    let c = connect(&e, &["--allow-tagging"]).await;
    let names: HashSet<String> = c
        .list_all_tools()
        .await
        .unwrap()
        .iter()
        .map(|t| t.name.to_string())
        .collect();
    assert!(names.contains("tag_assets") && names.contains("preview_assets"));
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_preview_assets() {
    let e = Env::new();
    e.build();
    let ids = [
        e.id_of("tile_a"),
        e.id_of("plain"),
        e.id_of("only"),
        e.id_of("tone"),
    ];
    let c = connect(&e, &[]).await;

    let r = call(&c, "preview_assets", json!({"ids": ids, "cell": 96})).await;
    assert_ne!(r.is_error, Some(true), "{:?}", blocks(&r));
    let b = blocks(&r);
    let img = b
        .iter()
        .find(|x| x["type"] == "image")
        .expect("an image block");
    assert_eq!(img["mimeType"], "image/png");
    let png = base64::engine::general_purpose::STANDARD
        .decode(img["data"].as_str().unwrap())
        .unwrap();
    assert_eq!(&png[1..4], b"PNG");
    let sc = r.structured_content.clone().unwrap();
    let w = u32::from_be_bytes(png[16..20].try_into().unwrap());
    assert_eq!(u64::from(w), sc["width"].as_u64().unwrap());
    let text = b
        .iter()
        .filter(|x| x["type"] == "text")
        .map(|x| x["text"].as_str().unwrap().to_owned())
        .collect::<String>();
    let lines = text
        .lines()
        .filter(|l| {
            l.split_once(". ")
                .is_some_and(|(n, _)| n.parse::<u32>().is_ok())
        })
        .count();
    assert_eq!(lines, 4, "{text}");
    assert_eq!(sc["cells"].as_array().unwrap().len(), 4);
    // The FBX-only junk file is rendered since WP-76 (contract v5 §19.26.2) and fails.
    assert!(text.contains("(not rendered: "), "{text}");
    let tools = c.list_all_tools().await.unwrap();
    let t = tools.iter().find(|t| t.name == "preview_assets").unwrap();
    let schema = Value::Object(t.output_schema.as_ref().unwrap().as_ref().clone());
    check(&schema, &schema, &sc, "preview_assets");

    // one id: the cell may be 512
    let one = call(&c, "preview_assets", json!({"ids": [ids[0]], "cell": 512})).await;
    assert_eq!(one.structured_content.unwrap()["cell"], 512);
    // unknown ids are listed, not an error, unless nothing resolves
    let part = call(
        &c,
        "preview_assets",
        json!({"ids": [ids[0], "ast_zzzzzzzz"]}),
    )
    .await;
    assert_ne!(part.is_error, Some(true));
    assert_eq!(
        part.structured_content.unwrap()["missing"][0],
        "ast_zzzzzzzz"
    );
    let none = call(&c, "preview_assets", json!({"ids": ["ast_zzzzzzzz"]})).await;
    assert_eq!(none.is_error, Some(true));
    // empty and too many
    let empty = call(&c, "preview_assets", json!({"ids": []})).await;
    assert_eq!(empty.is_error, Some(true));
    assert!(format!("{:?}", blocks(&empty)).contains("1-48 asset ids"));
    let many: Vec<String> = (0..49).map(|_| ids[0].clone()).collect();
    assert_eq!(
        call(&c, "preview_assets", json!({"ids": many}))
            .await
            .is_error,
        Some(true)
    );
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_thumb_resource() {
    let e = Env::new();
    e.build();
    let id = e.id_of("plain");
    let c = connect(&e, &[]).await;
    let tpl = c.list_all_resource_templates().await.unwrap();
    assert!(tpl
        .iter()
        .any(|t| t.uri_template == "assetarium://asset/{id}/thumb/{size}"));
    let uri = format!("assetarium://asset/{id}/thumb/128");
    let r = c
        .read_resource(ReadResourceRequestParams::new(uri.clone()))
        .await
        .unwrap();
    let v = serde_json::to_value(&r.contents[0]).unwrap();
    assert_eq!(v["mimeType"], "image/png");
    let png = base64::engine::general_purpose::STANDARD
        .decode(v["blob"].as_str().unwrap())
        .unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 128);
    // sizes snap to 64..512
    let big = c
        .read_resource(ReadResourceRequestParams::new(format!(
            "assetarium://asset/{id}/thumb/9999"
        )))
        .await
        .unwrap();
    let bv = serde_json::to_value(&big.contents[0]).unwrap();
    let bp = base64::engine::general_purpose::STANDARD
        .decode(bv["blob"].as_str().unwrap())
        .unwrap();
    assert_eq!(u32::from_be_bytes(bp[16..20].try_into().unwrap()), 512);
    // bad URI, unknown asset
    assert!(c
        .read_resource(ReadResourceRequestParams::new("assetarium://nonsense"))
        .await
        .is_err());
    assert!(c
        .read_resource(ReadResourceRequestParams::new(
            "assetarium://asset/ast_zzzzzzzz/thumb/128"
        ))
        .await
        .is_err());
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn mcp_get_asset_include_analysis() {
    let e = Env::new();
    e.build();
    assert_eq!(e.run(&["analyze"]).code, 0);
    let id = e.id_of("rigged");
    let c = connect(&e, &[]).await;
    let r = call(&c, "get_asset", json!({"id": id, "include_analysis": true})).await;
    let sc = r.structured_content.unwrap();
    assert_eq!(sc["analysis"]["reps"][0]["status"], "ok");
    let plain = call(&c, "get_asset", json!({"id": id}))
        .await
        .structured_content
        .unwrap();
    assert!(plain.get("analysis").is_none());
    c.cancel().await.unwrap();
}
