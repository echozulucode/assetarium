//! `just bench-render DIR [--out OUT] [--size 256] [--iters 3]`: render every glTF/GLB/OBJ/STL/3DS
//! and SVG/SWF/DXF (and a sample of images) under DIR, report p50/p95 of parse+render+encode per
//! format, panics, and the time to compose a 48-cell contact sheet. With `--out`, writes the
//! sheets as PNGs (not part of the repo). Owner: WP-42; STL/3DS/SVG/SWF/DXF added by WP-72A.

use asset_render::encode::{decode_thumb, encode_thumb};
use asset_render::model::{render_gltf, render_obj, ModelOptions};
use asset_render::sheet::{compose, Background, SheetCell, SheetOptions};
use asset_render::vector::{render_svg, SvgFonts};
use asset_render::{drawing, mesh, swf};
use asset_render::{image2d, Raster};
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::Instant;

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk(&p, out);
        } else {
            out.push(p);
        }
    }
}

fn pct(v: &mut [f64], q: f64) -> f64 {
    if v.is_empty() {
        return 0.0;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    v[((v.len() - 1) as f64 * q).round() as usize]
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut dir = None;
    let (mut out, mut size, mut iters) = (None, 256u32, 3usize);
    let (mut notex, mut ss) = (false, 2u32);
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                out = Some(PathBuf::from(&args[i + 1]));
                i += 1;
            }
            "--size" => {
                size = args[i + 1].parse().unwrap();
                i += 1;
            }
            "--notex" => notex = true,
            "--ss" => {
                ss = args[i + 1].parse().unwrap();
                i += 1;
            }
            "--iters" => {
                iters = args[i + 1].parse().unwrap();
                i += 1;
            }
            a => dir = Some(PathBuf::from(a)),
        }
        i += 1;
    }
    let dir = dir.expect("usage: bench_render DIR [--out OUT] [--size N] [--iters N]");
    let mut files = vec![];
    walk(&dir, &mut files);
    let opts = ModelOptions {
        size,
        ss,
        textures: !notex,
        ..Default::default()
    };
    let (mut render_ms, mut encode_ms): (Vec<f64>, Vec<f64>) = (vec![], vec![]);

    let mut times: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut failures: Vec<String> = vec![];
    let mut panics = 0;
    let mut slow: Vec<(f64, usize, String)> = vec![];
    let mut model_thumbs: Vec<(String, Vec<u8>)> = vec![];
    let mut image_thumbs: Vec<(String, Vec<u8>)> = vec![];
    for f in &files {
        let ext = f
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let is_model = matches!(ext.as_str(), "glb" | "gltf" | "obj" | "stl" | "3ds");
        let is_vector = matches!(ext.as_str(), "svg" | "swf" | "dxf");
        let is_image = matches!(
            ext.as_str(),
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp"
        );
        if !is_model && !is_vector && !(is_image && image_thumbs.len() < 400) {
            continue;
        }
        let base = f.parent().unwrap().to_path_buf();
        let root = dir.clone();
        let fetch = move |rel: &str| -> Result<Vec<u8>, String> {
            let p = base.join(rel);
            if !p.starts_with(&root) {
                return Err("outside".into());
            }
            std::fs::read(&p).map_err(|e| e.to_string())
        };
        let name = f
            .strip_prefix(&dir)
            .unwrap_or(f)
            .to_string_lossy()
            .to_string();
        let mut samples = vec![];
        let mut last = None;
        for it in 0..(1 + iters) {
            let t = Instant::now();
            let r = catch_unwind(AssertUnwindSafe(|| -> Result<Vec<u8>, String> {
                let bytes = std::fs::read(f).map_err(|e| e.to_string())?;
                let t_r = Instant::now();
                let raster = match ext.as_str() {
                    "glb" | "gltf" => render_gltf(&bytes, &fetch, &opts),
                    "obj" => render_obj(&bytes, &fetch, &opts),
                    "stl" => mesh::render_stl(&bytes, &opts),
                    "3ds" => mesh::render_3ds(&bytes, &fetch, &opts),
                    "svg" => render_svg(&bytes, size, &SvgFonts::system()),
                    "swf" => swf::render_swf(&bytes, size),
                    "dxf" => drawing::render_dxf(&bytes, size),
                    _ => image2d::thumb_image(&bytes, &ext, size, 64 * 1024 * 1024),
                }
                .map_err(|e| e.to_string())?;
                let t_e = Instant::now();
                let b = encode_thumb(&raster);
                if is_model {
                    render_ms.push((t_e - t_r).as_secs_f64() * 1000.0);
                    encode_ms.push(t_e.elapsed().as_secs_f64() * 1000.0);
                }
                Ok(b)
            }));
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            match r {
                Ok(Ok(b)) => {
                    if it > 0 {
                        samples.push(ms);
                    }
                    last = Some(b);
                }
                Ok(Err(e)) => {
                    failures.push(format!("{name}: {e}"));
                    break;
                }
                Err(_) => {
                    panics += 1;
                    failures.push(format!("{name}: PANIC"));
                    break;
                }
            }
        }
        if let (Some(b), false) = (last, samples.is_empty()) {
            samples.sort_by(|a, b| a.total_cmp(b));
            slow.push((samples[0], b.len(), f.to_string_lossy().to_string()));
            times.entry(ext.clone()).or_default().push(samples[0]);
            if is_model || is_vector {
                model_thumbs.push((name, b));
            } else {
                image_thumbs.push((name, b));
            }
        }
    }

    println!("size {size}px, {iters} timed iterations after 1 warm-up, per-file BEST of N (robust to a shared machine)");
    let mut all_models: Vec<f64> = vec![];
    for (ext, v) in &mut times {
        if matches!(ext.as_str(), "glb" | "gltf" | "obj") {
            all_models.extend(v.iter());
        }
        println!(
            "{ext:>5}: n={:>4} p50={:>6.2} ms p95={:>6.2} ms max={:>6.2} ms",
            v.len(),
            pct(v, 0.5),
            pct(v, 0.95),
            pct(v, 1.0)
        );
    }
    println!(
        "models: n={} p50={:.2} ms p95={:.2} ms",
        all_models.len(),
        pct(&mut all_models.clone(), 0.5),
        pct(&mut all_models, 0.95)
    );
    println!(
        "models split (all iterations): parse+render p50={:.2} p95={:.2} ms; encode p50={:.2} p95={:.2} ms",
        pct(&mut render_ms.clone(), 0.5), pct(&mut render_ms, 0.95), pct(&mut encode_ms.clone(), 0.5), pct(&mut encode_ms, 0.95)
    );
    slow.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (ms, _, n) in slow
        .iter()
        .filter(|x| x.2.ends_with("lb") || x.2.ends_with("gltf"))
        .take(5)
    {
        println!("  slowest {ms:.1} ms {n}");
    }
    println!("failures: {} (panics: {panics})", failures.len());
    for f in failures.iter().take(20) {
        println!("  {f}");
    }

    for (label, thumbs) in [("models", &model_thumbs), ("images", &image_thumbs)] {
        if thumbs.is_empty() {
            continue;
        }
        // 48 evenly spread samples, decoded from the cached encoding as the app does
        let step = (thumbs.len() / 48).max(1);
        let picks: Vec<&(String, Vec<u8>)> = thumbs.iter().step_by(step).take(48).collect();
        let t = Instant::now();
        let cells: Vec<SheetCell> = picks
            .iter()
            .map(|(_, b)| SheetCell {
                image: decode_thumb(b),
            })
            .collect();
        let decode_ms = t.elapsed().as_secs_f64() * 1000.0;
        let o = SheetOptions {
            cell: 128,
            columns: None,
            background: Background::Checker,
            numbers: true,
        };
        let mut s_ms = vec![];
        let mut sheet = None;
        for _ in 0..3 {
            let t = Instant::now();
            sheet = Some(compose(&cells, &o).unwrap());
            s_ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let sheet = sheet.unwrap();
        println!(
            "sheet {label}: {} cells at {} -> {}x{} {} KB; decode {:.0} ms; compose min {:.0} ms median {:.0} ms",
            cells.len(), sheet.cell, sheet.width, sheet.height, sheet.png.len() / 1024, decode_ms,
            pct(&mut s_ms.clone(), 0.0), pct(&mut s_ms, 0.5)
        );
        if let Some(out) = &out {
            std::fs::create_dir_all(out).unwrap();
            std::fs::write(out.join(format!("sheet-{label}.png")), &sheet.png).unwrap();
            let legend: String = picks
                .iter()
                .enumerate()
                .map(|(i, (n, _))| format!("{}. {n}\n", i + 1))
                .collect();
            std::fs::write(out.join(format!("sheet-{label}.txt")), legend).unwrap();
            // a large single for eyeballing
            let mut big: Option<Raster> = None;
            if let Some((_, b)) = picks.first() {
                big = decode_thumb(b).ok();
            }
            let _ = big;
        }
    }
}
