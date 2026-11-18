//! Wavefront OBJ and MTL facts (§19.2.4). Owner: WP-41. Same `mtllib` / `map_*` rules as
//! `asset_core::refs` (§5.1), plus `bump`, `disp`, `norm` and `refl`.

use std::collections::{BTreeMap, HashSet};

use serde::Serialize;

use crate::gltf_facts::{ModelFacts, TextureRef};
use crate::limits::{cut, envelope, push_name};
use crate::{AnalysisEnvelope, AnalysisStatus, Fetch, IndexFacts, Limits};

/// MTL keys that name a texture file.
fn is_map_key(k: &str) -> bool {
    k.starts_with("map_") || matches!(k, "bump" | "disp" | "norm" | "refl")
}

fn token_spans(s: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = None;
    for (i, c) in s.char_indices() {
        match (c.is_whitespace(), start) {
            (false, None) => start = Some(i),
            (true, Some(st)) => {
                out.push((st, i));
                start = None;
            }
            _ => {}
        }
    }
    if let Some(st) = start {
        out.push((st, s.len()));
    }
    out
}

/// The texture name of a map line: known options skipped by arity (§5.1), the remainder of the
/// line is the file name (spaces allowed).
pub(crate) fn map_name(args: &str) -> Option<&str> {
    let toks = token_spans(args);
    let mut i = 0;
    while i < toks.len() {
        let t = &args[toks[i].0..toks[i].1];
        let n = match t {
            "-blendu" | "-blendv" | "-cc" | "-clamp" | "-bm" | "-boost" | "-texres"
            | "-imfchan" | "-type" => 1,
            "-mm" => 2,
            "-o" | "-s" | "-t" => toks[i + 1..]
                .iter()
                .take(3)
                .take_while(|(a, b)| args[*a..*b].parse::<f64>().is_ok())
                .count(),
            _ => break,
        };
        i += 1 + n;
    }
    let (start, _) = *toks.get(i)?;
    let name = args[start..].trim_end();
    (!name.is_empty()).then_some(name)
}

fn split_key(line: &str) -> (&str, &str) {
    match line.find(char::is_whitespace) {
        Some(i) => (&line[..i], line[i..].trim_start()),
        None => (line, ""),
    }
}

fn text_lines(bytes: &[u8]) -> impl Iterator<Item = std::borrow::Cow<'_, str>> {
    let b = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(bytes);
    b.split(|c| *c == b'\n').map(|l| String::from_utf8_lossy(l))
}

#[derive(Serialize, Default)]
struct MtlMaterial {
    name: String,
    maps: BTreeMap<String, String>,
}

#[derive(Serialize, Default)]
struct MtlFacts {
    materials: Vec<MtlMaterial>,
    truncated: bool,
}

fn parse_mtl(bytes: &[u8], limits: &Limits) -> (MtlFacts, bool) {
    let mut out = MtlFacts::default();
    let mut lines = 0u64;
    let mut partial = false;
    for line in text_lines(bytes) {
        lines += 1;
        if lines > limits.max_text_lines {
            partial = true;
            break;
        }
        let line = line.trim();
        let (key, args) = split_key(line);
        if key == "newmtl" {
            if out.materials.len() >= limits.max_names {
                out.truncated = true;
                partial = true;
                break;
            }
            out.materials.push(MtlMaterial {
                name: cut(args, limits),
                maps: BTreeMap::new(),
            });
        } else if is_map_key(key) {
            if let (Some(m), Some(name)) = (out.materials.last_mut(), map_name(args)) {
                if m.maps.len() < limits.max_names {
                    m.maps.insert(cut(key, limits), cut(name, limits));
                }
            }
        }
    }
    (out, partial)
}

