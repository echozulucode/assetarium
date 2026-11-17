//! WP-S2 spike, renderer A': pure-CPU glTF thumbnail rasterizer.
//! gltf crate for parsing, own z-buffer rasterizer, Lambert + ambient, linear-space shading.
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::time::Instant;

const OUT_PX: usize = 256;
const FOV_DEG: f32 = 30.0;
const YAW_DEG: f32 = 45.0;
const PITCH_DEG: f32 = 30.0;
const MARGIN: f32 = 0.08;
const AMBIENT: f32 = 0.35;
const LIGHT: [f32; 3] = [-0.4, 0.8, 0.45];

type V3 = [f32; 3];
type M4 = [[f32; 4]; 4]; // column-major: m[col][row]

fn mat_mul(a: &M4, b: &M4) -> M4 {
    let mut r = [[0.0; 4]; 4];
    for c in 0..4 {
        for rw in 0..4 {
            let mut s = 0.0;
            for k in 0..4 {
                s += a[k][rw] * b[c][k];
            }
            r[c][rw] = s;
        }
    }
    r
}
fn ident() -> M4 {
    let mut m = [[0.0; 4]; 4];
    for i in 0..4 {
        m[i][i] = 1.0;
    }
    m
}
fn xform_pt(m: &M4, p: V3) -> V3 {
    [
        m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
        m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
        m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
    ]
}
fn det3(m: &M4) -> f32 {
    let a = [[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]];
    a[0][0] * (a[1][1] * a[2][2] - a[1][2] * a[2][1]) - a[0][1] * (a[1][0] * a[2][2] - a[1][2] * a[2][0])
        + a[0][2] * (a[1][0] * a[2][1] - a[1][1] * a[2][0])
}
/// inverse-transpose of the upper 3x3, applied to a normal
fn normal_matrix(m: &M4) -> [[f32; 3]; 3] {
    let a = [[m[0][0], m[1][0], m[2][0]], [m[0][1], m[1][1], m[2][1]], [m[0][2], m[1][2], m[2][2]]];
    let d = det3(m);
    let id = if d.abs() < 1e-20 { 0.0 } else { 1.0 / d };
    // cofactor matrix / det == inverse transpose
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            let (i1, i2) = ((i + 1) % 3, (i + 2) % 3);
            let (j1, j2) = ((j + 1) % 3, (j + 2) % 3);
            r[i][j] = (a[i1][j1] * a[i2][j2] - a[i1][j2] * a[i2][j1]) * id;
        }
    }
    r
}
fn norm3(v: V3) -> V3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-20 { [v[0] / l, v[1] / l, v[2] / l] } else { [0.0, 1.0, 0.0] }
}
fn dot(a: V3, b: V3) -> f32 { a[0] * b[0] + a[1] * b[1] + a[2] * b[2] }
fn cross(a: V3, b: V3) -> V3 { [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]] }
fn sub(a: V3, b: V3) -> V3 { [a[0] - b[0], a[1] - b[1], a[2] - b[2]] }

// ---------- scene
struct TexRef { img: usize, nearest: bool, wrap_s: u8, wrap_t: u8, tt: Option<([f32; 2], f32, [f32; 2], usize)>, tex_coord: usize }
#[derive(Clone, Copy, PartialEq)]
enum AlphaMode { Opaque, Mask, Blend }
struct Mat { base: [f32; 4], tex: Option<TexRef>, double: bool, alpha: AlphaMode, cutoff: f32, unlit: bool }
struct Prim { pos: Vec<V3>, nrm: Option<Vec<V3>>, uv: [Option<Vec<[f32; 2]>>; 2], col: Option<Vec<[f32; 4]>>, idx: Vec<u32>, mat: usize, flip: bool }
struct Img { w: usize, h: usize, rgba: Vec<u8> }
struct Scene { prims: Vec<Prim>, mats: Vec<Mat>, imgs: Vec<Img>, tris: usize, skipped_prims: usize }

fn convert_image(d: &gltf::image::Data) -> Result<Img, String> {
    use gltf::image::Format as F;
    let n = (d.width * d.height) as usize;
    let mut out = vec![255u8; n * 4];
    let (w, h) = (d.width as usize, d.height as usize);
    macro_rules! each { ($stride:expr, $f:expr) => {{ for i in 0..n { let s = &d.pixels[i * $stride..(i + 1) * $stride]; let f: &dyn Fn(&[u8]) -> [u8; 4] = &$f; let px = f(s); out[i * 4..i * 4 + 4].copy_from_slice(&px); } }} }
    match d.format {
        F::R8 => each!(1, |s: &[u8]| [s[0], s[0], s[0], 255]),
        F::R8G8 => each!(2, |s: &[u8]| [s[0], s[0], s[0], s[1]]),
        F::R8G8B8 => each!(3, |s: &[u8]| [s[0], s[1], s[2], 255]),
        F::R8G8B8A8 => out.copy_from_slice(&d.pixels),
        F::R16 => each!(2, |s: &[u8]| [s[1], s[1], s[1], 255]),
        F::R16G16 => each!(4, |s: &[u8]| [s[1], s[1], s[1], s[3]]),
        F::R16G16B16 => each!(6, |s: &[u8]| [s[1], s[3], s[5], 255]),
        F::R16G16B16A16 => each!(8, |s: &[u8]| [s[1], s[3], s[5], s[7]]),
        _ => return Err("unsupported image format".into()),
    }
    Ok(Img { w, h, rgba: out })
}

