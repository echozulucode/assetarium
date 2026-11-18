//! WP-55: fixes from the FE-5 review of the Haiku batch job. Loopback only; no real API, no key
//! other than a dummy.

#[path = "fixtures/wp54/common.rs"]
mod common;
#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use asset_catalog::classify::llm::{
    self, BatchApi, BatchLimits, HttpBatchApi, LlmConfig, PlanFile, PrepareRequest,
};
use asset_catalog::CatalogError;
use common::*;
use env::Env;
use serde_json::{json, Value};

fn prep(e: &Env, cfg: &LlmConfig) -> llm::PrepareOutcome {
    let r = e.reader();
    llm::prepare_batches(
        &e.cfg,
        &r,
        cfg,
        &PrepareRequest::default(),
        &BatchLimits::default(),
    )
    .unwrap()
}

fn one_cell() -> LlmConfig {
    LlmConfig {
        cells: 1,
        ..LlmConfig::default()
    }
}

/// Reads one request (head only is enough for GET), records its head, answers `reply(head)`.
fn serve(
    listener: TcpListener,
    seen: Arc<Mutex<Vec<String>>>,
    reply: impl Fn(&str) -> String + Send + 'static,
) {
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut s) = stream else { continue };
            s.set_read_timeout(Some(Duration::from_secs(5))).ok();
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                match s.read(&mut tmp) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => buf.extend_from_slice(&tmp[..n]),
                }
            }
            let head = String::from_utf8_lossy(&buf).into_owned();
            seen.lock().unwrap().push(head.clone());
            let _ = s.write_all(reply(&head).as_bytes());
        }
    });
}

// ---------------------------------------------------------------------------------------- H1

