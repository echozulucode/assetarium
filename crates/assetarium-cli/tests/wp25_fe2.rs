//! WP-25: FE-2 fixes seen from the CLI and the MCP server (L5, L6, search limit 0).

#[path = "fixtures/wp21/env.rs"]
mod env;

use std::process::{Command, Stdio};

use env::*;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use rmcp::service::RunningService;
use rmcp::transport::TokioChildProcess;
use rmcp::{RoleClient, ServiceExt};
use serde_json::{json, Value};

const BIN: &str = env!("CARGO_BIN_EXE_assetarium-cli");

async fn connect(env: &Env, extra: &[&str]) -> RunningService<RoleClient, ()> {
    let mut c = Command::new(BIN);
    c.arg("mcp").args(extra);
    env.apply_env(&mut c);
    ().serve(TokioChildProcess::new(tokio::process::Command::from(c)).unwrap())
        .await
        .unwrap()
}

async fn call(c: &RunningService<RoleClient, ()>, name: &'static str, v: Value) -> CallToolResult {
    c.call_tool(CallToolRequestParams::new(name).with_arguments(v.as_object().unwrap().clone()))
        .await
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn search_limit_zero_clamps_to_one_with_a_warning_like_101() {
    let e = Env::new();
    e.build(false);
    let c = connect(&e, &[]).await;
    let r = call(&c, "search_assets", json!({"limit": 0})).await;
    let sc = r.structured_content.unwrap();
    assert_eq!(sc["returned"], 1, "{sc}");
    assert!(
        sc["warnings"].to_string().contains("limit 0 clamped to 1"),
        "{sc}"
    );
    let r = call(&c, "search_assets", json!({"limit": 101})).await;
    assert!(r.structured_content.unwrap()["warnings"]
        .to_string()
        .contains("clamped to 100"));
    c.cancel().await.unwrap();
    // The CLI rejects --limit 0 at argument parsing (usage error), so it never reaches the clamp.
    assert_eq!(e.run(&["search", "--limit", "0"]).code, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn reader_open_errors_do_not_leak_the_catalog_path() {
    let e = Env::new();
    // The catalog path is a file, not a folder: opening it fails.
    std::fs::write(e.catalog(), "not a folder").unwrap();
    let c = connect(&e, &[]).await;
    let r = call(&c, "list_packs", json!({})).await;
    assert_eq!(r.is_error, Some(true));
    let text = serde_json::to_string(&r.content).unwrap();
    assert!(!text.contains(e.root.to_str().unwrap()), "{text}");
    c.cancel().await.unwrap();
}

#[test]
fn allow_import_inside_a_pack_folder_or_the_catalog_is_refused() {
    let e = Env::new();
    e.build(false);
    for dir in [
        e.root.join("src/fixture/Dungeon"),
        e.catalog().join("packs"),
    ] {
        let mut c = Command::new(BIN);
        c.args(["mcp", "--allow-import", dir.to_str().unwrap()]);
        e.apply_env(&mut c);
        let o = c.stdin(Stdio::null()).output().unwrap();
        assert_eq!(o.status.code(), Some(2), "{}", dir.display());
        assert!(o.stdout.is_empty());
        assert!(
            String::from_utf8_lossy(&o.stderr).contains("never written into a pack or the catalog")
        );
    }
}
