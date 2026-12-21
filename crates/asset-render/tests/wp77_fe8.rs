//! WP-77A (FE-8 H1, H2, H3, L6, M1): renderer budgets. Every input is generated
//! (`pathological/wp77_fe8.rs` and the WP-72 / WP-76 writers).

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use asset_render::model::ModelOptions;
use asset_render::swf::DecodedSwf;
use asset_render::{fbx, mesh, model, swf, Raster, RenderError};

/// The largest single allocation while [`TRACK`] is on (FE-8 L6: a reservation costs no RSS on
/// Linux until touched, so VmHWM cannot see it).
struct Track;

static TRACK: AtomicBool = AtomicBool::new(false);
static LARGEST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Track {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            LARGEST.fetch_max(l.size(), Ordering::Relaxed);
        }
        unsafe { System.alloc(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, new: usize) -> *mut u8 {
        if TRACK.load(Ordering::Relaxed) {
            LARGEST.fetch_max(new, Ordering::Relaxed);
        }
        unsafe { System.realloc(p, l, new) }
    }
}

#[global_allocator]
static GLOBAL: Track = Track;

/// The tests of this file run one at a time: they read the process's peak RSS and the
/// allocation tracker.
fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

fn on_big_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(16 * 1024 * 1024)
        .spawn(f)
        .unwrap()
        .join()
        .expect("no panic escapes")
}

mod common;

#[path = "../../asset-analyze/examples/pathological/wp76_fbx_blend.rs"]
mod wp76_fbx_blend;
use wp76_fbx_blend as w;

#[path = "../../asset-analyze/examples/pathological/wp77_fe8.rs"]
mod wp77_fe8;

#[path = "../../asset-analyze/tests/fixtures/wp72/mod.rs"]
mod fx72;

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/swfraw.rs"]
mod swfraw;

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

fn show(r: &Result<Raster, RenderError>) -> String {
    match r {
        Ok(r) => format!("Ok({}x{}, {:#018x})", r.width, r.height, fnv(r)),
        Err(e) => format!("Err({e:?})"),
    }
}

fn opts(size: u32) -> ModelOptions {
    ModelOptions {
        size,
        ..ModelOptions::default()
    }
}

/// A deterministic noise PNG (`w` x `h`, RGBA).
fn noise_png(w: u32, h: u32, seed: u32) -> Vec<u8> {
    common::png_rgba(w, h, |x, y| {
        let mut v = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca6b) ^ seed;
        v ^= v >> 15;
        v = v.wrapping_mul(0x2c1b_3c6d);
        v ^= v >> 12;
        [v as u8, (v >> 8) as u8, (v >> 16) as u8, 255]
    })
}

/// A 1M-triangle grid (binary 7500, zlib, per-corner normals and UVs), as `measure_large_fbx`.
fn grid_1m() -> Vec<u8> {
    use w::scene::{geo, single, Layer};
    let n = 708usize;
    let mut v = Vec::with_capacity(n * n * 3);
    for j in 0..n {
        for i in 0..n {
            let (x, z) = (i as f64 / n as f64, j as f64 / n as f64);
            v.extend([x, (x * 9.0).sin() * (z * 7.0).cos() * 0.05, z]);
        }
    }
    let mut poly = Vec::new();
    for j in 0..n - 1 {
        for i in 0..n - 1 {
            let a = (j * n + i) as i32;
            poly.extend([a, a + 1, a + n as i32 + 1, -(a + n as i32) - 1]);
        }
    }
    let corners = poly.len();
    let mut g = geo(2000, v, poly);
    g.normals = Some(Layer {
        mapping: "ByPolygonVertex",
        reference: "Direct",
        data: [0.0, 1.0, 0.0].repeat(corners),
        index: None,
    });
    g.uvs = Some(Layer {
        mapping: "ByPolygonVertex",
        reference: "IndexToDirect",
        data: vec![0.0, 0.0, 1.0, 1.0],
        index: Some((0..corners as i32).map(|k| k & 1).collect()),
    });
    single(g).binary(7500, true)
}

