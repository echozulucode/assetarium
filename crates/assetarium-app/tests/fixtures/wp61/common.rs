//! WP-61 fixtures: a synthetic pack written from constants (never a real asset folder, I5),
//! added with `pack add` into a temporary catalog, plus fakes for the WP-43 functions the app
//! calls (thumbnail source, asset analysis) and an event recorder.
#![allow(dead_code)]

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use asset_catalog::analysis::{AssetAnalysis, Progress, RepAnalysis};
use asset_catalog::config::{Config, Flags};
use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::preview::{Thumb, ThumbsReport, ThumbsRequest};
use asset_catalog::reader::CatalogReader;
use asset_catalog::update::apply::{self, ApplyRequest};
use asset_catalog::update::report::ReportKind;
use asset_catalog::update::stage::{self, ReleaseInput, StageEnv, StageOutcome, StageRequest};
use asset_catalog::CatalogError;
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use assetarium_app::commands::{self, Hooks};
use assetarium_app::dto::{AppError, AssetCard, SearchQuery};
use assetarium_app::thumbs::ThumbSource;
use assetarium_app::{AppCore, AppEvent, EventSink, StartOptions};
use parking_lot::Mutex;

pub const CLOCK: &str = "2026-01-01T00:00:00Z";
pub const PACK: &str = "dungeon";
pub const SUB: &str = "Dungeon Pack 1.0";

/// A valid 1x1 PNG followed by `name` (distinct bytes per file; decoders stop at IEND).
pub fn png(name: &str) -> Vec<u8> {
    let mut b: Vec<u8> = vec![
        0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, b'I', b'H', b'D', b'R', 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0D, b'I', b'D',
        b'A', b'T', 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0, 0x1F, 0, 0x05, 0, 0x01, 0xFF, 0x89,
        0x99, 0x3D, 0x1D, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xAE, 0x42, 0x60, 0x82,
    ];
    b.extend_from_slice(name.as_bytes());
    b
}

fn gltf(buffer: &str, image: Option<&str>) -> String {
    match image {
        Some(i) => format!(
            r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"{buffer}","byteLength":4}}],"images":[{{"uri":"{i}"}}]}}"#
        ),
        None => format!(
            r#"{{"asset":{{"version":"2.0"}},"buffers":[{{"uri":"{buffer}","byteLength":4}}]}}"#
        ),
    }
}

/// A one-joint skinned glTF with its buffer inline (data URI): the same skeleton gives the same
/// rig signature; `clip` adds an animation of that joint.
fn skinned_gltf(clip: Option<&str>) -> String {
    let mut buf: Vec<u8> = Vec::new();
    for i in 0..16 {
        let v: f32 = if i % 5 == 0 { 1.0 } else { 0.0 }; // identity inverse bind matrix
        buf.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0.0f32, 1.0] {
        buf.extend_from_slice(&v.to_le_bytes()); // key times
    }
    for v in [0.0f32, 0.0, 0.0, 0.0, 1.0, 0.0] {
        buf.extend_from_slice(&v.to_le_bytes()); // translations
    }
    let b64 = base64_encode(&buf);
    let anim = match clip {
        Some(name) => format!(
            r#","animations":[{{"name":"{name}","channels":[{{"sampler":0,"target":{{"node":0,"path":"translation"}}}}],"samplers":[{{"input":1,"output":2}}]}}]"#
        ),
        None => String::new(),
    };
    format!(
        r#"{{"asset":{{"version":"2.0"}},"scene":0,"scenes":[{{"nodes":[0,1]}}],"nodes":[{{"name":"Root"}},{{"name":"Body","skin":0}}],"skins":[{{"joints":[0],"inverseBindMatrices":0}}],"buffers":[{{"uri":"data:application/octet-stream;base64,{b64}","byteLength":96}}],"bufferViews":[{{"buffer":0,"byteOffset":0,"byteLength":64}},{{"buffer":0,"byteOffset":64,"byteLength":8}},{{"buffer":0,"byteOffset":72,"byteLength":24}}],"accessors":[{{"bufferView":0,"componentType":5126,"count":1,"type":"MAT4"}},{{"bufferView":1,"componentType":5126,"count":2,"type":"SCALAR","min":[0],"max":[1]}},{{"bufferView":2,"componentType":5126,"count":2,"type":"VEC3"}}]{anim}}}"#
    )
}

