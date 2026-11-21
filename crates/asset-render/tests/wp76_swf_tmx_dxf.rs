//! WP-76A2 acceptance, renderers (contract v5 §19.26.4-§19.26.7): SWF frame 1 equal to the
//! WP-72 renderer's pixels (goldens recorded before the refactor), frames through the display
//! list, morph ratios, timelines, ZWS twins, the per-frame paint budget, TMX projections, render
//! orders and offsets, binary DXF drawn like ASCII, and the WP-76A2 hostile set.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use asset_render::{drawing, swf, tilemap, Raster, RenderError};

#[path = "../../asset-analyze/tests/fixtures/wp72/mod.rs"]
mod fx;

#[path = "../../asset-analyze/tests/fixtures/wp76a2/mod.rs"]
mod f76;

#[allow(dead_code)]
#[path = "../../asset-analyze/examples/pathological/wp72.rs"]
mod hostile72;

#[path = "../../asset-analyze/examples/pathological/wp76_swf_tmx_dxf.rs"]
mod hostile;

/// The memory-heavy tests of this file run one at a time (peak RSS is per process).
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn px(r: &Raster, x: u32, y: u32) -> [u8; 4] {
    let o = ((y * r.width + x) * 4) as usize;
    [r.rgba[o], r.rgba[o + 1], r.rgba[o + 2], r.rgba[o + 3]]
}

fn close(p: [u8; 4], c: [u8; 4], tol: u8) -> bool {
    p.iter().zip(c).all(|(a, b)| a.abs_diff(b) <= tol)
}

fn peak_rss_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    l.split_whitespace().nth(1)?.parse().ok()
}

// ------------------------------------------------------------------ frame-1 goldens