/// `k` concentric boxes (FBX draws both faces: depth complexity 2k).
fn nested_boxes(k: usize) -> Vec<u8> {
    use w::scene::{box_geo, model, Scene};
    let mut sc = Scene::default();
    for i in 0..k {
        let s = 1.0 + i as f64 * 0.05;
        let (gid, mid) = (2000 + i as i64, 1000 + i as i64);
        sc.geos.push(box_geo(gid, s, s, s));
        sc.models.push(model(mid, "Mesh"));
        sc.conns.push(("OO", mid, 0, None));
        sc.conns.push(("OO", gid, mid, None));
    }
    sc.binary(7400, true)
}

/// Every normal model of the identity check: `(name, render at size)`.
type Job = Box<dyn Fn(u32) -> Result<Raster, RenderError>>;

fn normal_jobs() -> Vec<(String, Job)> {
    let mut jobs: Vec<(String, Job)> = Vec::new();
    let tex = noise_png(16, 16, 7);
    let fetch_tex = tex.clone();
    for (name, bytes) in w::fixtures::all(noise_png(8, 8, 3)) {
        let t = fetch_tex.clone();
        jobs.push((
            format!("fbx/{name}"),
            Box::new(move |s| {
                let f = |_: &str| Ok(t.clone());
                fbx::render_fbx(&bytes, &f, &opts(s))
            }),
        ));
    }
    let grid = grid_1m();
    jobs.push((
        "fbx/grid_1m".into(),
        Box::new(move |s| fbx::render_fbx(&grid, &|_| Err("no".into()), &opts(s))),
    ));
    for k in [4usize, 20] {
        let b = nested_boxes(k);
        jobs.push((
            format!("fbx/nested_boxes_{k}"),
            Box::new(move |s| fbx::render_fbx(&b, &|_| Err("no".into()), &opts(s))),
        ));
    }
    // Embedded content is at most 16 MiB (a 1024 x 1024 noise PNG is ~4 MB); larger through fetch.
    let b = w::fixtures::textured_quad(Some(noise_png(1024, 1024, 1))).binary(7400, false);
    jobs.push((
        "fbx/embedded_1024".into(),
        Box::new(move |s| fbx::render_fbx(&b, &|_| Err("no".into()), &opts(s))),
    ));
    for side in [2048u32, 4096] {
        let b = w::fixtures::textured_quad(None).binary(7400, false);
        let t = noise_png(side, side, side);
        jobs.push((
            format!("fbx/fetched_{side}"),
            Box::new(move |s| fbx::render_fbx(&b, &|_| Ok(t.clone()), &opts(s))),
        ));
    }
    // glTF / GLB
    let cube = common::unit_cube();
    let bin = common::bin_of(&cube);
    let glb = common::glb(
        &common::gltf_json(
            &cube,
            bin.len(),
            &common::GltfOpts {
                buffer_uri: None,
                ..Default::default()
            },
        ),
        &bin,
    );
    jobs.push((
        "gltf/cube_glb".into(),
        Box::new(move |s| model::render_gltf(&glb, &common::no_fetch, &opts(s))),
    ));
    let json = common::gltf_data_uri(
        &cube,
        &common::GltfOpts {
            image_uri: Some("tex.png"),
            ..Default::default()
        },
    );
    let t = noise_png(512, 512, 11);
    jobs.push((
        "gltf/cube_textured".into(),
        Box::new(move |s| {
            let f = |u: &str| {
                if u == "tex.png" {
                    Ok(t.clone())
                } else {
                    Err("no".into())
                }
            };
            model::render_gltf(json.as_bytes(), &f, &opts(s))
        }),
    ));
    // OBJ with an MTL texture
    let obj = "mtllib m.mtl\nv -1 -1 0\nv 1 -1 0\nv 1 1 0\nv -1 1 0\nvt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nvn 0 0 1\nusemtl a\nf 1/1/1 2/2/1 3/3/1 4/4/1\n";
    let t = noise_png(256, 256, 5);
    jobs.push((
        "obj/quad_textured".into(),
        Box::new(move |s| {
            let f = |u: &str| match u {
                "m.mtl" => Ok(b"newmtl a\nKd 1 1 1\nmap_Kd tex.png\n".to_vec()),
                "tex.png" => Ok(t.clone()),
                _ => Err("no".into()),
            };
            model::render_obj(obj.as_bytes(), &f, &opts(s))
        }),
    ));
    // STL and 3DS
    let stl = fx72::stl_binary(&fx72::cube_tris(), "c", 0);
    jobs.push((
        "stl/cube".into(),
        Box::new(move |s| mesh::render_stl(&stl, &opts(s))),
    ));
    let tds = fx72::tds_cube(Some("TEX.PNG"), [200, 30, 30], true);
    let t = noise_png(64, 64, 9);
    jobs.push((
        "3ds/cube_textured".into(),
        Box::new(move |s| {
            let mut m = HashMap::new();
            m.insert("TEX.PNG".to_string(), t.clone());
            let f = fx72::fetch_map(m);
            mesh::render_3ds(&tds, &f, &opts(s))
        }),
    ));
    jobs
}