fn wrap_code(w: gltf::texture::WrappingMode) -> u8 {
    match w { gltf::texture::WrappingMode::ClampToEdge => 0, gltf::texture::WrappingMode::MirroredRepeat => 1, gltf::texture::WrappingMode::Repeat => 2 }
}

fn build_scene(doc: &gltf::Document, buffers: &[gltf::buffer::Data], images: &[gltf::image::Data]) -> Result<Scene, String> {
    let imgs: Vec<Img> = images.iter().map(convert_image).collect::<Result<_, _>>()?;
    let mut mats = Vec::new();
    for m in doc.materials() {
        let pbr = m.pbr_metallic_roughness();
        let tex = pbr.base_color_texture().map(|info| {
            let t = info.texture();
            let s = t.sampler();
            let tt = info.texture_transform().map(|x| (x.offset(), x.rotation(), x.scale(), x.tex_coord().unwrap_or(info.tex_coord() as u32) as usize));
            TexRef {
                img: t.source().index(),
                nearest: matches!(s.mag_filter(), Some(gltf::texture::MagFilter::Nearest)),
                wrap_s: wrap_code(s.wrap_s()),
                wrap_t: wrap_code(s.wrap_t()),
                tt,
                tex_coord: info.tex_coord() as usize,
            }
        });
        mats.push(Mat {
            base: pbr.base_color_factor(),
            tex,
            double: m.double_sided(),
            alpha: match m.alpha_mode() { gltf::material::AlphaMode::Opaque => AlphaMode::Opaque, gltf::material::AlphaMode::Mask => AlphaMode::Mask, gltf::material::AlphaMode::Blend => AlphaMode::Blend },
            cutoff: m.alpha_cutoff().unwrap_or(0.5),
            unlit: m.unlit(),
        });
    }
    let default_mat = mats.len();
    mats.push(Mat { base: [1.0; 4], tex: None, double: false, alpha: AlphaMode::Opaque, cutoff: 0.5, unlit: false });
    let mut sc = Scene { prims: vec![], mats, imgs, tris: 0, skipped_prims: 0 };
    // roots
    let roots: Vec<gltf::Node> = if let Some(s) = doc.default_scene().or_else(|| doc.scenes().next()) {
        s.nodes().collect()
    } else {
        let mut child = std::collections::HashSet::new();
        for n in doc.nodes() { for c in n.children() { child.insert(c.index()); } }
        doc.nodes().filter(|n| !child.contains(&n.index())).collect()
    };
    fn visit(n: gltf::Node, parent: &M4, buffers: &[gltf::buffer::Data], sc: &mut Scene, dm: usize, depth: usize) -> Result<(), String> {
        if depth > 256 { return Err("node depth".into()); }
        let local = n.transform().matrix();
        let w = mat_mul(parent, &local);
        if let Some(mesh) = n.mesh() {
            let nm = normal_matrix(&w);
            let flip = det3(&w) < 0.0;
            for p in mesh.primitives() {
                let reader = p.reader(|b| Some(&buffers[b.index()].0[..]));
                let pos: Vec<V3> = match reader.read_positions() { Some(it) => it.map(|v| xform_pt(&w, v)).collect(), None => { sc.skipped_prims += 1; continue; } };
                let nrm = reader.read_normals().map(|it| it.map(|v| norm3([
                    nm[0][0] * v[0] + nm[0][1] * v[1] + nm[0][2] * v[2],
                    nm[1][0] * v[0] + nm[1][1] * v[1] + nm[1][2] * v[2],
                    nm[2][0] * v[0] + nm[2][1] * v[1] + nm[2][2] * v[2]])).collect::<Vec<_>>());
                let uv = [
                    reader.read_tex_coords(0).map(|t| t.into_f32().collect::<Vec<_>>()),
                    reader.read_tex_coords(1).map(|t| t.into_f32().collect::<Vec<_>>()),
                ];
                let col = reader.read_colors(0).map(|c| c.into_rgba_f32().collect::<Vec<_>>());
                let raw: Vec<u32> = match reader.read_indices() { Some(i) => i.into_u32().collect(), None => (0..pos.len() as u32).collect() };
                let idx: Vec<u32> = match p.mode() {
                    gltf::mesh::Mode::Triangles => raw,
                    gltf::mesh::Mode::TriangleStrip => { let mut o = vec![]; for i in 2..raw.len() { if i % 2 == 0 { o.extend([raw[i - 2], raw[i - 1], raw[i]]) } else { o.extend([raw[i - 1], raw[i - 2], raw[i]]) } } o }
                    gltf::mesh::Mode::TriangleFan => { let mut o = vec![]; for i in 2..raw.len() { o.extend([raw[0], raw[i - 1], raw[i]]) } o }
                    _ => { sc.skipped_prims += 1; continue; }
                };
                let nvert = pos.len() as u32;
                if idx.iter().any(|&i| i >= nvert) { return Err("index out of range".into()); }
                sc.tris += idx.len() / 3;
                sc.prims.push(Prim { pos, nrm, uv, col, idx, mat: p.material().index().unwrap_or(dm), flip });
            }
        }
        for c in n.children() { visit(c, &w, buffers, sc, dm, depth + 1)?; }
        Ok(())
    }
    let id = ident();
    for r in roots { visit(r, &id, buffers, &mut sc, default_mat, 0)?; }
    if sc.tris == 0 { return Err("no triangles".into()); }
    Ok(sc)
}

