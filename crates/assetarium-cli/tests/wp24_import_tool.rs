//! WP-24: the `import_assets` MCP write tool, through an rmcp client against the real binary.

#[path = "fixtures/wp21/env.rs"]
mod env;

use std::fs;
use std::process::Command;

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

async fn import(c: &RunningService<RoleClient, ()>, v: Value) -> CallToolResult {
    c.call_tool(
        CallToolRequestParams::new("import_assets").with_arguments(v.as_object().unwrap().clone()),
    )
    .await
    .unwrap()
}

fn text(r: &CallToolResult) -> String {
    r.content
        .iter()
        .filter_map(|c| serde_json::to_value(c).ok())
        .map(|v| v["text"].as_str().unwrap_or_default().to_string())
        .collect::<Vec<_>>()
        .join("\n")
}

fn tree(p: &std::path::Path) -> Vec<String> {
    let mut v = Vec::new();
    fn go(b: &std::path::Path, p: &std::path::Path, v: &mut Vec<String>) {
        for e in fs::read_dir(p).unwrap() {
            let e = e.unwrap().path();
            v.push(e.strip_prefix(b).unwrap().display().to_string());
            if e.is_dir() {
                go(b, &e, v);
            }
        }
    }
    go(p, p, &mut v);
    v.sort();
    v
}

#[tokio::test(flavor = "multi_thread")]
async fn import_tool_is_scoped_and_writes_the_project_files() {
    let e = Env::new();
    e.build(false);
    let game = e.root.join("games/one");
    let other = e.root.join("games2/two");
    let bare = e.root.join("games/bare");
    for d in [&game, &other, &bare] {
        fs::create_dir_all(d).unwrap();
    }
    for d in [&game, &other] {
        assert_eq!(e.run(&["init", "--project", d.to_str().unwrap()]).code, 0);
    }
    let allowed = e.root.join("games");
    let c = connect(&e, &["--allow-import", allowed.to_str().unwrap()]).await;

    let tools = c.list_all_tools().await.unwrap();
    let t = tools.iter().find(|t| t.name == "import_assets").unwrap();
    let a = t.annotations.as_ref().unwrap();
    assert_eq!(a.read_only_hint, Some(false));
    assert_eq!(a.open_world_hint, Some(false));

    // Inside the allowed folder: files copied, assets.toml and assets.lock updated.
    let r = import(
        &c,
        json!({"project": game.to_str().unwrap(), "assets": [{"id": "fixture/dungeon/banner"}]}),
    )
    .await;
    assert_ne!(r.is_error, Some(true), "{}", text(&r));
    let sc = r.structured_content.clone().unwrap();
    assert_eq!(sc["lockUpdated"], true);
    assert_eq!(sc["written"].as_array().unwrap().len(), 3);
    assert!(game
        .join("assets/vendor/fixture/Dungeon/gltf/banner.gltf")
        .is_file());
    assert!(fs::read_to_string(game.join("assets.toml"))
        .unwrap()
        .contains("fixture/dungeon/banner"));
    assert!(fs::read_to_string(game.join("assets.lock"))
        .unwrap()
        .contains("banner.bin"));
    assert!(fs::read_to_string(game.join(".gitignore"))
        .unwrap()
        .contains("/assets/vendor/"));

    // Outside the allowed folder: an error result, nothing written.
    let before = tree(&other);
    let r = import(
        &c,
        json!({"project": other.to_str().unwrap(), "assets": [{"id": "fixture/dungeon/banner"}]}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("--allow-import"), "{}", text(&r));
    assert_eq!(tree(&other), before);

    // No assets.toml: the agent is told to ask for `init`.
    let r = import(
        &c,
        json!({"project": bare.to_str().unwrap(), "assets": [{"id": "fixture/dungeon/banner"}]}),
    )
    .await;
    assert_eq!(r.is_error, Some(true));
    assert!(text(&r).contains("assetarium-cli init"), "{}", text(&r));
    assert!(tree(&bare).is_empty());

    // A destination outside the project is refused.
    let r = import(&c, json!({"project": game.to_str().unwrap(), "assets": [{"id": "fixture/dungeon/torch", "dest": "../escape"}]})).await;
    assert_eq!(r.is_error, Some(true));
    assert!(!allowed.join("escape").exists());
    c.cancel().await.unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn import_tool_is_absent_without_allow_import() {
    let e = Env::new();
    e.build(false);
    let c = connect(&e, &[]).await;
    let names: Vec<String> = c
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    assert!(
        !names
            .iter()
            .any(|n| n == "import_assets" || n == "tag_assets"),
        "{names:?}"
    );
    c.cancel().await.unwrap();
}