/// Counts `v`, `vt`, `vn`, `f` (fan-triangulated), `o`/`g`, `usemtl`; bounds from `v`.
/// Facts type: `gltf_facts::ModelFacts` with container `obj`.
pub fn analyze_obj(bytes: &[u8], fetch: Fetch<'_>, limits: &Limits) -> AnalysisEnvelope {
    let mut f = ModelFacts {
        container: "obj".into(),
        ..Default::default()
    };
    let mut partial = false;
    let mut trunc = false;
    let (mut objects, mut groups, mut faces) = (0u32, 0u32, 0u64);
    let mut mats: HashSet<String> = HashSet::new();
    let mut mtllibs: Vec<String> = Vec::new();
    let mut bounds: Option<[[f32; 3]; 2]> = None;
    let mut lines = 0u64;
    for line in text_lines(bytes) {
        lines += 1;
        if lines > limits.max_text_lines {
            partial = true;
            f.warnings.push("limit:text_lines".into());
            break;
        }
        let line = line.trim();
        let (key, args) = split_key(line);
        match key {
            "v" => {
                f.vertices += 1;
                let mut it = args.split_whitespace().map(|t| t.parse::<f32>());
                if let (Some(Ok(x)), Some(Ok(y)), Some(Ok(z))) = (it.next(), it.next(), it.next()) {
                    if x.is_finite() && y.is_finite() && z.is_finite() {
                        let p = [x, y, z];
                        match &mut bounds {
                            None => bounds = Some([p, p]),
                            Some(b) => {
                                for i in 0..3 {
                                    b[0][i] = b[0][i].min(p[i]);
                                    b[1][i] = b[1][i].max(p[i]);
                                }
                            }
                        }
                    }
                }
            }
            "f" => {
                faces += 1;
                let n = args.split_whitespace().count() as u64;
                f.triangles += n.saturating_sub(2);
            }
            "o" => objects += 1,
            "g" => groups += 1,
            "usemtl" => {
                if !args.is_empty() && mats.insert(args.to_owned()) {
                    push_name(&mut f.materials, args, limits, &mut trunc);
                }
            }
            "mtllib" if !args.is_empty() && mtllibs.len() < 16 => mtllibs.push(args.to_owned()),
            _ => {}
        }
    }
    f.bounds = bounds;
    let m = if objects > 0 { objects } else { groups };
    f.meshes = if faces > 0 { m.max(1) } else { m };
    f.primitives = f.meshes;

    // mtllib: the rest of the line is one file name if fetch finds it, else whitespace-split.
    let mut fetched = 0u64;
    let mut seen_tex: HashSet<String> = HashSet::new();
    'libs: for lib in &mtllibs {
        let mut candidates = vec![lib.clone()];
        let split: Vec<String> = lib.split_whitespace().map(str::to_owned).collect();
        if split.len() > 1 {
            candidates.extend(split);
        }
        for cand in candidates {
            let Ok(data) = fetch(&cand) else { continue };
            fetched += data.len() as u64;
            if fetched > limits.max_fetch_bytes {
                partial = true;
                f.warnings.push("limit:fetch_bytes".into());
                break 'libs;
            }
            let dir = cand.replace('\\', "/");
            let dir = dir
                .rfind('/')
                .map(|i| dir[..=i].to_owned())
                .unwrap_or_default();
            let (mf, mp) = parse_mtl(&data, limits);
            partial |= mp;
            for mat in &mf.materials {
                for uri in mat.maps.values() {
                    let full = if uri.starts_with('/') || uri.contains(':') || uri.starts_with('\\')
                    {
                        uri.clone()
                    } else {
                        format!("{dir}{uri}")
                    };
                    if !seen_tex.insert(full.clone()) {
                        continue;
                    }
                    if f.textures.len() >= limits.max_names {
                        trunc = true;
                        continue;
                    }
                    let found = match fetch(&full) {
                        Ok(d) => {
                            fetched += d.len() as u64;
                            fetched <= limits.max_fetch_bytes
                        }
                        Err(_) => false,
                    };
                    f.textures.push(TextureRef {
                        uri: cut(uri, limits),
                        embedded: false,
                        found,
                    });
                }
            }
            break;
        }
    }
    if trunc {
        f.warnings.push("truncated".into());
    }
    let index = IndexFacts {
        triangles: Some(f.triangles),
        clips: Some(0),
        ..Default::default()
    };
    let (status, reason) = if partial {
        (AnalysisStatus::Partial, Some("limit".to_owned()))
    } else {
        (AnalysisStatus::Ok, None)
    };
    envelope("obj", crate::versions::OBJ, status, reason, index, &f)
}

/// Materials and texture references of an MTL (`facts`: `{materials:[{name, maps:{key: uri}}]}`).
pub fn analyze_mtl(bytes: &[u8], limits: &Limits) -> AnalysisEnvelope {
    let (facts, partial) = parse_mtl(bytes, limits);
    let (status, reason) = if partial {
        (AnalysisStatus::Partial, Some("limit".to_owned()))
    } else {
        (AnalysisStatus::Ok, None)
    };
    envelope(
        "mtl",
        crate::versions::MTL,
        status,
        reason,
        IndexFacts::default(),
        &facts,
    )
}
