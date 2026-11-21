//! WP-76A2 acceptance, analyzers (contract v5 §19.26.4-§19.26.7): ZWS facts equal their CWS
//! twins', the ZWS caps and throughput, SWF `shownFrames` and frame sampling, TILED v3 facts and
//! projected index sizes, binary DXF through the ASCII pipeline, and the WP-76A2 hostile set.

use std::time::{Duration, Instant};

use asset_analyze::{analyze, AnalysisEnvelope, AnalysisStatus, Limits};
use serde_json::Value;

#[path = "fixtures/wp72/mod.rs"]
mod fx;

#[path = "fixtures/wp76a2/mod.rs"]
mod f76;

#[path = "../examples/pathological/wp76_swf_tmx_dxf.rs"]
mod hostile;

#[allow(dead_code)]
#[path = "../src/parse/swfraw.rs"]
mod swfraw;

/// The memory-heavy tests of this file run one at a time (peak RSS is per process).
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn none(_: &str) -> Result<Vec<u8>, String> {
    Err("not found".into())
}

fn run(ext: &str, bytes: &[u8]) -> AnalysisEnvelope {
    analyze(ext, "x", bytes, &none, &Limits::default()).unwrap()
}

fn run_with(
    ext: &str,
    bytes: &[u8],
    f: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> AnalysisEnvelope {
    analyze(ext, "x", bytes, f, &Limits::default()).unwrap()
}

fn reason(e: &AnalysisEnvelope) -> &str {
    e.reason.as_deref().unwrap_or("")
}

fn peak_rss_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    l.split_whitespace().nth(1)?.parse().ok()
}

fn without(mut v: Value, keys: &[&str]) -> Value {
    for k in keys {
        v.as_object_mut().unwrap().remove(*k);
    }
    v
}

// ------------------------------------------------------------------ ZWS

#[test]
fn zws_facts_equal_their_cws_twins() {
    let _s = serial();
    for (name, swf) in [
        ("solid_rect", fx::swfgen::solid_rect(false)),
        ("nested_sprite", fx::swfgen::nested_sprite()),
        ("lossless_bitmap", fx::swfgen::lossless_bitmap()),
        ("gradient (FWS)", fx::swfgen::gradient()),
        ("ten_frames", f76::ten_frames(swf::Compression::Zlib)),
    ] {
        let a = run("swf", &swf);
        let z = f76::as_zws(&swf);
        assert_eq!(&z[..3], b"ZWS");
        let b = run("swf", &z);
        assert_eq!(a.status, AnalysisStatus::Ok, "{name}");
        assert_eq!(b.status, AnalysisStatus::Ok, "{name}: {:?}", b.reason);
        assert_eq!(b.facts["signature"], "ZWS", "{name}");
        assert_eq!(
            without(a.facts.clone(), &["signature"]),
            without(b.facts.clone(), &["signature"]),
            "{name}"
        );
        assert_eq!(a.index, b.index, "{name}");
    }
}

#[test]
fn zws_caps() {
    let _s = serial();
    // declared 128 MiB + 1: refused before decoding
    let e = run(
        "swf",
        &hostile::zws(
            13,
            128 * 1024 * 1024 + 1,
            &hostile::lzma_runs(&[4096], 1 << 16),
        ),
    );
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Failed, "limit:uncompressed")
    );
    // declared 1 KiB with a 65 KiB stream: exactly 1 KiB decoded (zeros)
    let b = hostile::zws(13, 1024, &hostile::lzma_runs(&[1016, 64 * 1024], 1 << 16));
    let h = swfraw::head(&b).unwrap();
    let fws = swfraw::unlzma(&b, &h).unwrap();
    assert_eq!(fws.len(), 1024);
    assert_eq!(&fws[..8], &[b'F', b'W', b'S', 13, 0, 4, 0, 0]);
    assert!(fws[8..].iter().all(|c| *c == 0));
    // the same with real content (4 KiB): the first 1016 body bytes, nothing more
    let full = f76::empty_frames(2000, 24.0);
    assert!(full.len() > 4000);
    let mut z = f76::as_zws(&full);
    z[4..8].copy_from_slice(&1024u32.to_le_bytes());
    let fws = swfraw::unlzma(&z, &swfraw::head(&z).unwrap()).unwrap();
    assert_eq!(fws.len(), 1024);
    assert_eq!(&fws[8..], &full[8..1024]);
    // truncated stream: header facts, partial
    let mut z = f76::as_zws(&full);
    z.truncate(z.len() / 2);
    let e = run("swf", &z);
    assert_eq!(
        (e.status, reason(&e)),
        (AnalysisStatus::Partial, "malformed:lzma")
    );
    assert_eq!(e.facts["signature"], "ZWS");
    assert_eq!(e.facts["declaredLength"], full.len() as u64);
    assert_eq!(e.facts["shownFrames"], Value::Null);
    // a stream shorter than declared, and properties only
    for (name, b, _) in hostile::all() {
        if ["zws_short.swf", "zws_props_only.swf", "zws_truncated.swf"].contains(&name) {
            assert_eq!(reason(&run("swf", &b)), "malformed:lzma", "{name}");
        }
    }
    // a 4 GiB dictionary with a 1 KiB output allocates nothing large
    let b = hostile::zws(13, 1024, &hostile::lzma_runs(&[1016], u32::MAX));
    let before = peak_rss_kb();
    let e = run("swf", &b);
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    if let (Some(a), Some(z)) = (before, peak_rss_kb()) {
        assert!(z - a < 16 * 1024, "peak RSS grew {} kB", z - a);
    }
}