/// Measurement (not a gate; float results may differ across C libraries): FNV-1a of every
/// normal model at 64, 256, 512 and 2048 px. Run before and after a renderer change and diff.
#[test]
#[ignore = "measurement; run with --ignored --nocapture"]
fn normal_render_hashes() {
    let _s = serial();
    for (name, job) in normal_jobs() {
        for size in [64u32, 256, 512, 2048] {
            println!("HASH {name} {size} {}", show(&job(size)));
        }
    }
}

#[cfg(windows)]
fn vm_hwm_kb() -> Option<u64> {
    use windows_sys::Win32::System::{
        ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS},
        Threading::GetCurrentProcess,
    };
    let size = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..Default::default()
    };
    // SAFETY: the current-process pseudo-handle is valid for this call and
    // the output buffer has exactly the supplied size.
    let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut counters, size) };
    (ok != 0).then_some((counters.PeakWorkingSetSize as u64).div_ceil(1024))
}

#[cfg(windows)]
fn cpu_time() -> Duration {
    use windows_sys::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetCurrentProcess, GetProcessTimes},
    };
    let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
    // SAFETY: all four output pointers refer to distinct, live FILETIME values.
    let ok = unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exited,
            &mut kernel,
            &mut user,
        )
    };
    assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
    let ticks = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(kernel) + ticks(user)) * 100)
}

#[cfg(not(windows))]
fn vm_hwm_kb() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let l = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    l.split_whitespace().nth(1)?.parse().ok()
}

/// Resets VmHWM to the current RSS (Linux >= 4.0), so a peak can be read per render.
#[cfg(target_os = "linux")]
fn reset_hwm() -> bool {
    std::fs::write("/proc/self/clear_refs", "5").is_ok()
}

/// CPU time of this process (user + system), from `/proc/self/stat` (clock ticks of 10 ms).
/// The renderers are single-threaded, so on an idle machine this is the wall time; on a shared
/// one it is the part of the wall time that is the render's own.
#[cfg(not(windows))]
fn cpu_time() -> Duration {
    let s = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let rest = s.rsplit_once(')').map(|x| x.1).unwrap_or("");
    let f: Vec<u64> = rest
        .split_whitespace()
        .skip(11)
        .take(2)
        .filter_map(|x| x.parse().ok())
        .collect();
    Duration::from_millis(f.iter().sum::<u64>() * 10)
}

/// The §19.25.4 time bar on a shared machine: under 2 s of wall time, or (when other work on
/// the machine stretched the wall time) under 2 s of the render's own CPU time.
fn within_2s(wall: Duration, cpu: Duration) -> bool {
    wall < Duration::from_secs(2) || cpu < Duration::from_secs(2)
}