fn fnv(r: &Raster) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in r
        .width
        .to_le_bytes()
        .iter()
        .chain(r.height.to_le_bytes().iter())
        .chain(r.rgba.iter())
    {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn show(r: Result<Raster, RenderError>) -> String {
    match r {
        Ok(r) => format!("Ok({}x{}, {:#018x})", r.width, r.height, fnv(&r)),
        Err(e) => format!("Err({e:?})"),
    }
}

/// `render_swf` (frame 1) of every WP-72 and WP-74 SWF fixture and hostile file at six sizes,
/// recorded with the WP-72 renderer before the WP-76A2 refactor (FNV-1a over size and RGBA, or
/// the error). `lzma.swf` is left out: it was refused as `unsupported:lzma` and is now decoded
/// (a bad stream: `malformed:lzma`).
const GOLDENS: &[(&str, u32, &str)] = &[
    ("solid_rect_false", 64, r#"Ok(64x64, 0x7f494c88989c7589)"#),
    (
        "solid_rect_false",
        100,
        r#"Ok(100x100, 0xcbe397421d9bb565)"#,
    ),
    (
        "solid_rect_false",
        256,
        r#"Ok(256x256, 0x5a6aaba6602af405)"#,
    ),
    (
        "solid_rect_false",
        512,
        r#"Ok(512x512, 0x869173a64ce78ae1)"#,
    ),
    (
        "solid_rect_false",
        1024,
        r#"Ok(1024x1024, 0x4b41adb26bb31fc9)"#,
    ),
    (
        "solid_rect_false",
        2048,
        r#"Ok(2048x2048, 0x6c6a6b95fa15efbd)"#,
    ),
    ("solid_rect_true", 64, r#"Ok(64x64, 0x7f494c88989c7589)"#),
    ("solid_rect_true", 100, r#"Ok(100x100, 0xcbe397421d9bb565)"#),
    ("solid_rect_true", 256, r#"Ok(256x256, 0x5a6aaba6602af405)"#),
    ("solid_rect_true", 512, r#"Ok(512x512, 0x869173a64ce78ae1)"#),
    (
        "solid_rect_true",
        1024,
        r#"Ok(1024x1024, 0x4b41adb26bb31fc9)"#,
    ),
    (
        "solid_rect_true",
        2048,
        r#"Ok(2048x2048, 0x6c6a6b95fa15efbd)"#,
    ),
    ("shared_edge", 64, r#"Ok(64x64, 0x4765fe6fb01f14f1)"#),
    ("shared_edge", 100, r#"Ok(100x100, 0xaade1823f5135085)"#),
    ("shared_edge", 256, r#"Ok(256x256, 0x1cb1a39b05096ded)"#),
    ("shared_edge", 512, r#"Ok(512x512, 0x80f6f3b4c80af665)"#),
    ("shared_edge", 1024, r#"Ok(1024x1024, 0xa789d0133927b8b1)"#),
    ("shared_edge", 2048, r#"Ok(2048x2048, 0xbfa0724d6b737be9)"#),
    ("donut", 64, r#"Ok(64x64, 0xad73a1fafdef4dd1)"#),
    ("donut", 100, r#"Ok(100x100, 0xaedb977dad576729)"#),
    ("donut", 256, r#"Ok(256x256, 0x83eaebce6303da41)"#),
    ("donut", 512, r#"Ok(512x512, 0xeafac2d438ccb53d)"#),
    ("donut", 1024, r#"Ok(1024x1024, 0x069413a405b3a45a)"#),
    ("donut", 2048, r#"Ok(2048x2048, 0x4b5f11cdcdf7d68d)"#),
    ("gradient", 64, r#"Ok(64x64, 0x493bedceb9b22645)"#),
    ("gradient", 100, r#"Ok(100x100, 0x792f7560b914b3e5)"#),
    ("gradient", 256, r#"Ok(256x256, 0x4745b64f885c6595)"#),
    ("gradient", 512, r#"Ok(512x512, 0x6146093436c89165)"#),
    ("gradient", 1024, r#"Ok(1024x1024, 0x87c75eb3b6f6e905)"#),
    ("gradient", 2048, r#"Ok(2048x2048, 0x96458ced03409845)"#),
    ("lossless_bitmap", 64, r#"Ok(64x64, 0x64db0a0bceb6ef05)"#),
    ("lossless_bitmap", 100, r#"Ok(100x100, 0x31986b085271e285)"#),
    ("lossless_bitmap", 256, r#"Ok(256x256, 0x9f3db995234da475)"#),
    ("lossless_bitmap", 512, r#"Ok(512x512, 0x1567748782063cc5)"#),
    (
        "lossless_bitmap",
        1024,
        r#"Ok(1024x1024, 0x6d0a0cc4aed8a8c5)"#,
    ),
    (
        "lossless_bitmap",
        2048,
        r#"Ok(2048x2048, 0x26f751604f76fd45)"#,
    ),
    ("nested_sprite", 64, r#"Ok(64x64, 0x8ac28e5a70656eb6)"#),
    ("nested_sprite", 100, r#"Ok(100x100, 0x9401aa134481875d)"#),
    ("nested_sprite", 256, r#"Ok(256x256, 0x4dc21670929032de)"#),
    ("nested_sprite", 512, r#"Ok(512x512, 0x8d0626d38681bb21)"#),
    (
        "nested_sprite",
        1024,
        r#"Ok(1024x1024, 0xcf60eac7dcdf1836)"#,
    ),
    (
        "nested_sprite",
        2048,
        r#"Ok(2048x2048, 0xeaf6a576576cf1cd)"#,
    ),
    ("sprite_chain_8", 64, r#"Ok(64x64, 0x4aafae2a9e87dd92)"#),
    ("sprite_chain_8", 100, r#"Ok(100x100, 0x00f3c1d1b5332b5d)"#),
    ("sprite_chain_8", 256, r#"Ok(256x256, 0xdb2c90667d89244c)"#),
    ("sprite_chain_8", 512, r#"Ok(512x512, 0x684f87fcc2226be0)"#),
    (
        "sprite_chain_8",
        1024,
        r#"Ok(1024x1024, 0x9f41a6d4dd030f52)"#,
    ),
    (
        "sprite_chain_8",
        2048,
        r#"Ok(2048x2048, 0x4b6e7d7c8d33b652)"#,
    ),
    ("sprite_chain_9", 64, r#"Err(Empty)"#),
    ("sprite_chain_9", 100, r#"Err(Empty)"#),
    ("sprite_chain_9", 256, r#"Err(Empty)"#),
    ("sprite_chain_9", 512, r#"Err(Empty)"#),
    ("sprite_chain_9", 1024, r#"Err(Empty)"#),
    ("sprite_chain_9", 2048, r#"Err(Empty)"#),
    ("deep_sprites_9", 64, r#"Err(Limit("SWF sprite nesting"))"#),
    ("deep_sprites_9", 100, r#"Err(Limit("SWF sprite nesting"))"#),
    ("deep_sprites_9", 256, r#"Err(Limit("SWF sprite nesting"))"#),
    ("deep_sprites_9", 512, r#"Err(Limit("SWF sprite nesting"))"#),
    (
        "deep_sprites_9",
        1024,
        r#"Err(Limit("SWF sprite nesting"))"#,
    ),
    (
        "deep_sprites_9",
        2048,
        r#"Err(Limit("SWF sprite nesting"))"#,
    ),
    (
        "declared_4g.swf",
        64,
        r#"Err(Limit("SWF limit:uncompressed"))"#,
    ),
    (
        "declared_4g.swf",
        100,
        r#"Err(Limit("SWF limit:uncompressed"))"#,
    ),
    (
        "declared_4g.swf",
        256,
        r#"Err(Limit("SWF limit:uncompressed"))"#,
    ),
    (
        "declared_4g.swf",
        512,
        r#"Err(Limit("SWF limit:uncompressed"))"#,
    ),
    (
        "declared_4g.swf",
        1024,
        r#"Err(Limit("SWF limit:uncompressed"))"#,
    ),
    (
        "declared_4g.swf",
        2048,
        r#"Err(Limit("SWF limit:uncompressed"))"#,
    ),
    (
        "zlib_zeros_100mib.swf",
        64,
        r#"Err(Malformed("SWF stage is empty"))"#,
    ),
    (
        "zlib_zeros_100mib.swf",
        100,
        r#"Err(Malformed("SWF stage is empty"))"#,
    ),
    (
        "zlib_zeros_100mib.swf",
        256,
        r#"Err(Malformed("SWF stage is empty"))"#,
    ),
    (
        "zlib_zeros_100mib.swf",
        512,
        r#"Err(Malformed("SWF stage is empty"))"#,
    ),
    (
        "zlib_zeros_100mib.swf",
        1024,
        r#"Err(Malformed("SWF stage is empty"))"#,
    ),
    (
        "zlib_zeros_100mib.swf",
        2048,
        r#"Err(Malformed("SWF stage is empty"))"#,
    ),
    (
        "sprites_64_deep.swf",
        64,
        r#"Err(Limit("SWF sprite nesting"))"#,
    ),
    (
        "sprites_64_deep.swf",
        100,
        r#"Err(Limit("SWF sprite nesting"))"#,
    ),
    (
        "sprites_64_deep.swf",
        256,
        r#"Err(Limit("SWF sprite nesting"))"#,
    ),
    (
        "sprites_64_deep.swf",
        512,
        r#"Err(Limit("SWF sprite nesting"))"#,
    ),
    (
        "sprites_64_deep.swf",
        1024,
        r#"Err(Limit("SWF sprite nesting"))"#,
    ),
    (
        "sprites_64_deep.swf",
        2048,
        r#"Err(Limit("SWF sprite nesting"))"#,
    ),
    ("tag_length_past_eof.swf", 64, r#"Err(Empty)"#),
    ("tag_length_past_eof.swf", 100, r#"Err(Empty)"#),
    ("tag_length_past_eof.swf", 256, r#"Err(Empty)"#),
    ("tag_length_past_eof.swf", 512, r#"Err(Empty)"#),
    ("tag_length_past_eof.swf", 1024, r#"Err(Empty)"#),
    ("tag_length_past_eof.swf", 2048, r#"Err(Empty)"#),
    ("tags_250000.swf", 64, r#"Err(Empty)"#),
    ("tags_250000.swf", 100, r#"Err(Empty)"#),
    ("tags_250000.swf", 256, r#"Err(Empty)"#),
    ("tags_250000.swf", 512, r#"Err(Empty)"#),
    ("tags_250000.swf", 1024, r#"Err(Empty)"#),
    ("tags_250000.swf", 2048, r#"Err(Empty)"#),
    (
        "stage_1e6.swf",
        64,
        r#"Err(Limit("SWF stage over 16,384 px"))"#,
    ),
    (
        "stage_1e6.swf",
        100,
        r#"Err(Limit("SWF stage over 16,384 px"))"#,
    ),
    (
        "stage_1e6.swf",
        256,
        r#"Err(Limit("SWF stage over 16,384 px"))"#,
    ),
    (
        "stage_1e6.swf",
        512,
        r#"Err(Limit("SWF stage over 16,384 px"))"#,
    ),
    (
        "stage_1e6.swf",
        1024,
        r#"Err(Limit("SWF stage over 16,384 px"))"#,
    ),
    (
        "stage_1e6.swf",
        2048,
        r#"Err(Limit("SWF stage over 16,384 px"))"#,
    ),
    ("shape_garbage.swf", 64, r#"Err(Empty)"#),
    ("shape_garbage.swf", 100, r#"Err(Empty)"#),
    ("shape_garbage.swf", 256, r#"Err(Empty)"#),
    ("shape_garbage.swf", 512, r#"Err(Empty)"#),
    ("shape_garbage.swf", 1024, r#"Err(Empty)"#),
    ("shape_garbage.swf", 2048, r#"Err(Empty)"#),
    ("bitmap_65535.swf", 64, r#"Err(Empty)"#),
    ("bitmap_65535.swf", 100, r#"Err(Empty)"#),
    ("bitmap_65535.swf", 256, r#"Err(Empty)"#),
    ("bitmap_65535.swf", 512, r#"Err(Empty)"#),
    ("bitmap_65535.swf", 1024, r#"Err(Empty)"#),
    ("bitmap_65535.swf", 2048, r#"Err(Empty)"#),
    (
        "random.swf",
        64,
        r#"Err(Malformed("SWF malformed:header"))"#,
    ),
    (
        "random.swf",
        100,
        r#"Err(Malformed("SWF malformed:header"))"#,
    ),
    (
        "random.swf",
        256,
        r#"Err(Malformed("SWF malformed:header"))"#,
    ),
    (
        "random.swf",
        512,
        r#"Err(Malformed("SWF malformed:header"))"#,
    ),
    (
        "random.swf",
        1024,
        r#"Err(Malformed("SWF malformed:header"))"#,
    ),
    (
        "random.swf",
        2048,
        r#"Err(Malformed("SWF malformed:header"))"#,
    ),
    (
        "fe7_m1_overdraw.swf",
        64,
        r#"Err(Limit("SWF frame 1 paints over its pixel budget"))"#,
    ),
    (
        "fe7_m1_overdraw.swf",
        100,
        r#"Err(Limit("SWF frame 1 paints over its pixel budget"))"#,
    ),
    (
        "fe7_m1_overdraw.swf",
        256,
        r#"Err(Limit("SWF frame 1 paints over its pixel budget"))"#,
    ),
    (
        "fe7_m1_overdraw.swf",
        512,
        r#"Err(Limit("SWF frame 1 paints over its pixel budget"))"#,
    ),
    (
        "fe7_m1_overdraw.swf",
        1024,
        r#"Err(Limit("SWF frame 1 paints over its pixel budget"))"#,
    ),
    (
        "fe7_m1_overdraw.swf",
        2048,
        r#"Err(Limit("SWF frame 1 paints over its pixel budget"))"#,
    ),
];

#[test]
fn frame_1_equals_the_wp72_renderer() {
    let _s = serial();
    let mut set: HashMap<String, Vec<u8>> = HashMap::from([
        ("solid_rect_false".to_owned(), fx::swfgen::solid_rect(false)),
        ("solid_rect_true".to_owned(), fx::swfgen::solid_rect(true)),
        ("shared_edge".to_owned(), fx::swfgen::shared_edge()),
        ("donut".to_owned(), fx::swfgen::donut()),
        ("gradient".to_owned(), fx::swfgen::gradient()),
        ("lossless_bitmap".to_owned(), fx::swfgen::lossless_bitmap()),
        ("nested_sprite".to_owned(), fx::swfgen::nested_sprite()),
        ("sprite_chain_8".to_owned(), fx::swfgen::sprite_chain(8)),
        ("sprite_chain_9".to_owned(), fx::swfgen::sprite_chain(9)),
        ("deep_sprites_9".to_owned(), fx::swfgen::deep_sprites(9)),
    ]);
    for (n, b, _) in hostile72::all() {
        if n.ends_with(".swf") {
            set.insert(n.to_owned(), b);
        }
    }
    let mut bad = Vec::new();
    for (name, size, want) in GOLDENS {
        let b = &set[*name];
        let got = show(swf::render_swf(b, *size));
        if got != *want {
            bad.push(format!("{name}@{size}: {got} != {want}"));
        }
        if *size == 256 {
            assert_eq!(
                show(swf::render_swf_frame(b, 1, *size)),
                got,
                "render_swf is frame 1"
            );
        }
    }
    assert!(bad.is_empty(), "{bad:#?}");
    assert_eq!(GOLDENS.len(), 120);
}

// ------------------------------------------------------------------ frames

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const NONE: [u8; 4] = [0, 0, 0, 0];

fn frames_of(b: &[u8]) -> Vec<Raster> {
    (1..=10)
        .map(|f| swf::render_swf_frame(b, f, 100).unwrap())
        .collect()
}

#[test]
fn frames_through_the_display_list() {
    let b = f76::ten_frames(::swf::Compression::Zlib);
    let fr = frames_of(&b);
    for (i, r) in fr.iter().enumerate() {
        let f = i as u32 + 1;
        assert_eq!((r.width, r.height), (100, 100));
        // depth 1 moves 5 px a frame
        assert_eq!(px(r, 5 * f + 5, 5), RED, "A at frame {f}");
        assert_eq!(px(r, 5 * f - 1, 5)[3], 0, "A left behind at frame {f}");
        // depth 2 removed at frame 6
        let b2 = if f < 6 { GREEN } else { NONE };
        assert_eq!(px(r, 5, 25), b2, "B at frame {f}");
        // depth 3 replaced at frame 8 (yellow keeps the blue square's matrix)
        let c = if f < 8 { BLUE } else { f76::YELLOW };
        assert_eq!(px(r, 25, 25), c, "C/D at frame {f}");
        // the 3-frame sprite placed at frame 2 shows its frames 1, 2, 3, 1, 2, ... from frame 2
        let s = match f {
            1 => NONE,
            _ => [RED, GREEN, BLUE][((f - 2) % 3) as usize],
        };
        assert_eq!(px(r, 45, 25), s, "sprite at frame {f}");
        // alpha colour transform 0.5 on white
        let w = px(r, 65, 25);
        assert!((120..=136).contains(&w[3]), "alpha {w:?} at frame {f}");
    }
    // render_swf is frame 1; frames outside 1..=N are refused
    assert_eq!(swf::render_swf(&b, 100).unwrap(), fr[0]);
    assert!(matches!(
        swf::render_swf_frame(&b, 0, 100),
        Err(RenderError::Malformed(_))
    ));
    assert!(matches!(
        swf::render_swf_frame(&b, 11, 100),
        Err(RenderError::Malformed(_))
    ));
    // the same movie uncompressed and as ZWS gives the same frames
    assert_eq!(frames_of(&f76::ten_frames(::swf::Compression::None)), fr);
    assert_eq!(frames_of(&f76::as_zws(&b)), fr);
}

#[test]
fn morph_ratios() {
    let b = f76::morph();
    let r0 = swf::render_swf_frame(&b, 1, 100).unwrap();
    let r1 = swf::render_swf_frame(&b, 2, 100).unwrap();
    let r2 = swf::render_swf_frame(&b, 3, 100).unwrap();
    // ratio 0: the red start square (0..50)
    assert_eq!(px(&r0, 25, 25), RED);
    assert_eq!(px(&r0, 75, 75)[3], 0);
    // ratio 32768: half way (25..75) and mid colour
    let m = px(&r1, 50, 50);
    assert!(close(m, [127, 0, 128, 255], 2), "mid {m:?}");
    assert_eq!(px(&r1, 10, 10)[3], 0);
    assert_eq!(px(&r1, 90, 90)[3], 0);
    // ratio 65535: the blue end square (50..100)
    assert_eq!(px(&r2, 75, 75), BLUE);
    assert_eq!(px(&r2, 25, 25)[3], 0);
}

#[test]
fn timelines() {
    let t = swf::timeline(&f76::ten_frames(::swf::Compression::Zlib)).unwrap();
    assert_eq!(
        t,
        swf::Timeline {
            frames: 10,
            frame_rate: 24.0,
            sample: (1..=10).collect()
        }
    );
    let t = swf::timeline(&f76::empty_frames(1000, 0.0)).unwrap();
    assert_eq!((t.frames, t.frame_rate, t.sample.len()), (1000, 12.0, 120));
    assert_eq!((t.sample[0], t.sample[119]), (1, 1000));
    assert!(t.sample.windows(2).all(|w| w[0] < w[1]));
    assert_eq!(swf::sample_frames(1000), t.sample);
    assert_eq!(
        swf::timeline(&f76::empty_frames(3, 100.0))
            .unwrap()
            .frame_rate,
        60.0
    );
    assert_eq!(
        swf::timeline(&f76::empty_frames(0, 24.0)).unwrap().frames,
        1
    );
    assert_eq!(
        swf::timeline(&f76::empty_frames(70_000, 24.0))
            .unwrap()
            .frames,
        65_535
    );
    // a ZWS twin has the same timeline
    let b = f76::empty_frames(200, 30.0);
    assert_eq!(
        swf::timeline(&f76::as_zws(&b)).unwrap(),
        swf::timeline(&b).unwrap()
    );
}

#[test]
fn zws_frame_1_equals_its_cws_twin() {
    for b in [
        fx::swfgen::solid_rect(false),
        fx::swfgen::gradient(),
        fx::swfgen::lossless_bitmap(),
        fx::swfgen::nested_sprite(),
    ] {
        for size in [64u32, 256, 512] {
            assert_eq!(
                swf::render_swf(&f76::as_zws(&b), size).unwrap(),
                swf::render_swf(&b, size).unwrap()
            );
        }
    }
}

/// A 120-frame file at the paint budget: every frame fails on its own with `Limit`, < 2 s.
#[test]
fn every_frame_has_its_own_paint_budget() {
    let _s = serial();
    let b = hostile::swf_overdraw_frames(120, 2000);
    let t = swf::timeline(&b).unwrap();
    assert_eq!(t.sample, (1..=120).collect::<Vec<_>>());
    for f in t.sample {
        for size in asset_render::FRAME_SIZES {
            let s = Instant::now();
            let r = swf::render_swf_frame(&b, f, size);
            let took = s.elapsed();
            assert_eq!(
                r,
                Err(RenderError::Limit(format!(
                    "SWF frame {f} paints over its pixel budget"
                ))),
                "frame {f}@{size}"
            );
            assert!(took < Duration::from_secs(2), "frame {f}@{size}: {took:?}");
        }
    }
    // with fewer layers the same frames render
    let b = hostile::swf_overdraw_frames(120, 8);
    assert!(swf::render_swf_frame(&b, 120, 512).is_ok());
}

// ------------------------------------------------------------------ TMX

fn fetch_png(png: Vec<u8>) -> impl Fn(&str) -> Result<Vec<u8>, String> {
    move |u: &str| {
        if u == "t.png" {
            Ok(png.clone())
        } else {
            Err(format!("not found: {u}"))
        }
    }
}

fn render(tmx: &[u8], png: Vec<u8>, side: u32) -> Raster {
    let f = fetch_png(png);
    tilemap::render_tmx(tmx, &f, side).unwrap()
}

#[test]
fn tmx_isometric() {
    // 3 x 2 cells of 64 x 32: the map rectangle is 160 x 80; diamond tiles, one colour a cell
    let gids: Vec<u32> = (1..=6).collect();
    let tmx = f76::tmx_map(
        r#"orientation="isometric" width="3" height="2" tilewidth="64" tileheight="32""#,
        (64, 32),
        6,
        "",
        &f76::csv_layer(3, 2, &gids, ""),
    );
    let r = render(&tmx, f76::tiles_png(6, 64, 32, true), 160);
    assert_eq!((r.width, r.height), (160, 80));
    for y in 0..2u32 {
        for x in 0..3u32 {
            let (x0, y0) = ((x + 1 - y) * 32, (x + y) * 16);
            assert_eq!(
                px(&r, x0 + 32, y0 + 16),
                f76::PALETTE[(y * 3 + x) as usize],
                "cell {x},{y}"
            );
        }
    }
    // the corners of the rectangle are outside every diamond
    assert_eq!(px(&r, 1, 1)[3], 0);
    assert_eq!(px(&r, 158, 78)[3], 0);
    // a tall tile (64 x 64: top red, bottom green) is anchored at the bottom of its cell
    let tmx = f76::tmx_map(
        r#"orientation="isometric" width="1" height="1" tilewidth="64" tileheight="32""#,
        (64, 64),
        1,
        "",
        &f76::csv_layer(1, 1, &[1], ""),
    );
    let r = render(&tmx, f76::tiles_png(2, 64, 32, false), 64);
    assert_eq!((r.width, r.height), (64, 32));
    assert_eq!(px(&r, 32, 16), f76::PALETTE[1], "the bottom half shows");
    // flips: a tile red on the left, blue on the right
    let png = fx::png(64, 32, |x, _| if x < 32 { RED } else { BLUE });
    for (gid, left) in [(1u32, RED), (1 | 0x8000_0000, BLUE)] {
        let tmx = f76::tmx_map(
            r#"orientation="isometric" width="1" height="1" tilewidth="64" tileheight="32""#,
            (64, 32),
            1,
            "",
            &f76::csv_layer(1, 1, &[gid], ""),
        );
        let r = render(&tmx, png.clone(), 64);
        assert_eq!(px(&r, 10, 16), left, "gid {gid:#x}");
    }
}

/// The cell box of an `w` x `h` staggered or hexagonal map, written from Tiled's
/// HexagonalRenderer (`RenderParams`, `tileToScreenCoords`) for this test.
fn hex_box(axis_x: bool, even: bool, side: i64, tw: i64, th: i64, x: i64, y: i64) -> (i64, i64) {
    let (sx, sy) = if axis_x { (side, 0) } else { (0, side) };
    let (ox, oy) = ((tw - sx) / 2, (th - sy) / 2);
    let (cw, rh) = (ox + sx, oy + sy);
    let stag = |i: i64| (i % 2 != 0) != even;
    if axis_x {
        (x * cw, y * (rh + oy + sy) + if stag(x) { rh } else { 0 })
    } else {
        (x * (cw + ox + sx) + if stag(y) { cw } else { 0 }, y * rh)
    }
}

#[test]
fn tmx_staggered_and_hexagonal() {
    let gids: Vec<u32> = (1..=9).collect();
    for axis in ["x", "y"] {
        for idx in ["odd", "even"] {
            let tmx = f76::tmx_map(
                &format!(
                    r#"orientation="staggered" staggeraxis="{axis}" staggerindex="{idx}" width="3" height="3" tilewidth="64" tileheight="32""#
                ),
                (64, 32),
                9,
                "",
                &f76::csv_layer(3, 3, &gids, ""),
            );
            let want = if axis == "y" { (224, 64) } else { (128, 112) };
            let side = want.0.max(want.1);
            let r = render(&tmx, f76::tiles_png(9, 64, 32, true), side);
            assert_eq!((r.width, r.height), want, "{axis} {idx}");
            let boxes: Vec<(i64, i64)> = (0..9)
                .map(|i| hex_box(axis == "x", idx == "even", 0, 64, 32, i % 3, i / 3))
                .collect();
            let (mx, my) = (
                boxes.iter().map(|b| b.0).min().unwrap(),
                boxes.iter().map(|b| b.1).min().unwrap(),
            );
            for (i, b) in boxes.iter().enumerate() {
                let (cx, cy) = ((b.0 - mx + 32) as u32, (b.1 - my + 16) as u32);
                assert_eq!(px(&r, cx, cy), f76::PALETTE[i], "{axis} {idx} cell {i}");
            }
        }
    }
    // hexagonal, axis y, side 16, 32 x 32 tiles (solid): 112 x 80
    let tmx = f76::tmx_map(
        r#"orientation="hexagonal" staggeraxis="y" staggerindex="odd" hexsidelength="16" width="3" height="3" tilewidth="32" tileheight="32""#,
        (32, 32),
        9,
        "",
        &f76::csv_layer(3, 3, &gids, ""),
    );
    let r = render(&tmx, f76::tiles_png(9, 32, 32, false), 112);
    assert_eq!((r.width, r.height), (112, 80));
    for i in 0..9i64 {
        let b = hex_box(false, false, 16, 32, 32, i % 3, i / 3);
        assert_eq!(
            px(&r, (b.0 + 16) as u32, (b.1 + 16) as u32),
            f76::PALETTE[i as usize],
            "hex cell {i}"
        );
    }
}

#[test]
fn tmx_render_orders() {
    // 2 x 2 cells of 16; 32 x 32 tiles overlap their right and upper neighbours, so the pixel
    // (20, 8) shows whichever of the four is drawn last
    for (order, want) in [
        ("right-down", 3usize),
        ("right-up", 1),
        ("left-down", 2),
        ("left-up", 0),
    ] {
        let tmx = f76::tmx_map(
            &format!(
                r#"orientation="orthogonal" renderorder="{order}" width="2" height="2" tilewidth="16" tileheight="16""#
            ),
            (32, 32),
            4,
            "",
            &f76::csv_layer(2, 2, &[1, 2, 3, 4], ""),
        );
        let r = render(&tmx, f76::tiles_png(4, 32, 32, false), 32);
        assert_eq!(px(&r, 20, 8), f76::PALETTE[want], "{order}");
    }
}

#[test]
fn tmx_offsets() {
    let one = |extra: &str, layer_attrs: &str, wrap: (&str, &str)| {
        let mut g = vec![0u32; 16];
        g[5] = 1; // cell (1, 1)
        let layer = format!(
            "{}{}{}",
            wrap.0,
            f76::csv_layer(4, 4, &g, layer_attrs),
            wrap.1
        );
        let tmx = f76::tmx_map(
            r#"orientation="orthogonal" width="4" height="4" tilewidth="8" tileheight="8""#,
            (8, 8),
            1,
            extra,
            &layer,
        );
        render(&tmx, f76::tiles_png(1, 8, 8, false), 32)
    };
    let r = one("", "", ("", ""));
    assert_eq!(px(&r, 12, 12), RED);
    // tileoffset (+8, -4): 16..24 x 4..12
    let r = one(r#"<tileoffset x="8" y="-4"/>"#, "", ("", ""));
    assert_eq!(px(&r, 20, 8), RED);
    assert_eq!(px(&r, 12, 13)[3], 0);
    // a layer offset (4, 0) inside a group offset (4, 8): 16..24 x 16..24
    let r = one(
        "",
        r#"offsetx="4""#,
        (r#"<group offsetx="4" offsety="8">"#, "</group>"),
    );
    assert_eq!(px(&r, 20, 20), RED);
    assert_eq!(px(&r, 12, 12)[3], 0);
}

#[test]
fn tmx_infinite_isometric_with_negative_chunks() {
    let tmx = f76::tmx_map(
        r#"orientation="isometric" width="4" height="4" tilewidth="64" tileheight="32" infinite="1""#,
        (64, 32),
        9,
        "",
        r#"<layer name="l" width="4" height="4"><data encoding="csv"><chunk x="-2" y="-2" width="2" height="2">1,2,3,4</chunk><chunk x="0" y="0" width="2" height="2">5,6,7,8</chunk></data></layer>"#,
    );
    let r = render(&tmx, f76::tiles_png(9, 64, 32, true), 128);
    assert_eq!((r.width, r.height), (128, 128));
    // box of (x, y): ((x - y + 3) 32, (x + y) 16), the rectangle starting at (64, -64)
    let cells = [
        (-2, -2),
        (-1, -2),
        (-2, -1),
        (-1, -1),
        (0, 0),
        (1, 0),
        (0, 1),
        (1, 1),
    ];
    for (i, (x, y)) in cells.iter().enumerate() {
        let (bx, by) = ((x - y + 3) * 32 - 64, (x + y) * 16 + 64);
        assert_eq!(
            px(&r, (bx + 32) as u32, (by + 16) as u32),
            f76::PALETTE[i],
            "cell {x},{y}"
        );
    }
}

/// The in-place walk of one chunk draws in the same order as the sorted walk of several
/// chunks: the same 4 x 4 cells (at an odd offset, tall overlapping tiles) as one chunk and as
/// two give the same pixels, in every orientation, stagger and render order.
#[test]
fn tmx_in_place_order_equals_sorted_order() {
    let gids: Vec<String> = (0..16).map(|i| (i % 9 + 1).to_string()).collect();
    let one = format!(
        r#"<chunk x="1" y="1" width="4" height="4">{}</chunk>"#,
        gids.join(",")
    );
    let two = format!(
        r#"<chunk x="1" y="1" width="4" height="2">{}</chunk><chunk x="1" y="3" width="4" height="2">{}</chunk>"#,
        gids[..8].join(","),
        gids[8..].join(",")
    );
    let mut configs: Vec<String> = ["right-down", "right-up", "left-down", "left-up"]
        .iter()
        .map(|o| format!(r#"orientation="orthogonal" renderorder="{o}""#))
        .collect();
    configs.push(r#"orientation="isometric""#.into());
    for o in ["staggered", "hexagonal"] {
        for a in ["x", "y"] {
            for i in ["odd", "even"] {
                configs.push(format!(
                    r#"orientation="{o}" staggeraxis="{a}" staggerindex="{i}" hexsidelength="8""#
                ));
            }
        }
    }
    let png = f76::tiles_png(9, 32, 32, false);
    for cfg in configs {
        let map = |chunks: &str| {
            f76::tmx_map(
                &format!(
                    r#"{cfg} width="8" height="8" tilewidth="32" tileheight="16" infinite="1""#
                ),
                (32, 32),
                9,
                "",
                &format!(
                    r#"<layer name="l" width="8" height="8"><data encoding="csv">{chunks}</data></layer>"#
                ),
            )
        };
        let a = render(&map(&one), png.clone(), 256);
        let b = render(&map(&two), png.clone(), 256);
        assert_eq!(a, b, "{cfg}");
    }
}

// ------------------------------------------------------------------ binary DXF

#[test]
fn binary_dxf_draws_like_ascii() {
    let ascii = f76::dxf_drawing_1071();
    for size in [128u32, 256, 1024] {
        let a = drawing::render_dxf(&ascii, size).unwrap();
        for width in [1u8, 2] {
            let b = drawing::render_dxf(&f76::dxf_to_binary(&ascii, width), size).unwrap();
            assert_eq!(a, b, "R{width}@{size}");
        }
    }
    // the WP-72 drawing itself, unchanged by the extra pair
    assert_eq!(
        drawing::render_dxf(&fx::dxf_drawing(), 256).unwrap(),
        drawing::render_dxf(&ascii, 256).unwrap()
    );
}

// ------------------------------------------------------------------ the hostile set

fn render_any(name: &str, b: &[u8], size: u32) -> Vec<Result<(), RenderError>> {
    let none = |_: &str| Err::<Vec<u8>, String>("not found".into());
    let ok = |r: Result<Raster, RenderError>| r.map(|_| ());
    match name.rsplit('.').next().unwrap() {
        "swf" => {
            let mut v = vec![ok(swf::render_swf(b, size))];
            if let Ok(t) = swf::timeline(b) {
                v.push(ok(swf::render_swf_frame(
                    b,
                    *t.sample.last().unwrap(),
                    size,
                )));
            }
            v
        }
        "tmx" => vec![ok(tilemap::render_tmx(b, &none, size))],
        "dxf" => vec![ok(drawing::render_dxf(b, size))],
        e => unreachable!("{e}"),
    }
}

/// Every WP-76A2 hostile file (plus 128 MiB of ZWS zeros, over the cap since WP-77A) through
/// its renderer at a frame
/// size and the largest view size (SWF: frame 1 and the last sampled frame): no escaped panic,
/// < 2 s each render, peak RSS < 512 MB.
#[test]
fn hostile_set_through_the_renderers() {
    let _s = serial();
    let mut set = hostile::all();
    set.push((
        "zws_zeros_128mib.swf",
        hostile::zws_zeros(128 * 1024 * 1024),
        false,
    ));
    let mut slow = Vec::new();
    for (name, bytes, _) in set {
        let bytes = std::sync::Arc::new(bytes);
        for size in [512u32, 2048] {
            let b = bytes.clone();
            let (took, n) = std::thread::Builder::new()
                .stack_size(16 * 1024 * 1024)
                .spawn(move || {
                    let t = Instant::now();
                    let r = render_any(name, &b, size);
                    (t.elapsed(), r.len())
                })
                .unwrap()
                .join()
                .unwrap_or_else(|_| panic!("{name}@{size}: a renderer panicked outward"));
            if took >= Duration::from_secs(2) * n as u32 {
                slow.push(format!("{name}@{size}: {took:?} for {n}"));
            }
        }
    }
    assert!(slow.is_empty(), "over 2 s: {slow:?}");
    if let Some(kb) = peak_rss_kb() {
        eprintln!("hostile set (renderers): peak RSS {kb} kB");
        assert!(kb < 512 * 1024, "peak RSS {kb} kB");
    }
}