/// The §19.26.4 throughput gate: zeros at the cap decoded (and the facts read) in the
/// pathological profile. The cap was 128 MiB; WP-77A (FE-8 M1) brought it to 32 MiB for
/// literal-heavy streams (`tests/wp77_fe8.rs`).
#[test]
fn zws_throughput_128_mib_of_zeros() {
    let _s = serial();
    let b = hostile::zws_zeros(swfraw::ZWS_MAX_UNCOMPRESSED as u32);
    assert!(b.len() < 64 * 1024, "{} bytes", b.len());
    // decode (LZMA into blocks, then the `swf` crate's header read and copy)
    let t = Instant::now();
    let buf = swfraw::open(&b).unwrap();
    let decode = t.elapsed();
    // 128 MiB less the 8-byte file header and the 5-byte stage/rate/count of an all-zero body
    assert_eq!(buf.data.len() as u64, swfraw::ZWS_MAX_UNCOMPRESSED - 8 - 5);
    drop(buf);
    let t = Instant::now();
    let e = run("swf", &b);
    let facts = t.elapsed();
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    eprintln!(
        "ZWS 128 MiB of zeros: decode {decode:?}, analyze {facts:?}, peak RSS {:?} kB",
        peak_rss_kb()
    );
    assert!(decode < Duration::from_millis(1500), "decode {decode:?}");
    assert!(facts < Duration::from_secs(2), "analyze {facts:?}");
}

// ------------------------------------------------------------------ frames

#[test]
fn frame_count_rate_and_sampling() {
    assert_eq!(swfraw::sample_frames(10), (1..=10).collect::<Vec<_>>());
    assert_eq!(swfraw::sample_frames(1), vec![1]);
    assert_eq!(swfraw::sample_frames(120), (1..=120).collect::<Vec<_>>());
    for n in [121u32, 1000, 65_535] {
        let s = swfraw::sample_frames(n);
        assert_eq!(s.len(), 120, "{n}");
        assert_eq!((s[0], s[119]), (1, n), "{n}");
        assert!(s.windows(2).all(|w| w[0] < w[1]), "{n}");
    }
    for (raw, want) in [
        (24.0f32, 24.0f32),
        (0.0, 12.0),
        (-3.0, 12.0),
        (f32::NAN, 12.0),
        (f32::INFINITY, 12.0),
        (0.25, 1.0),
        (100.0, 60.0),
    ] {
        assert_eq!(swfraw::frame_rate(raw), want, "{raw}");
    }
    let e = run("swf", &f76::ten_frames(swf::Compression::Zlib));
    assert_eq!(
        (e.facts["frames"].clone(), e.facts["shownFrames"].clone()),
        (10.into(), 10.into())
    );
    let e = run("swf", &f76::empty_frames(0, 24.0));
    assert_eq!(e.facts["shownFrames"], 1, "no ShowFrame: N = 1");
    let e = run("swf", &f76::empty_frames(70_000, 24.0));
    assert_eq!(e.facts["shownFrames"], 65_535);
}

// ------------------------------------------------------------------ TMX

fn png_fetch() -> impl Fn(&str) -> Result<Vec<u8>, String> {
    let png = f76::tiles_png(9, 64, 32, true);
    move |u: &str| {
        if u == "t.png" {
            Ok(png.clone())
        } else {
            Err("not found".into())
        }
    }
}