/// Render one recipe file as the catalog would: a reference resolves to the file of its final
/// component in `dir` (the §19.26.2 final-component rule; the set is one folder). The outcome
/// as `ok: ...`, `limit: ...`, `malformed: ...` or `other: ...`.
fn render_recipe(name: &str, bytes: &[u8], size: u32, dir: std::path::PathBuf) -> String {
    let fetch = move |u: &str| {
        let last = u.rsplit(['/', '\\']).next().unwrap_or("");
        if last.is_empty() || last == "." || last == ".." {
            return Err("not found".to_string());
        }
        std::fs::read(dir.join(last)).map_err(|e| e.to_string())
    };
    let o = opts(size);
    let wh = |r: Raster| format!("{}x{}", r.width, r.height);
    let r: Result<String, RenderError> = match name.rsplit('.').next().unwrap() {
        "fbx" => fbx::render_fbx_report(bytes, &fetch, &o).map(|(r, rep)| {
            format!(
                "{} drawn {} transforms {} textures reused/reduced/refused {}/{}/{}",
                wh(r),
                rep.models_drawn,
                rep.transforms,
                rep.textures_reused,
                rep.textures_reduced,
                rep.textures_refused
            )
        }),
        "obj" => model::render_obj(bytes, &fetch, &o).map(wh),
        "stl" => mesh::render_stl(bytes, &o).map(wh),
        "tmx" => asset_render::tilemap::render_tmx(bytes, &fetch, size).map(wh),
        "png" => asset_render::image2d::thumb_image(bytes, "png", size, 64 * 1024 * 1024).map(wh),
        // decoded once, as WP-77C's frame cache will (one decode is the bar)
        "swf" => DecodedSwf::decode(bytes)
            .and_then(|d| d.render_frame(d.timeline().frames, size))
            .map(wh),
        e => unreachable!("{e}"),
    };
    match r {
        Ok(s) => format!("ok: {s}"),
        Err(RenderError::Limit(m)) => format!("limit: {m}"),
        Err(RenderError::Malformed(m)) => format!("malformed: {m}"),
        Err(e) => format!("other: {e:?}"),
    }
}

/// What a recipe must end as at `size` (a prefix of [`render_recipe`]'s outcome).
fn want(name: &str, size: u32) -> &'static str {
    match name {
        // QA-10 D-1
        "wp77_qa10_overdraw_200k.fbx" | "wp77_qa10_overdraw_200k.stl" => "limit: fill budget",
        "wp77_qa10_overdraw_3m9.fbx" | "wp77_qa10_worst.fbx" => {
            "limit: FBX exceeds the triangle limit"
        }
        // QA-10 D-3: drawn at 256 (~19M of the 48M draw budget), refused from the estimate above
        "wp77_qa10_tmx_tall_tiles.tmx" if size > 256 => "limit: TMX draw budget (estimate)",
        // QA-10 D-5: 65,535 frames are counted; the last frame needs 262,140 top-level tags,
        // past the 200,000 a frame request may walk
        "wp77_qa10_swf_65535_frames.swf" | "wp77_swf_scan_128m.swf" => "limit: SWF tag count",
        // 1,000 copies of one large triangle on top of each other: the fill budget
        "wp77_shared_geometry_1000x6m.fbx" => "limit: fill budget",
        "wp77_fill_100k.fbx" | "wp77_fill_near_100k.fbx" => "limit: fill budget",
        "wp77_obj_fill_100k.obj" | "wp77_stl_fill_100k.stl" => "limit: fill budget",
        "wp77_fill_4m.fbx" => "limit: FBX exceeds the triangle limit",
        "wp77_zlib_reserve.fbx" => "malformed: FBX malformed:array",
        "wp77_zws_literal_110m.swf" => "limit: SWF limit:uncompressed",
        _ => "ok: ",
    }
}

/// Child of [`fe8_recipes_meet_the_bar`]: renders `FE8_FILE` (named `FE8_NAME`) at `FE8_SIZE`
/// px in a process of its own, so VmHWM is this render's peak, and prints
/// `FE8CHILD <µs> <VmHWM kB> <outcome>`.
#[test]
#[ignore = "run by fe8_recipes_meet_the_bar in a child process"]
fn fe8_child() {
    let (Ok(path), Ok(name), Ok(size)) = (
        std::env::var("FE8_FILE"),
        std::env::var("FE8_NAME"),
        std::env::var("FE8_SIZE"),
    ) else {
        return;
    };
    let size: u32 = size.parse().unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let dir = std::path::Path::new(&path).parent().unwrap().to_path_buf();
    // Windows reports the lifetime peak of this fresh child, including startup.
    #[cfg(target_os = "linux")]
    reset_hwm();
    let (t, c) = (Instant::now(), cpu_time());
    let out = on_big_stack(move || render_recipe(&name, &bytes, size, dir));
    let (us, cpu) = (t.elapsed().as_micros(), (cpu_time() - c).as_micros());
    println!("\nFE8CHILD {us} {cpu} {} {out}", vm_hwm_kb().unwrap_or(0));
}

