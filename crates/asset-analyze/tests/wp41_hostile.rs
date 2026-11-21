//! WP-41 acceptance: hostile input never panics, never stalls, never balloons (§19.2.3, §19.2.10).

use std::path::Path;
use std::time::{Duration, Instant};

use asset_analyze::{analyze, AnalysisEnvelope, AnalysisStatus, Limits};

#[allow(dead_code)]
#[path = "../examples/gen_pathological.rs"]
mod gen;

/// Run on a 16 MiB-stack thread, as `asset-catalog::analysis` does.
fn run_big_stack(
    ext: String,
    name: String,
    bytes: Vec<u8>,
) -> (Option<AnalysisEnvelope>, Duration) {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(move || {
            let t = Instant::now();
            let none = |_: &str| Err::<Vec<u8>, String>("not found".into());
            let r = analyze(&ext, &name, &bytes, &none, &Limits::default());
            (r, t.elapsed())
        })
        .unwrap()
        .join()
        .expect("analyze must never panic outward")
}

fn peak_rss_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    l.split_whitespace().nth(1)?.parse().ok()
}

#[test]
fn pathological_dataset_never_panics() {
    let dir = tempfile::tempdir().unwrap();
    let names = gen::generate(dir.path()).unwrap();
    assert!(names.len() >= 30, "{} files", names.len());
    let expect: std::collections::HashMap<_, _> =
        gen::all().into_iter().map(|g| (g.name, g.expect)).collect();
    let mut slow = Vec::new();
    for name in &names {
        let path = dir.path().join(name);
        let bytes = std::fs::read(&path).unwrap();
        let p = Path::new(name);
        let ext = p.extension().unwrap().to_string_lossy().to_lowercase();
        let stem = p.file_stem().unwrap().to_string_lossy().into_owned();
        let (env, took) = run_big_stack(ext.clone(), stem, bytes);
        let env = env.unwrap_or_else(|| panic!("{name}: no analyzer for .{ext}"));
        assert_eq!(env.format, 1, "{name}");
        if expect[name.as_str()] == gen::Expect::NotOk {
            assert_ne!(
                env.status,
                AnalysisStatus::Ok,
                "{name} should be failed or partial: {:?}",
                env.facts
            );
        }
        if env.status == AnalysisStatus::Failed {
            assert!(env.reason.is_some(), "{name}: failed without a reason");
        }
        // the envelope round-trips through the cache format
        let json = serde_json::to_string(&env).unwrap();
        assert!(asset_core::facts::parse_envelope(&json).is_some(), "{name}");
        if took >= Duration::from_secs(2) {
            slow.push(format!("{name}: {took:?}"));
        }
    }
    assert!(slow.is_empty(), "files over 2 s: {slow:?}");
    if let Some(kb) = peak_rss_kb() {
        assert!(kb < 512 * 1024, "peak RSS {kb} kB");
    }
}

#[test]
fn fbx_offset_loop_and_depth() {
    let l = Limits::default();
    let none = |_: &str| Err::<Vec<u8>, String>(String::new());
    for (name, bytes, reasons) in [
        (
            "backwards",
            gen::fbx_end_offset_backwards(),
            &["malformed"][..],
        ),
        (
            "past_eof",
            gen::fbx_end_offset_past_eof(),
            &["malformed"][..],
        ),
        (
            "depth",
            gen::fbx_deep(10_000),
            &["limit:depth", "malformed"][..],
        ),
    ] {
        let t = Instant::now();
        let e = analyze("fbx", "x", &bytes, &none, &l).unwrap();
        assert!(t.elapsed() < Duration::from_secs(1), "{name}");
        assert_eq!(e.status, AnalysisStatus::Failed, "{name}");
        let r = e.reason.as_deref().unwrap();
        assert!(reasons.contains(&r), "{name}: {r}");
    }
    // a lowered depth limit is honoured on a legitimately nested file
    let tight = Limits {
        max_fbx_depth: 4,
        ..Limits::default()
    };
    let e = analyze("fbx", "x", &gen::fbx_deep(10), &none, &tight).unwrap();
    assert_eq!(e.reason.as_deref(), Some("limit:depth"));
    let ok = analyze("fbx", "x", &gen::fbx_deep(10), &none, &l).unwrap();
    assert_ne!(ok.status, AnalysisStatus::Failed, "{:?}", ok.reason);
}

#[test]
fn panic_is_recorded() {
    asset_analyze::limits::TEST_PANIC.with(|c| c.set(true));
    let none = |_: &str| Err::<Vec<u8>, String>(String::new());
    let e = analyze("png", "x", b"irrelevant", &none, &Limits::default()).unwrap();
    asset_analyze::limits::TEST_PANIC.with(|c| c.set(false));
    assert_eq!(e.status, AnalysisStatus::Failed);
    assert_eq!(e.reason.as_deref(), Some("panic"));
    assert_eq!(e.analyzer, "image");
    // and the next call is normal again
    let e = analyze("png", "x", b"irrelevant", &none, &Limits::default()).unwrap();
    assert_ne!(e.reason.as_deref(), Some("panic"));
}

#[test]
fn oversized_input_is_refused_before_parsing() {
    let tight = Limits {
        max_file_bytes: 16,
        ..Limits::default()
    };
    let none = |_: &str| Err::<Vec<u8>, String>(String::new());
    for ext in ["gltf", "obj", "fbx", "png", "xml", "wav", "ttf"] {
        let e = analyze(ext, "x", &[b'a'; 17], &none, &tight).unwrap();
        assert_eq!(e.reason.as_deref(), Some("limit:file_bytes"), "{ext}");
    }
    // An extension without an analyzer (`blend` has one since WP-76, contract v5 §19.26.3).
    assert!(analyze("psd", "x", b"x", &none, &tight).is_none());
}

#[test]
fn every_prefix_of_real_fixtures_is_safe() {
    // Truncation fuzz over small valid files: no panic, always an envelope.
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/wp41");
    let none = |_: &str| Err::<Vec<u8>, String>(String::new());
    for (file, ext) in [
        ("sine_pcm16.wav", "wav"),
        ("sine.ogg", "ogg"),
        ("sine.mp3", "mp3"),
        ("sine.flac", "flac"),
        ("mini.ttf", "ttf"),
    ] {
        let bytes = std::fs::read(dir.join(file)).unwrap();
        let step = (bytes.len() / 60).max(1);
        for cut in (0..bytes.len()).step_by(step) {
            let e = analyze(ext, "x", &bytes[..cut], &none, &Limits::default());
            assert!(e.is_some(), "{file}@{cut}");
        }
        // a flipped byte every so often
        let mut b = bytes.clone();
        for i in (0..b.len()).step_by(97) {
            b[i] ^= 0xA5;
        }
        assert!(
            analyze(ext, "x", &b, &none, &Limits::default()).is_some(),
            "{file} flipped"
        );
    }
}