fn aabb(sc: &Scene) -> Result<(V3, V3), String> {
    let mut mn = [f32::INFINITY; 3];
    let mut mx = [f32::NEG_INFINITY; 3];
    for p in &sc.prims { for v in &p.pos { for k in 0..3 {
        if !v[k].is_finite() { return Err("non-finite position".into()); }
        mn[k] = mn[k].min(v[k]); mx[k] = mx[k].max(v[k]);
    } } }
    Ok((mn, mx))
}

// ---------- camera
struct Cam { eye: V3, target: V3, right: V3, up: V3, fwd: V3, f: f32, near: f32, far: f32, dist: f32 }
fn make_camera(mn: V3, mx: V3, sc: &Scene, fit_verts: bool) -> Result<Cam, String> {
    let mut c = [(mn[0] + mx[0]) / 2.0, (mn[1] + mx[1]) / 2.0, (mn[2] + mx[2]) / 2.0];
    let (yaw, pitch) = (YAW_DEG.to_radians(), PITCH_DEG.to_radians());
    let dir = [yaw.sin() * pitch.cos(), pitch.sin(), yaw.cos() * pitch.cos()]; // centre -> eye
    let fwd = [-dir[0], -dir[1], -dir[2]];
    let right = norm3(cross(fwd, [0.0, 1.0, 0.0]));
    let up = cross(right, fwd);
    let th = (FOV_DEG.to_radians() / 2.0).tan();
    let mut pts: Vec<V3> = Vec::new();
    if fit_verts {
        for p in &sc.prims { pts.extend(p.pos.iter().copied()); }
        let (mut a0, mut a1, mut b0, mut b1) = (f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, f32::NEG_INFINITY);
        for p in &pts { let r = sub(*p, c); let (x, y) = (dot(r, right), dot(r, up)); a0 = a0.min(x); a1 = a1.max(x); b0 = b0.min(y); b1 = b1.max(y); }
        let (sx, sy) = ((a0 + a1) / 2.0, (b0 + b1) / 2.0);
        c = [c[0] + right[0] * sx + up[0] * sy, c[1] + right[1] * sx + up[1] * sy, c[2] + right[2] * sx + up[2] * sy];
    } else {
        for i in 0..8 { pts.push([if i & 1 == 0 { mn[0] } else { mx[0] }, if i & 2 == 0 { mn[1] } else { mx[1] }, if i & 4 == 0 { mn[2] } else { mx[2] }]); }
    }
    let mut d_need = 0.0f32;
    for p in pts {
        let r = sub(p, c);
        let (x, y, z) = (dot(r, right), dot(r, up), -dot(r, fwd)); // z toward camera
        let need = z + (1.0 + MARGIN) * x.abs().max(y.abs()) / th;
        d_need = d_need.max(need);
    }
    let rad = 0.5 * ((mx[0] - mn[0]).powi(2) + (mx[1] - mn[1]).powi(2) + (mx[2] - mn[2]).powi(2)).sqrt();
    if !(d_need.is_finite()) || rad <= 0.0 { return Err("degenerate bounds".into()); }
    let eye = [c[0] + dir[0] * d_need, c[1] + dir[1] * d_need, c[2] + dir[2] * d_need];
    let near = (d_need - rad * 1.2).max(d_need * 0.01).max(1e-4);
    Ok(Cam { eye, target: c, right, up, fwd, f: 1.0 / th, near, far: d_need + rad * 1.2, dist: d_need })
}