fn base64_encode(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for c in b.chunks(3) {
        let n = (u32::from(c[0]) << 16)
            | (u32::from(*c.get(1).unwrap_or(&0)) << 8)
            | u32::from(*c.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= c.len() {
                out.push(T[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// (pack-relative path, bytes): a textured glTF chest that also exists as OBJ, an FBX-only torch,
/// a barrel (tombstoned by [`Fx::update_without_barrel`]), eight crates, a 16x16 tile sheet.
pub fn files() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = vec![
        (
            format!("{SUB}/gltf/chest.gltf"),
            gltf("chest.bin", Some("chest_tex.png")).into_bytes(),
        ),
        (format!("{SUB}/gltf/chest.bin"), b"BIN-chest".to_vec()),
        (format!("{SUB}/gltf/chest_tex.png"), png("chest_tex")),
        (
            format!("{SUB}/obj/chest.obj"),
            b"mtllib chest.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
        ),
        (
            format!("{SUB}/obj/chest.mtl"),
            b"newmtl chest\nmap_Kd chest_obj.png\n".to_vec(),
        ),
        (format!("{SUB}/obj/chest_obj.png"), png("chest_obj")),
        (
            format!("{SUB}/fbx/torch.fbx"),
            b"Kaydara FBX Binary  \x00\x1a\x00torch".to_vec(),
        ),
        (
            format!("{SUB}/gltf/barrel.gltf"),
            gltf("barrel.bin", None).into_bytes(),
        ),
        (format!("{SUB}/gltf/barrel.bin"), b"BIN-barrel".to_vec()),
        (format!("{SUB}/Sprites/tiles_16x16.png"), png("tiles")),
        (
            format!("{SUB}/Characters/hero.gltf"),
            skinned_gltf(None).into_bytes(),
        ),
        (
            format!("{SUB}/Animations/hero_anim.gltf"),
            skinned_gltf(Some("Wave")).into_bytes(),
        ),
        ("License.txt".into(), b"Test license text.\n".to_vec()),
    ];
    for i in 0..8 {
        let stem = format!("crate_{i:02}");
        v.push((
            format!("{SUB}/gltf/{stem}.gltf"),
            gltf(&format!("{stem}.bin"), None).into_bytes(),
        ));
        v.push((
            format!("{SUB}/gltf/{stem}.bin"),
            format!("BIN-{stem}").into_bytes(),
        ));
    }
    v
}

pub fn write_files(root: &Path, files: &[(String, Vec<u8>)]) {
    for (rel, bytes) in files {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
}

/// A test machine: temporary data folder, catalog with the `dungeon` pack, index and roots.
pub struct Fx {
    pub tmp: tempfile::TempDir,
    pub root: PathBuf,
    pub data: PathBuf,
    pub flags: Flags,
    pub cfg: Config,
    pub v1: PathBuf,
}

impl Fx {
    pub fn new() -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        let data = root.join("data");
        let flags = Flags {
            catalog: Some(root.join("catalog")),
            index: Some(data.join("index.sqlite3")),
            roots: Some(data.join("roots.toml")),
        };
        let cfg = Config::resolve_with(&flags, &data, &|_| None).unwrap();
        let v1 = root.join("src/v1");
        write_files(&v1, &files());
        add_pack(&cfg, PACK, &v1, "1.0.0", 7);
        Fx {
            tmp,
            root,
            data,
            flags,
            cfg,
            v1,
        }
    }

    pub fn catalog(&self) -> PathBuf {
        self.root.join("catalog")
    }

    /// Hooks for a test core: this data folder, no environment, no background refresh, fakes.
    pub fn hooks(&self, thumbs: Arc<FakeThumbs>) -> Hooks {
        Hooks {
            data_dir: Some(self.data.clone()),
            env: Some(Arc::new(|_: &str| None)),
            refresh_interval: Some(Duration::ZERO),
            thumb_workers: Some(1),
            thumbs: Some(thumbs),
            analysis: Some(Arc::new(fake_analysis)),
            ..Hooks::default()
        }
    }

    pub fn start(&self, hooks: Hooks, sink: Arc<dyn EventSink>) -> Arc<AppCore> {
        commands::start_with(
            StartOptions {
                flags: self.flags.clone(),
                ..StartOptions::default()
            },
            sink,
            hooks,
        )
        .unwrap()
    }

    /// Release 2.0.0 without the barrel (one tombstone in eleven assets: under the gate).
    pub fn update_without_barrel(&self) {
        let v2 = self.root.join("src/v2");
        let kept: Vec<_> = files()
            .into_iter()
            .filter(|(p, _)| !p.contains("barrel"))
            .collect();
        write_files(&v2, &kept);
        let clock = FixedClock(CLOCK.into());
        let mut minter = IdMinter::seeded(99);
        let out = stage::stage_update(
            &self.cfg,
            StageRequest {
                pack: PACK.parse().unwrap(),
                version: "2.0.0".parse().unwrap(),
                seq: None,
                input: ReleaseInput::Folder {
                    dir: v2,
                    budget: None,
                    rescan: false,
                },
            },
            StageEnv {
                clock: &clock,
                minter: &mut minter,
            },
        )
        .unwrap();
        let staged = match out {
            StageOutcome::Staged(s) => s,
            StageOutcome::Incomplete(p) => panic!("incomplete: {p:?}"),
        };
        let r = apply::apply(
            &self.cfg,
            &ApplyRequest {
                pack: PACK.parse().unwrap(),
                report: staged.dir.join(stage::STAGED_REPORT),
                accept_tombstones: vec![],
                relink: false,
                kind: ReportKind::Update,
            },
        )
        .unwrap();
        assert!(r.applied);
    }
}

pub fn add_pack(cfg: &Config, pack: &str, src: &Path, version: &str, seed: u64) {
    ingest::pack_add_with(
        cfg,
        &PackAddRequest {
            pack: pack.parse().unwrap(),
            from: src.to_path_buf(),
            version: version.parse().unwrap(),
            title: Some("Dungeon fixture".into()),
            publisher: None,
            license: Some("CC0-1.0".into()),
            rules: None,
            sha256: false,
            ignore: vec![],
        },
        &FixedClock(CLOCK.into()),
        &mut IdMinter::seeded(seed),
    )
    .unwrap();
}

// ------------------------------------------------------------------ events

#[derive(Default)]
pub struct Recorder {
    pub events: Mutex<Vec<(Instant, AppEvent)>>,
}

impl EventSink for Recorder {
    fn emit(&self, e: &AppEvent) {
        self.events.lock().push((Instant::now(), e.clone()));
    }
}

pub struct Quiet;
impl EventSink for Quiet {
    fn emit(&self, _: &AppEvent) {}
}

// ------------------------------------------------------------------ fakes (WP-43 stand-ins)

pub fn fake_thumb(asset: &str) -> Thumb {
    let mut bytes = b"RIFF\0\0\0\0WEBPVP8 ".to_vec();
    bytes.extend_from_slice(asset.as_bytes());
    Thumb {
        bytes,
        mime: "image/webp",
        key: format!("b3:{asset}"),
        placeholder: false,
        problem: None,
        cacheable: true,
    }
}

/// Cached set + render log; `render` sleeps `delay` (to let concurrent requests join).
#[derive(Default)]
pub struct FakeThumbs {
    pub cached: Mutex<HashSet<(String, u32)>>,
    pub renders: Mutex<Vec<(String, u32)>>,
    pub delay: Mutex<Duration>,
}

impl ThumbSource for FakeThumbs {
    fn cached(
        &self,
        _r: &CatalogReader,
        asset: &str,
        size: u32,
    ) -> Result<Option<Thumb>, CatalogError> {
        Ok(self
            .cached
            .lock()
            .contains(&(asset.to_owned(), size))
            .then(|| fake_thumb(asset)))
    }
    fn render(&self, _r: &CatalogReader, asset: &str, size: u32) -> Result<Thumb, CatalogError> {
        let d = *self.delay.lock();
        std::thread::sleep(d);
        self.renders.lock().push((asset.to_owned(), size));
        self.cached.lock().insert((asset.to_owned(), size));
        Ok(fake_thumb(asset))
    }
    fn warm(
        &self,
        _r: &CatalogReader,
        _req: &ThumbsRequest,
        _p: &(dyn Fn(&Progress) + Sync),
    ) -> Result<ThumbsReport, CatalogError> {
        Ok(ThumbsReport {
            complete: true,
            assets: 0,
            rendered: 0,
            cached: 0,
            placeholders: 0,
            failed: 0,
            skipped: 0,
            bytes_written: 0,
            p50_ms: 0.0,
            p95_ms: 0.0,
            elapsed_ms: 0,
        })
    }
}

/// Analysis facts as WP-41/WP-43 store them (snake_case, §19.11) for the tile sheet and the chest.
pub fn fake_analysis(reader: &CatalogReader, id: &str) -> Result<AssetAnalysis, CatalogError> {
    let d = reader.asset(id)?;
    let rep = |format: &str| d.reps.iter().find(|r| r.format == format).cloned();
    let reps = if d.name.to_lowercase().contains("tiles") {
        let r = rep("png").ok_or_else(|| CatalogError::NotFound("png".into()))?;
        vec![RepAnalysis {
            format: r.format,
            path: r.path,
            analyzer: "image".into(),
            status: "ok".into(),
            reason: None,
            facts: serde_json::json!({
                "index": {"width": 64, "height": 32, "tile_size": 16, "cells": 8},
                "facts": {"format": "png", "width": 64, "height": 32, "has_alpha": true,
                          "alpha_used": true, "palette_colours": 12, "bit_depth": 8, "frames": 1,
                          "grid": {"tile_w": 16, "tile_h": 16, "cols": 4, "rows": 2, "margin": 0,
                                   "spacing": 0, "non_empty": 8, "confidence": 0.95,
                                   "method": "name"}}
            }),
        }]
    } else if d.name.to_lowercase().contains("chest") {
        let r = rep("gltf").ok_or_else(|| CatalogError::NotFound("gltf".into()))?;
        vec![RepAnalysis {
            format: r.format,
            path: r.path,
            analyzer: "gltf".into(),
            status: "ok".into(),
            reason: None,
            facts: serde_json::json!({
                "index": {"rig": "rig:abc123", "clips": 1, "triangles": 1},
                "facts": {"container": "gltf", "meshes": 1, "primitives": 1, "vertices": 3,
                          "triangles": 1, "skins": 1, "joints": ["Root"],
                          "clips": [{"name": "Open_Lid", "duration_s": 1.5, "channels": 3}],
                          "morph_targets": 0, "vertex_colours": false}
            }),
        }]
    } else {
        return Err(CatalogError::NotFound("not analyzed".into()));
    };
    Ok(AssetAnalysis {
        reps,
        truncated: false,
    })
}

// ------------------------------------------------------------------ helpers

pub fn all_cards(core: &AppCore) -> (i64, Vec<AssetCard>) {
    let bytes = commands::search(
        core,
        &SearchQuery {
            query: String::new(),
            filters: assetarium_app::dto::FilterSpec {
                status: Some("any".into()),
                ..Default::default()
            },
        },
    )
    .unwrap();
    let (generation, rows) = decode(&bytes);
    let cards = commands::get_cards(core, generation, &rows, None)
        .unwrap()
        .cards;
    (generation, cards)
}

/// The asset whose name contains `needle` (case-insensitive).
pub fn card(core: &AppCore, needle: &str) -> AssetCard {
    let (_, cards) = all_cards(core);
    cards
        .into_iter()
        .find(|c| c.name.to_lowercase().contains(needle))
        .unwrap_or_else(|| panic!("no asset named like {needle}"))
}

pub fn decode(b: &[u8]) -> (i64, Vec<u32>) {
    assert_eq!(&b[..4], b"ASR1");
    let n = u32::from_le_bytes(b[4..8].try_into().unwrap()) as usize;
    let g = i64::from_le_bytes(b[8..16].try_into().unwrap());
    assert_eq!(b.len(), 16 + 4 * n);
    let rows = (0..n)
        .map(|i| u32::from_le_bytes(b[16 + 4 * i..20 + 4 * i].try_into().unwrap()))
        .collect();
    (g, rows)
}

pub fn kind(e: Result<impl std::fmt::Debug, AppError>) -> String {
    match e {
        Ok(v) => panic!("expected an error, got {v:?}"),
        Err(e) => e.kind,
    }
}
