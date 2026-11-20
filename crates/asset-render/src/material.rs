//! Unity material swatches: a shaded sphere (contract v5 §19.25.3). Owner: WP-72A
//! (analyzer-engineer). `_Color` x `_MainTex` (only when `unity-guid:` resolves through
//! `fetch`), Blinn-Phong from `_Glossiness`, `_Metallic`, `_EmissionColor`; 2x supersampled.
//!
//! Light (-0.5, 0.7, 0.5) normalized, viewer on +Z, ambient 0.25. Diffuse = albedo x (1 - m) x
//! (0.25 + 0.75 n.l); specular = mix(white, albedo, m) x mix(0.25, 1, m) x (n.h)^(2^(1 + 10 g));
//! a metal also reflects 0.25 x albedo x m (so a pure metal is not black off the highlight).
//! Colours in the file are sRGB (Unity writes gamma-space values); lighting is linear. URP and
//! HDRP names (`_BaseColor`, `_BaseMap`, `_Smoothness`) are used when the built-in ones are absent.

use std::f32::consts::PI;

use crate::{Fetch, Raster, RenderError};

#[allow(dead_code)]
#[path = "../../asset-analyze/src/parse/unitymat.rs"]
mod mat_parse;

/// Largest texture decoded for a swatch (pixels).
const MAX_TEXTURE_PIXELS: u64 = 16 * 1024 * 1024;
/// Largest swatch side.
const MAX_SIZE: u32 = 4_096;
const AMBIENT: f32 = 0.25;
/// Sphere radius as a fraction of the half side (a small margin).
const RADIUS: f32 = 0.94;

fn s2l(v: f32) -> f32 {
    let v = v.clamp(0.0, 1.0);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}

fn l2s(v: f32) -> u8 {
    let v = v.clamp(0.0, 1.0);
    let s = if v <= 0.003_130_8 {
        v * 12.92
    } else {
        1.055 * v.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0 + 0.5) as u8
}

fn norm(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / l, v[1] / l, v[2] / l]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Nearest texel with repeat wrap; `v` up (Unity's UV origin is bottom-left). Linear RGB.
fn sample(t: &Raster, u: f32, v: f32) -> [f32; 3] {
    let fu = u - u.floor();
    let fv = v - v.floor();
    let x = ((fu * t.width as f32) as u32).min(t.width - 1);
    let y = (((1.0 - fv) * t.height as f32) as u32).min(t.height - 1);
    let o = ((y * t.width + x) * 4) as usize;
    [
        s2l(t.rgba[o] as f32 / 255.0),
        s2l(t.rgba[o + 1] as f32 / 255.0),
        s2l(t.rgba[o + 2] as f32 / 255.0),
    ]
}

/// Draw the swatch of a Unity `.mat` at `size` px (§19.25.3).
pub fn render_unity_mat(bytes: &[u8], fetch: Fetch<'_>, size: u32) -> Result<Raster, RenderError> {
    let m = mat_parse::parse(bytes).map_err(|e| {
        if e.starts_with("limit:") {
            RenderError::Limit(format!("MAT {e}"))
        } else {
            RenderError::Malformed(format!("MAT {e}"))
        }
    })?;
    let size = size.clamp(8, MAX_SIZE);
    let tex_ref = m.albedo_texture();
    let tex: Option<Raster> = tex_ref
        .and_then(|t| t.guid.as_deref())
        .and_then(|g| fetch(&mat_parse::guid_uri(g)).ok())
        .and_then(|b| crate::image2d::decode_rgba(&b, "", MAX_TEXTURE_PIXELS).ok())
        .filter(|r| r.width > 0 && r.height > 0);
    let (scale, offset) = tex_ref
        .map(|t| (t.scale, t.offset))
        .unwrap_or(([1.0, 1.0], [0.0, 0.0]));
    let col = m.albedo_color().unwrap_or([1.0, 1.0, 1.0, 1.0]);
    let base = [s2l(col[0]), s2l(col[1]), s2l(col[2])];
    let metal = m.float("_Metallic").unwrap_or(0.0).clamp(0.0, 1.0);
    let gloss = m
        .float("_Glossiness")
        .or_else(|| m.float("_Smoothness"))
        .unwrap_or(0.5)
        .clamp(0.0, 1.0);
    let power = 2f32.powf(1.0 + 10.0 * gloss);
    let ks = 0.25 + 0.75 * metal;
    let emission = m
        .color("_EmissionColor")
        .filter(|e| m.has_keyword("_EMISSION") || e[0] > 0.0 || e[1] > 0.0 || e[2] > 0.0)
        .map(|e| [s2l(e[0]), s2l(e[1]), s2l(e[2])])
        .unwrap_or([0.0; 3]);
    let l = norm([-0.5, 0.7, 0.5]);
    let h = norm([l[0], l[1], l[2] + 1.0]);

    let ss = 2u32;
    let n = (size * ss) as usize;
    let c = n as f32 / 2.0;
    let r = c * RADIUS;
    // Linear RGB + coverage per sample.
    let mut acc = vec![[0.0f32; 4]; n * n];
    for y in 0..n {
        for x in 0..n {
            let nx = (x as f32 + 0.5 - c) / r;
            let ny = -(y as f32 + 0.5 - c) / r;
            let d2 = nx * nx + ny * ny;
            if d2 > 1.0 {
                continue;
            }
            let nz = (1.0 - d2).sqrt();
            let nrm = [nx, ny, nz];
            let mut albedo = base;
            if let Some(t) = &tex {
                let u = 0.5 + nx.atan2(nz) / (2.0 * PI);
                let v = 0.5 + ny.clamp(-1.0, 1.0).asin() / PI;
                let s = sample(t, u * scale[0] + offset[0], v * scale[1] + offset[1]);
                for k in 0..3 {
                    albedo[k] *= s[k];
                }
            }
            let ndl = dot(nrm, l).max(0.0);
            let spec = if ndl > 0.0 {
                dot(nrm, h).max(0.0).powf(power) * ks
            } else {
                0.0
            };
            let mut px = [0.0f32; 4];
            for k in 0..3 {
                let tint = 1.0 + (albedo[k] - 1.0) * metal;
                px[k] = albedo[k] * (1.0 - metal) * (AMBIENT + (1.0 - AMBIENT) * ndl)
                    + AMBIENT * albedo[k] * metal
                    + tint * spec
                    + emission[k];
            }
            px[3] = 1.0;
            acc[y * n + x] = px;
        }
    }
    let mut out = Raster::new(size, size);
    let s = ss as usize;
    for y in 0..size as usize {
        for x in 0..size as usize {
            let mut sum = [0.0f32; 4];
            for sy in 0..s {
                for sx in 0..s {
                    let p = acc[(y * s + sy) * n + x * s + sx];
                    for k in 0..3 {
                        sum[k] += p[k] * p[3];
                    }
                    sum[3] += p[3];
                }
            }
            if sum[3] > 0.0 {
                let o = (y * size as usize + x) * 4;
                out.rgba[o] = l2s(sum[0] / sum[3]);
                out.rgba[o + 1] = l2s(sum[1] / sum[3]);
                out.rgba[o + 2] = l2s(sum[2] / sum[3]);
                out.rgba[o + 3] = ((sum[3] / (s * s) as f32) * 255.0 + 0.5) as u8;
            }
        }
    }
    Ok(out)
}