// ---------- colour
struct Luts { to_lin: [f32; 256], to_srgb: Vec<u8> }
const SRGB_N: usize = 8192;
fn make_luts() -> Luts {
    let mut to_lin = [0.0; 256];
    for i in 0..256 { let c = i as f32 / 255.0; to_lin[i] = if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }; }
    let mut to_srgb = vec![0u8; SRGB_N + 1];
    for i in 0..=SRGB_N { let l = i as f32 / SRGB_N as f32; let s = if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 }; to_srgb[i] = (s * 255.0 + 0.5).clamp(0.0, 255.0) as u8; }
    Luts { to_lin, to_srgb }
}
fn enc(l: &Luts, v: f32) -> u8 { l.to_srgb[((v.clamp(0.0, 1.0)) * SRGB_N as f32 + 0.5) as usize] }

fn wrap(i: i64, n: i64, mode: u8) -> usize {
    match mode {
        0 => i.clamp(0, n - 1) as usize,
        1 => { let p = 2 * n; let m = i.rem_euclid(p); (if m >= n { p - 1 - m } else { m }) as usize }
        _ => i.rem_euclid(n) as usize,
    }
}
fn sample_tex(img: &Img, t: &TexRef, u: f32, v: f32, lut: &Luts) -> [f32; 4] {
    let (w, h) = (img.w as i64, img.h as i64);
    let fetch = |x: i64, y: i64| -> [f32; 4] {
        let o = (wrap(y, h, t.wrap_t) * img.w + wrap(x, w, t.wrap_s)) * 4;
        [lut.to_lin[img.rgba[o] as usize], lut.to_lin[img.rgba[o + 1] as usize], lut.to_lin[img.rgba[o + 2] as usize], img.rgba[o + 3] as f32 / 255.0]
    };
    let (fx, fy) = (u * w as f32, v * h as f32);
    if t.nearest {
        return fetch(fx.floor() as i64, fy.floor() as i64);
    }
    let (x0, y0) = ((fx - 0.5).floor(), (fy - 0.5).floor());
    let (ax, ay) = (fx - 0.5 - x0, fy - 0.5 - y0);
    let (x0, y0) = (x0 as i64, y0 as i64);
    let (a, b, c, d) = (fetch(x0, y0), fetch(x0 + 1, y0), fetch(x0, y0 + 1), fetch(x0 + 1, y0 + 1));
    let mut o = [0.0; 4];
    for k in 0..4 { o[k] = (a[k] * (1.0 - ax) + b[k] * ax) * (1.0 - ay) + (c[k] * (1.0 - ax) + d[k] * ax) * ay; }
    o
}

// ---------- rasterizer
struct Fb { n: usize, depth: Vec<f32>, rgba: Vec<f32> } // premultiplied linear
struct Opts { ss: usize, textures: bool, fit_verts: bool }

struct Pv { sx: f32, sy: f32, iw: f32 }

