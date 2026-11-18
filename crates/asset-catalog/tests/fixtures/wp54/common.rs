//! WP-54 test helpers: a pack of image families, a fake `BatchApi`, a results-file writer.
//! Included by the test files through `#[path]` after `mod env; mod synth;` (wp43 fixtures).
#![allow(dead_code)]

use std::path::Path;
use std::sync::Mutex;

use asset_catalog::classify::llm::{BatchApi, PlanFile};
use serde_json::{json, Value};

use crate::env::Env;
use crate::synth;

/// A PNG that differs per `n` (so every asset has its own blob).
pub fn distinct_png(n: u32) -> Vec<u8> {
    synth::png(16, 16, move |x, y| {
        [
            (n * 7 % 256) as u8,
            ((x * 16 + n) % 256) as u8,
            ((y * 16 + n * 3) % 256) as u8,
            255,
        ]
    })
}

/// Pack `pack` with `per` images for each family name: `<family>_1.png` ... `<family>_<per>.png`.
pub fn family_pack(e: &Env, pack: &str, families: &[&str], per: u32) {
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut n = 0;
    for f in families {
        for i in 1..=per {
            n += 1;
            files.push((format!("Art/{f}_{i}.png"), distinct_png(n)));
        }
    }
    let refs: Vec<(&str, Vec<u8>)> = files.iter().map(|(p, b)| (p.as_str(), b.clone())).collect();
    e.add_pack(pack, &refs);
}

pub struct FakeApi {
    pub status: Mutex<String>,
    pub results: Mutex<String>,
    pub created: Mutex<Vec<String>>,
}

impl FakeApi {
    pub fn new() -> FakeApi {
        FakeApi {
            status: Mutex::new("in_progress".into()),
            results: Mutex::new(String::new()),
            created: Mutex::new(Vec::new()),
        }
    }
    fn batch(&self) -> Value {
        let s = self.status.lock().unwrap().clone();
        json!({
            "id": "msgbatch_FAKE1", "type": "message_batch", "processing_status": s,
            "request_counts": {"processing": 0, "succeeded": 1, "errored": 0, "canceled": 0, "expired": 0},
            "results_url": if s == "ended" { json!("https://fake.invalid/results") } else { Value::Null },
        })
    }
}

impl BatchApi for FakeApi {
    fn create(&self, requests_jsonl: &Path) -> Result<Value, String> {
        let text = std::fs::read_to_string(requests_jsonl).map_err(|e| e.to_string())?;
        self.created.lock().unwrap().push(text);
        Ok(self.batch())
    }
    fn retrieve(&self, id: &str) -> Result<Value, String> {
        assert_eq!(id, "msgbatch_FAKE1");
        Ok(self.batch())
    }
    fn results(&self, _url: &str, dest: &Path) -> Result<(), String> {
        std::fs::write(dest, self.results.lock().unwrap().as_bytes()).map_err(|e| e.to_string())
    }
}

/// A succeeded result line with one label per cell of the request (`label(cell)` builds it).
pub fn succeeded(plan: &PlanFile, idx: usize, label: impl Fn(u32) -> Value) -> String {
    let r = &plan.requests[idx];
    let labels: Vec<Value> = r.cells.iter().map(|c| label(c.cell)).collect();
    json!({"custom_id": r.custom_id, "result": {"type": "succeeded", "message": {
        "id": "msg_1", "type": "message", "role": "assistant", "model": "claude-haiku-5-5",
        "content": [{"type": "text", "text": "ok"},
                    {"type": "tool_use", "id": "tu_1", "name": "record_labels", "input": {"labels": labels}}],
        "stop_reason": "tool_use", "usage": {"input_tokens": 100, "output_tokens": 40}}}})
    .to_string()
}

pub fn simple_label(cell: u32, category: &str) -> Value {
    json!({"cell": cell, "kind": "sprite", "category": category,
           "facets": {"style": "pixel"}, "tags": ["Wood Thing", "prop"], "confidence": 0.9})
}

pub fn status_line(plan: &PlanFile, idx: usize, kind: &str) -> String {
    json!({"custom_id": plan.requests[idx].custom_id, "result": {"type": kind}}).to_string()
}