/// Every FE-8 recipe at 256 and 2048 px, each render in a
/// process of its own (§19.25.4 bar): < 2 s, no escaped panic, peak RSS < 512 MB, and the
/// expected outcome.
#[test]
fn fe8_recipes_meet_the_bar() {
    let _s = serial();
    let dir = tempfile::tempdir().unwrap();
    let mut files = Vec::new();
    for (name, gen, _) in wp77_fe8::recipes() {
        let p = dir.path().join(name);
        std::fs::write(&p, gen()).unwrap();
        files.push((name, p));
    }
    let exe = std::env::current_exe().unwrap();
    let mut log = Vec::new();
    let mut bad = Vec::new();
    for (name, path) in &files {
        for size in [256u32, 2048] {
            let out = std::process::Command::new(&exe)
                .args(["fe8_child", "--exact", "--ignored", "--nocapture"])
                .args(["--test-threads", "1"])
                .env("FE8_FILE", path)
                .env("FE8_NAME", name)
                .env("FE8_SIZE", size.to_string())
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout);
            let Some(line) = text.lines().find_map(|l| l.strip_prefix("FE8CHILD ")) else {
                bad.push(format!(
                    "{name}@{size}: child died ({:?}): {}",
                    out.status,
                    String::from_utf8_lossy(&out.stderr)
                ));
                continue;
            };
            let mut it = line.splitn(4, ' ');
            let us: u64 = it.next().unwrap().parse().unwrap();
            let cpu_us: u64 = it.next().unwrap().parse().unwrap();
            let kb: u64 = it.next().unwrap().parse().unwrap();
            let outcome = it.next().unwrap_or("");
            let (took, cpu) = (Duration::from_micros(us), Duration::from_micros(cpu_us));
            log.push(format!(
                "{name}@{size}: {took:?} (cpu {cpu:?}) peak {kb} kB {outcome}"
            ));
            if !within_2s(took, cpu) {
                bad.push(format!("{name}@{size}: {took:?} (cpu {cpu:?})"));
            }
            if kb == 0 || kb >= 512 * 1024 {
                bad.push(format!("{name}@{size}: peak RSS {kb} kB"));
            }
            let w = want(name, size);
            if !outcome.starts_with(w) || outcome.contains("panicked") {
                bad.push(format!("{name}@{size}: want {w}, got {outcome}"));
            }
        }
    }
    println!("{}", log.join("\n"));
    assert!(bad.is_empty(), "{bad:#?}");
}

/// H1: a geometry shared by 1,000 models transforms only the 3 vertices its polygon uses, per
/// model (it transformed all 2.2M for each: 20-88 s).
#[test]
fn shared_geometry_transforms_used_vertices_only() {
    let _s = serial();
    let b = wp77_fe8::fbx_shared_geometry_spread(1000, 6_600_000);
    let t = Instant::now();
    let (r, rep) = fbx::render_fbx_report(&b, &|_| Err("no".into()), &opts(256)).unwrap();
    assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
    assert_eq!(
        (rep.models_drawn, rep.triangles, rep.transforms),
        (1000, 1000, 3000)
    );
    assert!(r.coverage() > 0.05);
}