fn render(sc: &Scene, cam: &Cam, o: &Opts, lut: &Luts) -> Vec<u8> {
    let n = OUT_PX * o.ss;
    let mut fb = Fb { n, depth: vec![0.0; n * n], rgba: vec![0.0; n * n * 4] };
    let l = norm3(LIGHT);
    // two passes: opaque/mask, then blend sorted far->near
    let mut blend_tris: Vec<(f32, usize, usize)> = vec![];
    for pass in 0..2 {
        for (pi, p) in sc.prims.iter().enumerate() {
            let m = &sc.mats[p.mat];
            if (m.alpha == AlphaMode::Blend) != (pass == 1) { continue; }
            // project vertices
            let proj: Vec<Option<Pv>> = p.pos.iter().map(|v| {
                let r = sub(*v, cam.eye);
                let (x, y, z) = (dot(r, cam.right), dot(r, cam.up), dot(r, cam.fwd));
                if z <= cam.near * 0.5 { return None; }
                let iw = 1.0 / z;
                Some(Pv { sx: (x * cam.f * iw * 0.5 + 0.5) * n as f32, sy: (0.5 - y * cam.f * iw * 0.5) * n as f32, iw })
            }).collect();
            let ntri = p.idx.len() / 3;
            for t in 0..ntri {
                if pass == 1 && false { continue; }
                let (i0, i1, i2) = (p.idx[3 * t] as usize, p.idx[3 * t + 1] as usize, p.idx[3 * t + 2] as usize);
                if pass == 1 {
                    // collected below
                    let _ = (i0, i1, i2);
                }
                let (a, b, c) = match (&proj[i0], &proj[i1], &proj[i2]) { (Some(a), Some(b), Some(c)) => (a, b, c), _ => continue };
                if pass == 1 {
                    let z = 1.0 / a.iw + 1.0 / b.iw + 1.0 / c.iw;
                    blend_tris.push((z, pi, t));
                    continue;
                }
                raster_tri(&mut fb, sc, p, m, (i0, i1, i2), (a, b, c), o, lut, l, false);
            }
        }
        if pass == 0 {
            // gather blend tris in pass 1 loop (above) then sort & draw
        }
        if pass == 1 {
            blend_tris.sort_by(|x, y| y.0.partial_cmp(&x.0).unwrap().then(x.1.cmp(&y.1)).then(x.2.cmp(&y.2)));
            for &(_, pi, t) in &blend_tris {
                let p = &sc.prims[pi];
                let m = &sc.mats[p.mat];
                let (i0, i1, i2) = (p.idx[3 * t] as usize, p.idx[3 * t + 1] as usize, p.idx[3 * t + 2] as usize);
                let pv = |i: usize| { let r = sub(p.pos[i], cam.eye); let (x, y, z) = (dot(r, cam.right), dot(r, cam.up), dot(r, cam.fwd)); let iw = 1.0 / z; Pv { sx: (x * cam.f * iw * 0.5 + 0.5) * n as f32, sy: (0.5 - y * cam.f * iw * 0.5) * n as f32, iw } };
                let (a, b, c) = (pv(i0), pv(i1), pv(i2));
                raster_tri(&mut fb, sc, p, m, (i0, i1, i2), (&a, &b, &c), o, lut, l, true);
            }
        }
    }
    // resolve
    let ss = o.ss;
    let mut out = vec![0u8; OUT_PX * OUT_PX * 4];
    for y in 0..OUT_PX { for x in 0..OUT_PX {
        let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0, 0.0, 0.0);
        for sy in 0..ss { for sx in 0..ss {
            let i = ((y * ss + sy) * n + x * ss + sx) * 4;
            r += fb.rgba[i]; g += fb.rgba[i + 1]; b += fb.rgba[i + 2]; a += fb.rgba[i + 3];
        } }
        let o4 = (y * OUT_PX + x) * 4;
        if a > 0.0 {
            out[o4] = enc(lut, r / a); out[o4 + 1] = enc(lut, g / a); out[o4 + 2] = enc(lut, b / a);
            out[o4 + 3] = ((a / (ss * ss) as f32) * 255.0 + 0.5).min(255.0) as u8;
        }
    } }
    out
}

