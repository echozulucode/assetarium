//! Tiled TMX maps and TSX tilesets (contract v5 §19.25.2), through the existing XML scanner (no
//! DTD, no external entities). Tileset and image references are facts (`deps`), never grouping
//! companions.
//! Owner: WP-72A, WP-76A2 (analyzer-engineer). Pure over bytes; limits checked before allocating.
//!
//! Version 3 (contract v5 §19.26.6): TMX facts record `staggerAxis`, `staggerIndex`,
//! `hexSideLength` and `renderOrder`; the index size of isometric, staggered and hexagonal maps is
//! the map rectangle (`parse::map_rect`). Orthogonal and other maps keep the version 2 size.

use serde::{Deserialize, Serialize};

use crate::limits::envelope;
use crate::tds::DepRef;
use crate::{AnalysisEnvelope, AnalysisStatus, Fetch, IndexFacts, Limits};

/// The parser shared with `asset-render` (`tilemap::render_tmx` / `render_tsx`).
#[allow(dead_code)]
#[path = "parse/tiled.rs"]
pub(crate) mod parse;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TmxFacts {
    pub orientation: String,
    /// Map size in tiles.
    pub width: u32,
    pub height: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub infinite: bool,
    /// `x` or `y` (§19.26.6).
    pub stagger_axis: String,
    /// `odd` or `even`.
    pub stagger_index: String,
    /// Clamped to the tile size along the stagger axis.
    pub hex_side_length: u32,
    /// `right-down`, `right-up`, `left-down` or `left-up` (drawn for orthogonal maps only).
    pub render_order: String,
    pub layers: Vec<TmxLayer>,
    pub tilesets: Vec<TmxTileset>,
    pub objects: u64,
    pub deps: Vec<DepRef>,
    pub truncated: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TmxLayer {
    pub name: String,
    /// `tile`, `object`, `image`, `group`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub encoding: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compression: Option<String>,
    pub visible: bool,
    /// Why the layer's data was not read (`unsupported:zstd`, `malformed:...`, `limit:...`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TmxTileset {
    pub firstgid: u32,
    /// External `.tsx` as written.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// The tileset image, joined to the TMX's folder (through the TSX's folder when external).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
    /// The TSX (when external) and its image were both found.
    pub found: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TsxFacts {
    pub name: String,
    pub tile_width: u32,
    pub tile_height: u32,
    pub tile_count: u32,
    pub columns: u32,
    pub margin: u32,
    pub spacing: u32,
    pub image: Option<TsxImage>,
    pub deps: Vec<DepRef>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct TsxImage {
    pub source: String,
    pub found: bool,
}

/// Facts of a `tmx` or `tsx` file (§19.25.2); `found` flags come from `fetch`.
pub fn analyze_tiled(
    bytes: &[u8],
    ext: &str,
    fetch: Fetch<'_>,
    limits: &Limits,
) -> AnalysisEnvelope {
    if ext.eq_ignore_ascii_case("tsx") {
        analyze_tsx(bytes, fetch, limits)
    } else {
        analyze_tmx(bytes, fetch, limits)
    }
}

fn square(w: u32, h: u32) -> Option<u32> {
    (w == h && w > 0).then_some(w)
}

fn analyze_tsx(bytes: &[u8], fetch: Fetch<'_>, _limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::TILED;
    let ts = match parse::parse_tsx(bytes) {
        Ok(t) => t,
        Err(e) => return crate::failed("tiled", v, e),
    };
    let mut deps = Vec::new();
    let image = ts.image.as_ref().map(|img| {
        let ok = parse::ref_ok(&img.source);
        let uri = img.source.trim().to_owned();
        let found = ok && fetch(&uri).is_ok();
        if ok {
            deps.push(DepRef {
                uri: uri.clone(),
                found,
            });
        }
        TsxImage {
            source: img.source.chars().take(1024).collect(),
            found,
        }
    });
    let index = IndexFacts {
        width: ts.image.as_ref().and_then(|i| i.width),
        height: ts.image.as_ref().and_then(|i| i.height),
        tile_size: square(ts.tile_width, ts.tile_height),
        cells: (ts.tile_count > 0).then_some(ts.tile_count),
        ..Default::default()
    };
    let facts = TsxFacts {
        name: ts.name,
        tile_width: ts.tile_width,
        tile_height: ts.tile_height,
        tile_count: ts.tile_count,
        columns: ts.columns,
        margin: ts.margin,
        spacing: ts.spacing,
        image,
        deps,
    };
    envelope("tiled", v, AnalysisStatus::Ok, None, index, &facts)
}

fn analyze_tmx(bytes: &[u8], fetch: Fetch<'_>, _limits: &Limits) -> AnalysisEnvelope {
    let v = crate::versions::TILED;
    let m = match parse::parse_tmx(bytes, parse::DecodeOpts { keep: false }) {
        Ok(m) => m,
        Err(e) => return crate::failed("tiled", v, e),
    };
    let mut deps: Vec<DepRef> = Vec::new();
    let look = |uri: &str, deps: &mut Vec<DepRef>| -> bool {
        if let Some(d) = deps.iter().find(|d| d.uri == uri) {
            return d.found;
        }
        let found = fetch(uri).is_ok();
        deps.push(DepRef {
            uri: uri.to_owned(),
            found,
        });
        found
    };
    let mut tilesets = Vec::new();
    for r in &m.tilesets {
        let mut t = TmxTileset {
            firstgid: r.firstgid,
            source: r.source.as_ref().map(|s| s.chars().take(1024).collect()),
            ..TmxTileset::default()
        };
        match (&r.source, &r.tileset) {
            (Some(src), _) if parse::ref_ok(src) => {
                let src = src.trim();
                // The TSX is fetched once here to learn its image (the renderer does the same).
                let tsx = fetch(src).ok();
                deps.push(DepRef {
                    uri: src.to_owned(),
                    found: tsx.is_some(),
                });
                if let Some(ts) = tsx.and_then(|b| parse::parse_tsx(&b).ok()) {
                    if let Some(img) = ts.image.filter(|i| parse::ref_ok(&i.source)) {
                        let joined = parse::join(src, &img.source);
                        t.found = look(&joined, &mut deps);
                        t.image = Some(joined);
                    }
                }
            }
            (None, Some(ts)) => {
                if let Some(img) = ts.image.as_ref().filter(|i| parse::ref_ok(&i.source)) {
                    let uri = img.source.trim().to_owned();
                    t.found = look(&uri, &mut deps);
                    t.image = Some(uri);
                }
            }
            _ => {}
        }
        tilesets.push(t);
    }
    let layers: Vec<TmxLayer> = m
        .layers
        .iter()
        .map(|l| TmxLayer {
            name: l.name.clone(),
            kind: l.kind.to_owned(),
            encoding: l.encoding.clone(),
            compression: l.compression.clone(),
            visible: l.visible,
            status: l.problem.clone(),
        })
        .collect();
    let problem = m
        .stopped
        .clone()
        .or_else(|| m.layers.iter().find_map(|l| l.problem.clone()));
    let px = |v: i64| (v > 0).then(|| v.min(i64::from(u32::MAX)) as u32);
    let (width, height) = match parse::projection(&m) {
        // Isometric, staggered and hexagonal: the map rectangle (§19.26.6).
        Some(p) if p != parse::Projection::Orthogonal => match parse::map_rect(&m) {
            Some((_, _, w, h)) => (px(w), px(h)),
            None => (None, None),
        },
        // Orthogonal (where it equals the map rectangle) and others: unchanged.
        _ => (
            (!m.infinite).then(|| m.width.saturating_mul(m.tile_width)),
            (!m.infinite).then(|| m.height.saturating_mul(m.tile_height)),
        ),
    };
    let index = IndexFacts {
        width,
        height,
        tile_size: square(m.tile_width, m.tile_height),
        ..Default::default()
    };
    let facts = TmxFacts {
        orientation: m.orientation.clone(),
        width: m.width,
        height: m.height,
        tile_width: m.tile_width,
        tile_height: m.tile_height,
        infinite: m.infinite,
        stagger_axis: m.stagger_axis.clone(),
        stagger_index: m.stagger_index.clone(),
        hex_side_length: m.hex_side_length,
        render_order: m.render_order.clone(),
        layers,
        tilesets,
        objects: m.objects,
        deps,
        truncated: m.stopped.is_some(),
    };
    let (status, reason) = match problem {
        Some(p) => (AnalysisStatus::Partial, Some(p)),
        None => (AnalysisStatus::Ok, None),
    };
    envelope("tiled", v, status, reason, index, &facts)
}

/// URIs the renderer will request (§19.25.2), nested references joined (a TSX image becomes
/// `dir(tsx)/image`).
///
/// Without a fetch, a TMX lists its external `.tsx` sources and embedded tileset images; the
/// images of external tilesets are known only after the TSX is read, so they appear in the
/// analysis row's `deps` (which the render key prefers), not here.
pub fn deps(bytes: &[u8], ext: &str, _limits: &Limits) -> Vec<String> {
    // WP-74A (FE-7 L1): never panics outward (a panic inside gives no dependencies).
    crate::limits::no_panic(|| parse::first_level_uris(bytes, &ext.to_ascii_lowercase()))
}