/// H2: the fill budget is shared by every model format and both views of a render.
#[test]
fn fill_budget_stops_every_format() {
    let _s = serial();
    let none = |_: &str| Err::<Vec<u8>, String>("no".into());
    let fbx = fbx::render_fbx(&wp77_fe8::fbx_fill(100_000), &none, &opts(512));
    let obj = model::render_obj(&wp77_fe8::obj_fill(100_000), &none, &opts(512));
    let stl = mesh::render_stl(&wp77_fe8::stl_fill(100_000), &opts(512));
    for r in [fbx, obj, stl] {
        assert_eq!(r, Err(RenderError::Limit("fill budget".into())));
    }
    // the same triangle 10 times is well within it
    let fbx = fbx::render_fbx(&wp77_fe8::fbx_fill(10), &none, &opts(512));
    let obj = model::render_obj(&wp77_fe8::obj_fill(10), &none, &opts(512));
    let stl = mesh::render_stl(&wp77_fe8::stl_fill(10), &opts(512));
    assert!(
        fbx.is_ok() && obj.is_ok() && stl.is_ok(),
        "{} {} {}",
        show(&fbx),
        show(&obj),
        show(&stl)
    );
}

/// Normal models stay within every budget (no `Limit`), at thumbnail and view sizes: the FBX
/// fixtures, a 1M-triangle grid, 4 nested double-sided boxes, glTF, OBJ, STL and 3DS.
#[test]
fn normal_models_are_not_limited() {
    let _s = serial();
    for (name, job) in normal_jobs() {
        for size in [64u32, 512] {
            let r = job(size);
            assert!(r.is_ok(), "{name}@{size}: {r:?}");
        }
        if name != "fbx/nested_boxes_20" {
            let r = job(2048);
            assert!(r.is_ok(), "{name}@2048: {r:?}");
        }
    }
}

/// H3: textures up to 2048 x 2048 are never reduced; larger ones keep at most 16 texels per
/// output sample; equal contents are decoded once; past the budget a texture is left out.
#[test]
fn texture_budget() {
    let _s = serial();
    let quad = w::fixtures::textured_quad(None).binary(7400, false);
    let draw = |png: &[u8], size: u32| {
        let png = png.to_vec();
        fbx::render_fbx_report(&quad, &move |_| Ok(png.clone()), &opts(size)).unwrap()
    };
    let p2048 = noise_png(2048, 2048, 1);
    for size in [64u32, 256, 512] {
        let (_, rep) = draw(&p2048, size);
        assert_eq!(rep.textures_reduced, 0, "{size}");
    }
    let p4096 = noise_png(4096, 4096, 2);
    // 256 px, 2x supersampled: 512^2 samples x 16 = 4 Mpx, so 4096^2 is halved
    assert_eq!(draw(&p4096, 256).1.textures_reduced, 1);
    assert_eq!(draw(&p4096, 512).1.textures_reduced, 0);
    // the same 4000 x 4000 content 16 times: one decode
    let (_, rep) = fbx::render_fbx_report(
        &wp77_fe8::fbx_textures(16, 4000, false),
        &|_| Err("no".into()),
        &opts(512),
    )
    .unwrap();
    assert_eq!((rep.embedded, rep.textures_reused), (16, 15));
    // 16 distinct: the budget keeps the first ones, reduces, then leaves the rest out
    let (_, rep) = fbx::render_fbx_report(
        &wp77_fe8::fbx_textures(16, 4000, true),
        &|_| Err("no".into()),
        &opts(512),
    )
    .unwrap();
    assert!(rep.textures_refused > 0 && rep.embedded < 16, "{rep:?}");
}

/// L6: a zlib array claiming 20M elements with a garbage payload reserves no more than its first
/// block before the stream fails.
#[test]
fn zlib_array_reserves_little_before_the_stream_is_valid() {
    let _s = serial();
    let b = wp77_fe8::fbx_zlib_reserve();
    LARGEST.store(0, Ordering::SeqCst);
    TRACK.store(true, Ordering::SeqCst);
    let r = fbx::render_fbx(&b, &|_| Err("no".into()), &opts(256));
    TRACK.store(false, Ordering::SeqCst);
    assert!(matches!(r, Err(RenderError::Malformed(_))), "{r:?}");
    let largest = LARGEST.load(Ordering::SeqCst);
    assert!(largest < 4 << 20, "largest allocation {largest} bytes");
}

