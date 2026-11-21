//! WP-77A (FE-8): the WP-77A hostile files through the analyzers, and the ZWS cap (M1). The
//! renderer side is `asset-render/tests/wp77_fe8.rs`. Every input is generated
//! (`pathological/wp77_fe8.rs`).

use std::time::{Duration, Instant};

use asset_analyze::{analyze, AnalysisStatus, Limits};

#[path = "../examples/pathological/wp76_fbx_blend.rs"]
mod wp76_fbx_blend;

#[path = "../examples/pathological/wp77_fe8.rs"]
mod wp77_fe8;

#[allow(dead_code)]
#[path = "../src/parse/swfraw.rs"]
mod swfraw;

fn none(_: &str) -> Result<Vec<u8>, String> {
    Err("not found".into())
}

fn vm_hwm_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    l.split_whitespace().nth(1)?.parse().ok()
}

/// One test at a time: the bar test reads the process's peak RSS.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Every WP-77A file through `analyze` on a 16 MiB stack, generated one at a time: no escaped
/// panic, < 2 s each, failed/partial where the set says so, peak RSS < 512 MB.
#[test]
fn fe8_recipes_through_the_analyzers() {
    let _s = serial();
    let mut log = Vec::new();
    let mut bad = Vec::new();
    for (name, gen, not_ok) in wp77_fe8::recipes() {
        let bytes = gen();
        let ext = name.rsplit('.').next().unwrap().to_owned();
        let (e, took) = std::thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn(move || {
                let t = Instant::now();
                let e = analyze(&ext, "x", &bytes, &none, &Limits::default());
                (e, t.elapsed())
            })
            .unwrap()
            .join()
            .unwrap_or_else(|_| panic!("{name}: analyze panicked outward"));
        let e = e.unwrap_or_else(|| panic!("{name}: no analyzer"));
        log.push(format!("{name}: {took:?} {:?} {:?}", e.status, e.reason));
        if took >= Duration::from_secs(2) {
            bad.push(format!("{name}: {took:?}"));
        }
        if e.reason.as_deref() == Some("panic") {
            bad.push(format!("{name}: panic"));
        }
        if not_ok && e.status == AnalysisStatus::Ok {
            bad.push(format!("{name}: should be failed or partial"));
        }
    }
    println!("{}", log.join("\n"));
    assert!(bad.is_empty(), "{bad:#?}");
    if let Some(kb) = vm_hwm_kb() {
        println!("peak RSS {kb} kB");
        assert!(kb < 512 * 1024, "peak RSS {kb} kB");
    }
}

/// M1: the ZWS cap is the contract's floor (32 MiB); FE-8's 110 MB literal-heavy body and one
/// byte past the cap are refused from the header; a literal-heavy body under it decodes.
#[test]
fn zws_cap() {
    let _s = serial();
    assert_eq!(swfraw::ZWS_MAX_UNCOMPRESSED, 32 * 1024 * 1024);
    let fe8 = wp77_fe8::zws_literal(110_000_000, Some(1 << 16));
    let e = analyze("swf", "x", &fe8, &none, &Limits::default()).unwrap();
    assert_eq!(
        (e.status, e.reason.as_deref()),
        (AnalysisStatus::Failed, Some("limit:uncompressed"))
    );
    let over = wp77_fe8::zws_literal(
        wp77_fe8::zws_payload_for(swfraw::ZWS_MAX_UNCOMPRESSED + 1),
        Some(1 << 16),
    );
    let h = swfraw::head(&over);
    assert_eq!(h, Err("limit:uncompressed".to_string()));
    let small = wp77_fe8::zws_literal(wp77_fe8::zws_payload_for(1 << 20), None);
    let h = swfraw::head(&small).unwrap();
    let fws = swfraw::unlzma(&small, &h).unwrap();
    assert_eq!(fws.len(), 1 << 20);
    let e = analyze("swf", "x", &small, &none, &Limits::default()).unwrap();
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    assert_eq!(e.facts["signature"], "ZWS");
}

/// QA-10 D-5: `shownFrames` counts every top-level ShowFrame (up to 65,535), not only those
/// within the 200,000-tag walk.
#[test]
fn shown_frames_past_the_tag_walk() {
    let _s = serial();
    let e = analyze(
        "swf",
        "x",
        &wp77_fe8::swf_65535_frames(),
        &none,
        &Limits::default(),
    )
    .unwrap();
    assert_eq!(e.facts["shownFrames"], 65_535);
    assert_eq!(swfraw::frame_count(&[]), 1);
    // the scan's cost bound: a CWS of 128 MiB of 2-byte tags (~67M headers)
    let b = wp77_fe8::swf_scan_128m();
    let t = Instant::now();
    let e = analyze("swf", "x", &b, &none, &Limits::default()).unwrap();
    let took = t.elapsed();
    println!("128 MiB of 2-byte tags: analyze {took:?}");
    assert_eq!(e.facts["shownFrames"], 1);
    assert!(took < Duration::from_secs(2), "{took:?}");
}