#[allow(clippy::too_many_arguments)]
fn raster_tri(fb: &mut Fb, sc: &Scene, p: &Prim, m: &Mat, ids: (usize, usize, usize), pv: (&Pv, &Pv, &Pv), o: &Opts, lut: &Luts, l: V3, blend: bool) {
    let (a, b, c) = pv;
    let n = fb.n;
    let area = (b.sx - a.sx) * (c.sy - a.sy) - (c.sx - a.sx) * (b.sy - a.sy);
    if !area.is_finite() || area.abs() < 1e-12 { return; }
    // y-down screen space: CCW (front) in glTF appears with area < 0
    let front = (area < 0.0) != p.flip;
    if !front && !m.double { return; }
    let minx = a.sx.min(b.sx).min(c.sx).floor().max(0.0) as usize;
    let maxx = (a.sx.max(b.sx).max(c.sx).ceil().min(n as f32)) as usize;
    let miny = a.sy.min(b.sy).min(c.sy).floor().max(0.0) as usize;
    let maxy = (a.sy.max(b.sy).max(c.sy).ceil().min(n as f32)) as usize;
    let inv_area = 1.0 / area;
    let (i0, i1, i2) = ids;
    // flat normal fallback
    let flat = if p.nrm.is_none() {
        let e1 = sub(p.pos[i1], p.pos[i0]); let e2 = sub(p.pos[i2], p.pos[i0]);
        Some(norm3(cross(e1, e2)))
    } else { None };
    let tex = if o.textures { m.tex.as_ref() } else { None };
    for y in miny..maxy {
        let py = y as f32 + 0.5;
        for x in minx..maxx {
            let px = x as f32 + 0.5;
            let w0 = ((b.sx - px) * (c.sy - py) - (c.sx - px) * (b.sy - py)) * inv_area;
            let w1 = ((c.sx - px) * (a.sy - py) - (a.sx - px) * (c.sy - py)) * inv_area;
            let w2 = 1.0 - w0 - w1;
            if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 { continue; }
            let iw = w0 * a.iw + w1 * b.iw + w2 * c.iw;
            let di = y * n + x;
            if iw <= fb.depth[di] { continue; }
            // perspective-correct weights
            let (q0, q1, q2) = (w0 * a.iw / iw, w1 * b.iw / iw, w2 * c.iw / iw);
            let mut base = m.base;
            if let Some(cols) = &p.col { for k in 0..4 { base[k] *= q0 * cols[i0][k] + q1 * cols[i1][k] + q2 * cols[i2][k]; } }
            if let Some(t) = tex {
                let set = t.tt.map(|x| x.3).unwrap_or(t.tex_coord).min(1);
                if let Some(uvs) = p.uv[set].as_ref().or(p.uv[0].as_ref()) {
                    let u = q0 * uvs[i0][0] + q1 * uvs[i1][0] + q2 * uvs[i2][0];
                    let v = q0 * uvs[i0][1] + q1 * uvs[i1][1] + q2 * uvs[i2][1];
                    let (u, v) = match t.tt {
                        Some((off, rot, sc2, _)) => { let (s, c) = rot.sin_cos(); (off[0] + c * sc2[0] * u + s * sc2[1] * v, off[1] - s * sc2[0] * u + c * sc2[1] * v) }
                        None => (u, v),
                    };
                    let tx = sample_tex(&sc.imgs[t.img], t, u, v, lut);
                    for k in 0..4 { base[k] *= tx[k]; }
                }
            }
            let alpha = match m.alpha { AlphaMode::Opaque => 1.0, _ => base[3] };
            if m.alpha == AlphaMode::Mask && alpha < m.cutoff { continue; }
            let shade = if m.unlit { 1.0 } else {
                let mut nn = match (&p.nrm, flat) {
                    (Some(ns), _) => norm3([q0 * ns[i0][0] + q1 * ns[i1][0] + q2 * ns[i2][0], q0 * ns[i0][1] + q1 * ns[i1][1] + q2 * ns[i2][1], q0 * ns[i0][2] + q1 * ns[i1][2] + q2 * ns[i2][2]]),
                    (None, Some(f)) => f,
                    _ => [0.0, 1.0, 0.0],
                };
                if !front { nn = [-nn[0], -nn[1], -nn[2]]; }
                AMBIENT + (1.0 - AMBIENT) * dot(nn, l).max(0.0)
            };
            let (r, g, bb) = (base[0] * shade, base[1] * shade, base[2] * shade);
            let ci = di * 4;
            if blend {
                let ia = 1.0 - alpha;
                fb.rgba[ci] = r * alpha + fb.rgba[ci] * ia;
                fb.rgba[ci + 1] = g * alpha + fb.rgba[ci + 1] * ia;
                fb.rgba[ci + 2] = bb * alpha + fb.rgba[ci + 2] * ia;
                fb.rgba[ci + 3] = alpha + fb.rgba[ci + 3] * ia;
            } else {
                fb.depth[di] = iw;
                fb.rgba[ci] = r; fb.rgba[ci + 1] = g; fb.rgba[ci + 2] = bb; fb.rgba[ci + 3] = 1.0;
            }
        }
    }
}

// ---------- pipeline per model
#[derive(Default, Clone)]
struct Timing { parse: f64, render: f64, png: f64, wll: f64, wq: f64, png_b: usize, wll_b: usize, wq_b: usize }
struct Rendered { rgba: Vec<u8>, tris: usize, mn: V3, mx: V3, cam: Cam, t: Timing, png: Vec<u8> }

fn ms(t: Instant) -> f64 { t.elapsed().as_secs_f64() * 1000.0 }

fn run_model(path: &Path, o: &Opts, lut: &Luts) -> Result<Rendered, String> {
    let t0 = Instant::now();
    let (doc, buffers, images) = gltf::import(path).map_err(|e| format!("parse: {e}"))?;
    let parse = ms(t0);
    let t1 = Instant::now();
    let sc = build_scene(&doc, &buffers, &images)?;
    let (mn, mx) = aabb(&sc)?;
    if (0..3).any(|k| mx[k] - mn[k] < 0.0) { return Err("bad bounds".into()); }
    let cam = make_camera(mn, mx, &sc, o.fit_verts)?;
    let rgba = render(&sc, &cam, o, lut);
    let render_ms = ms(t1);
    let t2 = Instant::now();
    let mut png = Vec::new();
    {
        use image::ImageEncoder;
        image::codecs::png::PngEncoder::new(&mut png).write_image(&rgba, OUT_PX as u32, OUT_PX as u32, image::ExtendedColorType::Rgba8).map_err(|e| format!("png: {e}"))?;
    }
    let png_ms = ms(t2);
    let t3 = Instant::now();
    let wll = webp::Encoder::from_rgba(&rgba, OUT_PX as u32, OUT_PX as u32).encode_lossless().len();
    let wll_ms = ms(t3);
    let t4 = Instant::now();
    let wq = webp::Encoder::from_rgba(&rgba, OUT_PX as u32, OUT_PX as u32).encode(80.0).len();
    let wq_ms = ms(t4);
    Ok(Rendered { rgba, tris: sc.tris, mn, mx, cam, t: Timing { parse, render: render_ms, png: png_ms, wll: wll_ms, wq: wq_ms, png_b: png.len(), wll_b: wll, wq_b: wq }, png })
}