/// M1 measurement (not a gate: on the shared 2-core VM it sits at the bar, see the report of
/// WP-77A): a literal-heavy ZWS at the cap, one decode, wall and CPU time.
#[test]
#[ignore = "measurement; run with --ignored --nocapture"]
fn measure_zws_at_the_cap() {
    let _s = serial();
    let cap = swfraw::ZWS_MAX_UNCOMPRESSED;
    let b = wp77_fe8::zws_literal(wp77_fe8::zws_payload_for(cap), None);
    for _ in 0..3 {
        let (t, c) = (Instant::now(), cpu_time());
        let d = DecodedSwf::decode(&b).unwrap();
        let (took, cpu) = (t.elapsed(), cpu_time() - c);
        println!(
            "ZWS literal at the cap ({} bytes, {} decoded): {took:?} (cpu {cpu:?})",
            b.len(),
            d.heap_bytes()
        );
    }
}

/// M1: past the ZWS cap a file is refused from its header; one [`DecodedSwf`] serves the
/// timeline and every frame with the pixels and errors of the one-shot calls.
#[test]
fn zws_cap_and_decoded_swf() {
    let _s = serial();
    let cap = swfraw::ZWS_MAX_UNCOMPRESSED;
    assert_eq!(cap, 32 * 1024 * 1024);
    // a literal-heavy body of 4 MiB decodes, the same through both paths
    let b = wp77_fe8::zws_literal(wp77_fe8::zws_payload_for(4 << 20), None);
    let d = DecodedSwf::decode(&b).unwrap();
    assert_eq!(d.timeline(), swf::timeline(&b).unwrap());
    assert_eq!(d.timeline().frames, 2);
    assert_eq!(d.render_frame(2, 256), swf::render_swf_frame(&b, 2, 256));
    // one byte past the cap: refused from the header, before any stream byte
    let over = wp77_fe8::zws_literal(wp77_fe8::zws_payload_for(cap + 1), Some(1 << 16));
    let t = Instant::now();
    assert!(matches!(
        DecodedSwf::decode(&over),
        Err(RenderError::Limit(_))
    ));
    assert!(t.elapsed() < Duration::from_millis(100));
    // FE-8's 110 MB body
    let fe8 = wp77_fe8::zws_literal(110_000_000, Some(1 << 16));
    assert!(matches!(swf::timeline(&fe8), Err(RenderError::Limit(_))));
    // pixels: one decode, every frame, equal to the one-shot calls
    for (name, b) in [
        ("solid", fx72::swfgen::solid_rect(false)),
        ("nested", fx72::swfgen::nested_sprite()),
    ] {
        let d = DecodedSwf::decode(&b).unwrap();
        assert_eq!(d.timeline(), swf::timeline(&b).unwrap(), "{name}");
        for f in 0..=d.timeline().frames + 1 {
            assert_eq!(
                d.render_frame(f, 256),
                swf::render_swf_frame(&b, f, 256),
                "{name} frame {f}"
            );
        }
    }
    fn shared<T: Send + Sync>() {}
    shared::<DecodedSwf>();
}

/// QA-10 D-5: the frame count is a scan of tag headers, not bounded by the 200,000-tag walk of a
/// frame request; frames past that walk end in a limit.
#[test]
fn swf_frame_count_is_not_bounded_by_the_tag_walk() {
    let _s = serial();
    let b = wp77_fe8::swf_65535_frames();
    let d = DecodedSwf::decode(&b).unwrap();
    assert_eq!(d.timeline().frames, 65_535);
    assert_eq!(d.timeline().sample.last(), Some(&65_535));
    // frame 50,000 is the last whose walk stays within 200,000 tags
    assert!(!matches!(
        d.render_frame(50_000, 64),
        Err(RenderError::Limit(_))
    ));
    assert_eq!(
        d.render_frame(50_001, 64),
        Err(RenderError::Limit("SWF tag count".into()))
    );
    // the scan's cost bound: 128 MiB of 2-byte tags
    let b = wp77_fe8::swf_scan_128m();
    let (t, c) = (Instant::now(), cpu_time());
    let tl = swf::timeline(&b).unwrap();
    let (took, cpu) = (t.elapsed(), cpu_time() - c);
    println!("timeline of 128 MiB of 2-byte tags: {took:?} (cpu {cpu:?})");
    assert_eq!(tl.frames, 1);
    assert!(within_2s(took, cpu), "{took:?} (cpu {cpu:?})");
}
