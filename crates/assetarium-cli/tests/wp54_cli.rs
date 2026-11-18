//! WP-54: `classify llm` through the real binary. Offline: the real API is never called. Every
//! submit here is refused before any request would be built, and no real key exists.

#[path = "fixtures/wp43/env.rs"]
mod env;

use std::process::Command;

use env::{Env, Out};
use serde_json::Value;

fn run_with_key(e: &Env, key: Option<&str>, args: &[&str]) -> Out {
    let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
    c.args(args).current_dir(&e.root);
    e.apply_env(&mut c);
    match key {
        Some(k) => c.env("ANTHROPIC_API_KEY", k),
        None => c.env_remove("ANTHROPIC_API_KEY"),
    };
    let o = c.output().unwrap();
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8(o.stdout).unwrap(),
        stderr: String::from_utf8(o.stderr).unwrap(),
    }
}

fn prepared(e: &Env) -> (String, String, Value) {
    let o = run_with_key(e, None, &["classify", "llm", "prepare", "--json"]);
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    let b = &j["batches"][0];
    (
        b["local"].as_str().unwrap().to_owned(),
        b["dir"].as_str().unwrap().to_owned(),
        j,
    )
}

#[test]
fn prepare_prints_estimate_and_lists() {
    let e = Env::new();
    e.build();
    let (local, dir, j) = prepared(&e);
    let est = &j["batches"][0]["estimate"];
    assert!(est["requests"].as_u64().unwrap() >= 1);
    assert!(est["estUsd"].as_f64().unwrap() > 0.0);
    assert!(std::path::Path::new(&dir).join("plan.json").is_file());
    let t = run_with_key(&e, None, &["classify", "llm", "prepare"]);
    assert_eq!(t.code, 0, "{}", t.stderr);
    assert!(
        t.stdout.contains("estimate:") && t.stdout.contains("claude-haiku-5-5"),
        "{}",
        t.stdout
    );
    let l = run_with_key(&e, None, &["classify", "llm", "list", "--json"]);
    assert_eq!(l.code, 0);
    assert!(l
        .json()
        .as_array()
        .unwrap()
        .iter()
        .any(|b| b["local"] == local.as_str()));
    let s = run_with_key(&e, None, &["classify", "llm", "status", &local, "--json"]);
    assert_eq!(s.json()["state"], "prepared");
    assert_eq!(
        run_with_key(&e, None, &["classify", "llm", "status", "lb_ZZZZZZZZ"]).code,
        3
    );
    assert_eq!(
        run_with_key(&e, None, &["classify", "llm", "status", "../x"]).code,
        2
    );
}

#[test]
fn submit_refusals_cli() {
    let e = Env::new();
    e.build();
    let (local, dir, j) = prepared(&e);
    let est = j["batches"][0]["estimate"]["estUsd"].as_f64().unwrap();
    // no key: usage error naming the variable
    let o = run_with_key(
        &e,
        None,
        &["classify", "llm", "submit", &local, "--max-usd", "100"],
    );
    assert_eq!(o.code, 2, "{}", o.stderr);
    assert!(o.stderr.contains("ANTHROPIC_API_KEY"), "{}", o.stderr);
    // cap below the estimate
    let low = format!("{}", est / 2.0);
    let o = run_with_key(
        &e,
        Some("sk-dummy-not-real"),
        &["classify", "llm", "submit", &local, "--max-usd", &low],
    );
    assert_eq!(o.code, 5, "{}", o.stderr);
    // changed requests
    let f = std::path::Path::new(&dir).join("requests.jsonl");
    let mut text = std::fs::read_to_string(&f).unwrap();
    text.push('\n');
    std::fs::write(&f, text).unwrap();
    let o = run_with_key(
        &e,
        Some("sk-dummy-not-real"),
        &["classify", "llm", "submit", &local, "--max-usd", "100"],
    );
    assert_eq!(o.code, 5, "{}", o.stderr);
    assert!(o.stderr.contains("changed"), "{}", o.stderr);
    // status and fetch of an unsubmitted batch never reach the network
    assert_eq!(
        run_with_key(
            &e,
            Some("sk-dummy-not-real"),
            &["classify", "llm", "fetch", &local]
        )
        .code,
        5
    );
    assert_eq!(
        run_with_key(&e, None, &["classify", "llm", "fetch", &local]).code,
        2
    );
}

#[test]
fn ingest_from_fixture_file() {
    let e = Env::new();
    e.build();
    let (local, dir, _) = prepared(&e);
    let plan: Value = serde_json::from_slice(
        &std::fs::read(std::path::Path::new(&dir).join("plan.json")).unwrap(),
    )
    .unwrap();
    let r = &plan["requests"][0];
    let labels: Vec<Value> = r["cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| serde_json::json!({"cell": c["cell"], "kind": "sprite", "category": "prop", "facets": {}, "tags": ["x"], "confidence": 0.8}))
        .collect();
    let line = serde_json::json!({"custom_id": r["customId"], "result": {"type": "succeeded", "message": {
        "model": "claude-haiku-5-5", "usage": {"input_tokens": 5, "output_tokens": 6},
        "content": [{"type": "tool_use", "name": "record_labels", "input": {"labels": labels}}]}}});
    let file = e.root.join("results.jsonl");
    std::fs::write(&file, format!("{line}\n")).unwrap();
    let o = run_with_key(
        &e,
        None,
        &[
            "classify",
            "llm",
            "ingest",
            &local,
            "--results",
            file.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(o.code, 0, "{} {}", o.stdout, o.stderr);
    let j = o.json();
    assert_eq!(j["succeeded"], 1);
    assert!(j["labels"].as_u64().unwrap() >= 1);
    let st = run_with_key(&e, None, &["classify", "llm", "status", &local, "--json"]);
    assert_eq!(st.json()["state"], "ingested");
    let again = run_with_key(&e, None, &["classify", "llm", "prepare", "--json"]);
    // everything the batch covered is cached now; whatever is left is a different family
    let j = again.json();
    assert!(again.code == 0 || again.code == 3);
    assert!(j["skipped"]["cached"].as_u64().unwrap() >= 1, "{j}");
}

#[test]
fn help_says_model_is_unconfirmed() {
    let e = Env::new();
    let o = run_with_key(&e, None, &["classify", "llm", "prepare", "--help"]);
    assert!(
        o.stdout.contains("claude-haiku-5-5") && o.stdout.to_lowercase().contains("confirm"),
        "{}",
        o.stdout
    );
}