fn placeholder() -> Vec<u8> {
    let mut v = vec![0u8; OUT_PX * OUT_PX * 4];
    for y in 0..OUT_PX { for x in 0..OUT_PX {
        let on = (x as i32 - y as i32).abs() < 3 || (x as i32 + y as i32 - OUT_PX as i32).abs() < 3 || x < 3 || y < 3 || x >= OUT_PX - 3 || y >= OUT_PX - 3;
        if on { let i = (y * OUT_PX + x) * 4; v[i] = 160; v[i + 1] = 160; v[i + 2] = 160; v[i + 3] = 255; }
    } }
    v
}
fn encode_png(rgba: &[u8]) -> Vec<u8> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(rgba, OUT_PX as u32, OUT_PX as u32, image::ExtendedColorType::Rgba8).unwrap();
    png
}

fn guarded(path: &Path, o: &Opts, lut: &Luts) -> Result<Rendered, String> {
    match catch_unwind(AssertUnwindSafe(|| run_model(path, o, lut))) {
        Ok(r) => r,
        Err(e) => Err(format!("panic: {}", e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default())),
    }
}

fn vm_kb(key: &str) -> u64 {
    fs::read_to_string("/proc/self/status").ok().and_then(|s| s.lines().find(|l| l.starts_with(key)).and_then(|l| l.split_whitespace().nth(1).and_then(|x| x.parse().ok()))).unwrap_or(0)
}
fn median(v: &mut Vec<f64>) -> f64 { v.sort_by(|a, b| a.partial_cmp(b).unwrap()); v[v.len() / 2] }

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let args: Vec<String> = std::env::args().collect();
    let mut kv: BTreeMap<String, String> = BTreeMap::new();
    let mut i = 1;
    while i < args.len() {
        if let Some(k) = args[i].strip_prefix("--") {
            if i + 1 < args.len() && !args[i + 1].starts_with("--") { kv.insert(k.to_string(), args[i + 1].clone()); i += 2; } else { kv.insert(k.to_string(), "1".into()); i += 1; }
        } else { i += 1; }
    }
    let get = |k: &str, d: &str| kv.get(k).cloned().unwrap_or(d.to_string());
    let root = PathBuf::from(get("root", "/mnt/user-data/uploads/game-assets"));
    let out = PathBuf::from(get("out", "work/cpu"));
    let sample: serde_json::Value = serde_json::from_str(&fs::read_to_string(get("sample", "out/sample.json")).expect("sample")).expect("json");
    let models = sample["models"].as_array().expect("models").clone();
    let mode = get("mode", "warm");
    let ss: usize = get("ss", "2").parse().unwrap();
    let textures = !kv.contains_key("notex");
    let iters: usize = get("iters", "5").parse().unwrap();
    let discard: usize = get("discard", "1").parse().unwrap();
    let timings = kv.get("timings").cloned();
    let lut = make_luts();
    fs::create_dir_all(&out).unwrap();
    let opts = Opts { ss, textures, fit_verts: kv.contains_key("fit-verts") };

    let header = "renderer,mode,ss,id,pack,stratum,path,status,tris,parse_ms,render_ms,enc_png_ms,enc_webp_ll_ms,enc_webp_q80_ms,total_ms,png_b,webp_ll_b,webp_q80_b,wall_ms,maxrss_kb,note\n";
    let mut tf = timings.as_ref().map(|p| {
        let new = !Path::new(p).exists();
        let mut f = fs::OpenOptions::new().create(true).append(true).open(p).unwrap();
        if new { f.write_all(header.as_bytes()).unwrap(); }
        f
    });

    if mode == "single" {
        // child of cold mode: one run, print result line to stdout
        let id: usize = get("id", "0").parse().unwrap();
        let m = &models[id];
        let path = root.join(m["path"].as_str().unwrap());
        match guarded(&path, &opts, &lut) {
            Ok(r) => println!("OK,{},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{},{}", r.tris, r.t.parse, r.t.render, r.t.png, r.t.wll, r.t.wq, r.t.png_b, r.t.wll_b, r.t.wq_b, vm_kb("VmHWM")),
            Err(e) => println!("ERR,{}", e.replace(',', ";")),
        }
        return;
    }

    let exe = std::env::current_exe().unwrap();
    let mut failures = 0;
    let t_all = Instant::now();
    for m in &models {
        let id = m["id"].as_u64().unwrap() as usize;
        let rel = m["path"].as_str().unwrap();
        let path = root.join(rel);
        let (pack, stratum) = (m["pack"].as_str().unwrap(), m["stratum"].as_str().unwrap());
        let prefix = |mode: &str| format!("cpu,{},{},{},{},{},\"{}\"", mode, ss, id, pack, stratum, rel);
        if mode == "cold" {
            let t = Instant::now();
            let outp = std::process::Command::new(&exe).args(["--mode", "single", "--id", &id.to_string(), "--root", root.to_str().unwrap(), "--sample", &get("sample", "out/sample.json"), "--ss", &ss.to_string(), "--out", out.to_str().unwrap()]).output().expect("spawn");
            let wall = ms(t);
            let line = String::from_utf8_lossy(&outp.stdout).trim().to_string();
            let line = if line.is_empty() { format!("ERR,child crashed: {}", outp.status) } else { line };
            let f: Vec<&str> = line.split(',').collect();
            if let Some(tf) = tf.as_mut() {
                if f[0] == "OK" {
                    let (pa, re, pn, wl, wq): (f64, f64, f64, f64, f64) = (f[2].parse().unwrap(), f[3].parse().unwrap(), f[4].parse().unwrap(), f[5].parse().unwrap(), f[6].parse().unwrap());
                    writeln!(tf, "{},ok,{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{},{:.3},{},", prefix("cold"), f[1], pa, re, pn, wl, wq, pa + re + pn + wl + wq, f[7], f[8], f[9], wall, f[10]).unwrap();
                } else {
                    failures += 1;
                    writeln!(tf, "{},placeholder,,,,,,,,,,,{:.3},,\"{}\"", prefix("cold"), wall, f.get(1).unwrap_or(&"")).unwrap();
                }
            }
            continue;
        }
        // warm / once
        let mut samples: Vec<Timing> = vec![];
        let mut last: Option<Rendered> = None;
        let mut err: Option<String> = None;
        for it in 0..(discard + iters) {
            match guarded(&path, &opts, &lut) {
                Ok(r) => { if it >= discard { samples.push(r.t.clone()); } last = Some(r); }
                Err(e) => { err = Some(e); break; }
            }
        }
        let stem = format!("{id:03}");
        match (last, err) {
            (Some(r), None) => {
                fs::write(out.join(format!("{stem}.png")), &r.png).unwrap();
                let meta = serde_json::json!({
                    "id": id, "path": rel, "status": "ok", "tris": r.tris,
                    "aabb_min": r.mn, "aabb_max": r.mx,
                    "cam": { "eye": r.cam.eye, "target": r.cam.target, "up": [0.0, 1.0, 0.0], "fov_deg": FOV_DEG, "near": r.cam.near, "far": r.cam.far, "dist": r.cam.dist }
                });
                fs::write(out.join(format!("{stem}.json")), serde_json::to_string(&meta).unwrap()).unwrap();
                if let Some(tf) = tf.as_mut() {
                    let col = |f: &dyn Fn(&Timing) -> f64| { let mut v: Vec<f64> = samples.iter().map(|s| f(s)).collect(); median(&mut v) };
                    let (pa, re, pn, wl, wq) = (col(&|s| s.parse), col(&|s| s.render), col(&|s| s.png), col(&|s| s.wll), col(&|s| s.wq));
                    writeln!(tf, "{},ok,{},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{},,{},", prefix("warm"), r.tris, pa, re, pn, wl, wq, pa + re + pn + wl + wq, r.t.png_b, r.t.wll_b, r.t.wq_b, vm_kb("VmHWM")).unwrap();
                }
            }
            (_, e) => {
                failures += 1;
                let e = e.unwrap_or_default();
                fs::write(out.join(format!("{stem}.png")), encode_png(&placeholder())).unwrap();
                let meta = serde_json::json!({ "id": id, "path": rel, "status": "placeholder", "reason": e });
                fs::write(out.join(format!("{stem}.json")), serde_json::to_string(&meta).unwrap()).unwrap();
                if let Some(tf) = tf.as_mut() { writeln!(tf, "{},placeholder,,,,,,,,,,,{},\"{}\"", prefix("warm"), vm_kb("VmHWM"), e.replace('"', "'")).unwrap(); }
            }
        }
    }
    eprintln!("done mode={mode} ss={ss} models={} failures={failures} wall={:.1}s peak_rss_kb={}", models.len(), t_all.elapsed().as_secs_f64(), vm_kb("VmHWM"));
}