#[test]
fn redirects_never_carry_the_key() {
    // B is where the redirect points; it must never be contacted.
    let b = TcpListener::bind("127.0.0.1:0").unwrap();
    let b_url = format!("http://{}", b.local_addr().unwrap());
    let b_seen = Arc::new(Mutex::new(Vec::new()));
    serve(b, b_seen.clone(), |_| {
        "HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\n{}".into()
    });
    // A is the API stand-in and answers every request with a 302 to B.
    let a = TcpListener::bind("127.0.0.1:0").unwrap();
    let a_url = format!("http://{}", a.local_addr().unwrap());
    let a_seen = Arc::new(Mutex::new(Vec::new()));
    let target = format!("{b_url}/steal");
    serve(a, a_seen.clone(), move |_| {
        format!("HTTP/1.1 302 Found\r\nlocation: {target}\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
    });

    let api = HttpBatchApi::new("sk-test-XYZ".into(), &a_url);
    let err = api.retrieve("msgbatch_1").unwrap_err();
    assert!(err.contains("302") && !err.contains("XYZ"), "{err}");
    let dest = std::env::temp_dir().join(format!("wp55-h1-{}", std::process::id()));
    let err = api
        .results(
            &format!("{a_url}/v1/messages/batches/msgbatch_1/results"),
            &dest,
        )
        .unwrap_err();
    assert!(err.contains("302") && !err.contains("XYZ"), "{err}");
    let _ = std::fs::remove_file(&dest);

    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(a_seen.lock().unwrap().len(), 2, "both requests reached A");
    assert!(
        a_seen.lock().unwrap()[0]
            .to_lowercase()
            .contains("x-api-key"),
        "the key goes to the API base"
    );
    assert!(
        b_seen.lock().unwrap().is_empty(),
        "the redirect target was contacted: {:?}",
        b_seen.lock().unwrap()
    );
}

// ---------------------------------------------------------------------------------------- M1, M3

fn five(e: &Env) -> (String, PlanFile) {
    family_pack(e, "fx", &["tree", "rock"], 2);
    let out = prep(e, &one_cell());
    let local = out.batches[0].local.clone();
    let pf = llm::read_plan(&e.cfg, &local).unwrap();
    (local, pf)
}

#[test]
fn model_answers_keep_only_the_tools_facets() {
    let e = Env::new();
    let (local, pf) = five(&e);
    let label = |c: u32| {
        json!({"cell": c, "kind": "sprite", "category": "prop", "confidence": 0.9,
               "facets": {"style": "pixel", "rigged": "true", "animated": "true",
                          "tile_size": "999", "variant": "x"}})
    };
    let file = e.base().join("results.jsonl");
    std::fs::write(
        &file,
        format!(
            "{}\n{}\n",
            succeeded(&pf, 0, label),
            succeeded(&pf, 1, label)
        ),
    )
    .unwrap();
    let rep = llm::ingest(&e.cfg, &local, Some(&file)).unwrap();
    assert_eq!(
        rep.out_of_vocabulary, 8,
        "four facets dropped per request: {rep:?}"
    );
    let path = e.cfg.catalog().unwrap().join("packs/fx/tags.llm.ndjson");
    let tf = asset_core::classify::tagfile::read(&path).unwrap().unwrap();
    assert!(!tf.lines.is_empty());
    for l in &tf.lines {
        assert_eq!(l.facets.len(), 1, "{l:?}");
        assert_eq!(l.facets.get("style").map(String::as_str), Some("pixel"));
    }
}

#[test]
fn prepare_restores_cached_answers_and_ingest_fills_the_cache() {
    let e = Env::new();
    let (local, pf) = five(&e);
    let file = e.base().join("results.jsonl");
    std::fs::write(
        &file,
        format!(
            "{}\n{}\n",
            succeeded(&pf, 0, |c| simple_label(c, "prop")),
            succeeded(&pf, 1, |c| simple_label(c, "prop"))
        ),
    )
    .unwrap();
    llm::ingest(&e.cfg, &local, Some(&file)).unwrap();
    let path = e.cfg.catalog().unwrap().join("packs/fx/tags.llm.ndjson");
    assert!(path.is_file());
    assert_eq!(e.cache_count("SELECT count(*) FROM llm_cache", None), 4);

    // The tag file is lost (a branch switch, a bad merge); the cache still has the answers.
    std::fs::remove_file(&path).unwrap();
    let out = prep(&e, &one_cell());
    assert!(out.batches.is_empty(), "nothing is asked again");
    assert_eq!(out.skipped.cached, 4);
    assert_eq!(out.skipped.restored_from_cache, 4);
    let tf = asset_core::classify::tagfile::read(&path).unwrap().unwrap();
    assert_eq!(tf.lines.len(), 4);
    assert!(tf.lines.iter().all(|l| l.provisional && l.blob.is_some()));
    assert!(tf
        .lines
        .iter()
        .all(|l| l.category.as_deref() == Some("prop")));
    // And the index shows them.
    let d = e.reader().asset(&tf.lines[0].a).unwrap();
    assert_eq!(d.category.as_deref(), Some("prop"));

    // A second prepare finds the lines and writes nothing.
    let before = std::fs::read(&path).unwrap();
    let out = prep(&e, &one_cell());
    assert_eq!(out.skipped.restored_from_cache, 0);
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

// ---------------------------------------------------------------------------------------- L2

struct BreaksBatchJson {
    dir: std::path::PathBuf,
    calls: AtomicUsize,
}

impl BatchApi for BreaksBatchJson {
    fn create(&self, _requests: &Path) -> Result<Value, String> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        // The batch exists at the API, but batch.json cannot be written: its place is taken by a
        // folder.
        std::fs::create_dir(self.dir.join("batch.json")).map_err(|e| e.to_string())?;
        Ok(json!({"id": "msgbatch_KEEPME", "processing_status": "in_progress"}))
    }
    fn retrieve(&self, _id: &str) -> Result<Value, String> {
        Err("unused".into())
    }
    fn results(&self, _url: &str, _dest: &Path) -> Result<(), String> {
        Err("unused".into())
    }
}

#[test]
fn submit_keeps_the_batch_id_when_batch_json_fails() {
    let e = Env::new();
    let (local, _pf) = five(&e);
    let dir = llm::batches_dir(&e.cfg).join(&local);
    let api = BreaksBatchJson {
        dir: dir.clone(),
        calls: AtomicUsize::new(0),
    };
    let err = llm::submit(&e.cfg, &local, 100.0, &api).unwrap_err();
    assert!(matches!(err, CatalogError::Unavailable(_)), "{err:?}");
    assert!(err.to_string().contains("msgbatch_KEEPME"), "{err}");
    let marker = std::fs::read_to_string(dir.join("submit.marker")).unwrap();
    assert!(marker.contains("msgbatch_KEEPME"), "{marker}");
    // and a second submit is refused, so the batch is not created twice
    assert!(llm::submit(&e.cfg, &local, 100.0, &api).is_err());
    assert_eq!(api.calls.load(Ordering::SeqCst), 1);
}

// ---------------------------------------------------------------------------------------- L7

#[test]
fn legend_names_lose_separators_and_format_characters() {
    let e = Env::new();
    let name = "evil\u{2028}line\u{2029}para\u{200B}zw\u{202E}rtl\u{FEFF}bom\u{E0041}tag";
    let rel = format!("Art/{name}_1.png");
    e.add_pack("fx", &[(rel.as_str(), distinct_png(1))]);
    let out = prep(&e, &one_cell());
    let text =
        std::fs::read_to_string(Path::new(&out.batches[0].dir).join("requests.jsonl")).unwrap();
    for c in [
        '\u{2028}',
        '\u{2029}',
        '\u{200B}',
        '\u{202E}',
        '\u{FEFF}',
        '\u{E0041}',
    ] {
        assert!(!text.contains(c), "U+{:04X} reached the prompt", c as u32);
    }
    assert!(
        text.contains("evil line para zw"),
        "{}",
        &text[..text.len().min(400)]
    );
}