#[test]
fn tiled_v3_facts_and_projected_sizes() {
    // orthogonal: the version 2 size, and the new facts at their defaults
    let e = run(
        "tmx",
        &fx::tmx(fx::Enc::Csv, 2, 1, &[1, 2], None, "tiles.png"),
    );
    assert_eq!((e.index.width, e.index.height), (Some(16), Some(8)));
    assert_eq!(
        (
            &e.facts["staggerAxis"],
            &e.facts["staggerIndex"],
            &e.facts["hexSideLength"],
            &e.facts["renderOrder"]
        ),
        (
            &Value::from("y"),
            &Value::from("odd"),
            &Value::from(0),
            &Value::from("right-down")
        )
    );
    let f = png_fetch();
    let size = |attrs: &str, w: u32, h: u32| {
        let gids: Vec<u32> = (0..w * h).map(|i| i % 9 + 1).collect();
        let tmx = f76::tmx_map(attrs, (64, 32), 9, "", &f76::csv_layer(w, h, &gids, ""));
        let e = run_with("tmx", &tmx, &f);
        assert_eq!(e.status, AnalysisStatus::Ok, "{attrs}: {:?}", e.reason);
        (
            e.index.width.unwrap_or(0),
            e.index.height.unwrap_or(0),
            e.facts,
        )
    };
    // isometric 3 x 2 (64 x 32): 160 x 80
    let (w, h, _) = size(
        r#"orientation="isometric" width="3" height="2" tilewidth="64" tileheight="32""#,
        3,
        2,
    );
    assert_eq!((w, h), (160, 80));
    // staggered 3 x 3: axis y -> 224 x 64, axis x -> 128 x 112 (either index)
    for idx in ["odd", "even"] {
        let (w, h, _) = size(
            &format!(
                r#"orientation="staggered" staggeraxis="y" staggerindex="{idx}" width="3" height="3" tilewidth="64" tileheight="32""#
            ),
            3,
            3,
        );
        assert_eq!((w, h), (224, 64), "y {idx}");
        let (w, h, _) = size(
            &format!(
                r#"orientation="staggered" staggeraxis="x" staggerindex="{idx}" width="3" height="3" tilewidth="64" tileheight="32""#
            ),
            3,
            3,
        );
        assert_eq!((w, h), (128, 112), "x {idx}");
    }
    // hexagonal axis y, side 16, 32 x 32 tiles: rows every 24 px, odd rows shifted 16 px
    let gids: Vec<u32> = (1..=9).collect();
    let tmx = f76::tmx_map(
        r#"orientation="hexagonal" staggeraxis="y" staggerindex="odd" hexsidelength="16" renderorder="left-up" width="3" height="3" tilewidth="32" tileheight="32""#,
        (32, 32),
        9,
        "",
        &f76::csv_layer(3, 3, &gids, ""),
    );
    let e = run_with("tmx", &tmx, &f);
    assert_eq!((e.index.width, e.index.height), (Some(112), Some(80)));
    assert_eq!(e.facts["hexSideLength"], 16);
    assert_eq!(e.facts["renderOrder"], "left-up");
    // the side length is clamped to the tile size along the stagger axis
    let tmx = String::from_utf8(tmx)
        .unwrap()
        .replace(r#"hexsidelength="16""#, r#"hexsidelength="99""#);
    assert_eq!(
        run_with("tmx", tmx.as_bytes(), &f).facts["hexSideLength"],
        32
    );
    // infinite isometric with chunks at negative coordinates: the union of the cell boxes
    let tmx = f76::tmx_map(
        r#"orientation="isometric" width="4" height="4" tilewidth="64" tileheight="32" infinite="1""#,
        (64, 32),
        9,
        "",
        r#"<layer name="l" width="4" height="4"><data encoding="csv"><chunk x="-2" y="-2" width="2" height="2">1,2,3,4</chunk><chunk x="0" y="0" width="2" height="2">5,6,7,8</chunk></data></layer>"#,
    );
    let e = run_with("tmx", &tmx, &f);
    assert_eq!(e.status, AnalysisStatus::Ok, "{:?}", e.reason);
    assert_eq!((e.index.width, e.index.height), (Some(128), Some(128)));
    // oblique keeps the version 2 size
    let (w, h, facts) = size(
        r#"orientation="oblique" width="3" height="2" tilewidth="64" tileheight="32""#,
        3,
        2,
    );
    assert_eq!(
        (w, h, facts["orientation"].clone()),
        (192, 64, Value::from("oblique"))
    );
}

// ------------------------------------------------------------------ binary DXF

#[test]
fn binary_dxf_facts_equal_ascii() {
    let ascii = f76::dxf_drawing_1071();
    let a = run("dxf", &ascii);
    assert_eq!(a.status, AnalysisStatus::Ok, "{:?}", a.reason);
    assert_eq!(a.facts.get("binaryCodeWidth"), None);
    for width in [1u8, 2] {
        let bin = f76::dxf_to_binary(&ascii, width);
        if width == 1 {
            // 1071 is written as 255 then a u16
            assert!(bin.windows(3).any(|w| w == [0xFF, 0x2F, 0x04]));
        }
        let b = run("dxf", &bin);
        assert_eq!(b.status, AnalysisStatus::Ok, "R{width}: {:?}", b.reason);
        assert_eq!(b.facts["encoding"], "binary");
        assert_eq!(b.facts["binaryCodeWidth"], width);
        assert_eq!(
            without(a.facts.clone(), &["encoding"]),
            without(b.facts.clone(), &["encoding", "binaryCodeWidth"]),
            "width {width}"
        );
        assert_eq!(a.index, b.index);
    }
}

#[test]
fn binary_dxf_hostile() {
    let _s = serial();
    let want = [
        (
            "bin_string_no_nul.dxf",
            AnalysisStatus::Failed,
            "malformed:truncated",
        ),
        (
            "bin_unknown_code.dxf",
            AnalysisStatus::Failed,
            "malformed:group_code",
        ),
        ("bin_3m_pairs.dxf", AnalysisStatus::Failed, "limit:lines"),
        (
            "bin_chunk_past_end.dxf",
            AnalysisStatus::Failed,
            "malformed:truncated",
        ),
        (
            "bin_bad_width.dxf",
            AnalysisStatus::Failed,
            "malformed:binary_dxf",
        ),
        (
            "bin_r12_cut_escape.dxf",
            AnalysisStatus::Failed,
            "malformed:truncated",
        ),
        (
            "bin_arena_doubles.dxf",
            AnalysisStatus::Failed,
            "limit:bytes",
        ),
        ("bin_nan_inf.dxf", AnalysisStatus::Ok, ""),
    ];
    let all = hostile::all();
    for (name, status, why) in want {
        let b = &all.iter().find(|h| h.0 == name).unwrap().1;
        let t = Instant::now();
        let e = run("dxf", b);
        assert!(t.elapsed() < Duration::from_secs(2), "{name}");
        assert_eq!((e.status, reason(&e)), (status, why), "{name}");
        if name == "bin_nan_inf.dxf" {
            // the NaN/inf line is dropped, the other drawn
            assert_eq!(e.facts["entities"]["LINE"], 2);
            assert_eq!(
                e.facts["extents"],
                serde_json::json!([[0.0, 0.0], [10.0, 5.0]])
            );
            assert_eq!(e.facts["binaryCodeWidth"], 2);
        }
    }
}

// ------------------------------------------------------------------ the hostile set

/// Every WP-76A2 hostile file, plus 128 MiB of ZWS zeros (over the cap since WP-77A: refused
/// from the header), through `analyze` on a 16 MiB
/// stack: no escaped panic, < 2 s each, failed/partial where the set says so, peak RSS < 512 MB.
#[test]
fn hostile_set_through_the_analyzers() {
    let _s = serial();
    let mut set = hostile::all();
    set.push((
        "zws_zeros_128mib.swf",
        hostile::zws_zeros(128 * 1024 * 1024),
        false,
    ));
    let mut slow = Vec::new();
    for (name, bytes, not_ok) in set {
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
        if not_ok {
            assert_ne!(
                e.status,
                AnalysisStatus::Ok,
                "{name} should be failed or partial"
            );
        }
        if e.status == AnalysisStatus::Failed {
            assert!(e.reason.is_some(), "{name}");
        }
        if took >= Duration::from_secs(2) {
            slow.push(format!("{name}: {took:?}"));
        }
    }
    assert!(slow.is_empty(), "over 2 s: {slow:?}");
    if let Some(kb) = peak_rss_kb() {
        eprintln!("hostile set (analyzers): peak RSS {kb} kB");
        assert!(kb < 512 * 1024, "peak RSS {kb} kB");
    }
}
