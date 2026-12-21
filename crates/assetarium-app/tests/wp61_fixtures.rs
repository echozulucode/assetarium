//! WP-61 acceptance `dto_json_fixtures` (contract v5 §19.5.3): one value of every DTO in
//! `dto.rs` (and the catalog DTOs it re-exports) serialized to `src/api/fixtures/<Type>.json`.
//! The files are checked in; WP-62's vitest parses them into the TS types. This test fails when
//! the serialization drifts from the checked-in files. To accept a deliberate change, run it with
//! `ASSETARIUM_UPDATE_FIXTURES=1` and commit the files with the DTO change (a contract change).

use std::collections::BTreeMap;
use std::path::PathBuf;

use asset_catalog::analysis::{AssetAnalysis, Progress, RepAnalysis};
use asset_catalog::dto::{
    AssetDetail, AssetHit, CompanionDto, KitMembership, MatchDto, PackDto, RelatedAsset,
    RelatedResponse, RepDto, TagDto,
};
use asset_catalog::project::sync::{KeptFile, SkippedAsset, SyncResult, WrittenFile};
use asset_catalog::tagging::{TagRequest, TagResult, TaggedAsset};
use assetarium_app::commands::camel_keys;
use assetarium_app::dto::*;
use assetarium_app::AppEvent;
use serde_json::json;

const CHEST: &str = "ast_4K7Q2M9T";
const TILES: &str = "ast_8XW3PZ1D";
const RUN: &str = "ast_6HJ0RB5N";

fn s(v: &str) -> String {
    v.to_owned()
}

fn pack() -> PackDto {
    PackDto {
        pack: s("dungeon"),
        title: s("Dungeon Kit"),
        publisher: Some(s("Kay Lousberg")),
        license: Some(s("CC0-1.0")),
        commit_to_repo: true,
        release: s("1.0.0"),
        assets: 1234,
        available: true,
        own: false,
        license_detected: None,
    }
}

fn job(name: &str, state: &str, done: u64, total: u64) -> JobStatus {
    JobStatus {
        job: s(name),
        state: s(state),
        done,
        total,
        pack: (state == "running").then(|| s("dungeon")),
        message: (state == "done").then(|| s("1234 analyzed, 2 failed")),
    }
}

fn catalog() -> CatalogInfo {
    CatalogInfo {
        path: s(r"C:\Projects\assetarium-catalog"),
        generation: 42,
        packs: vec![pack()],
        assets: 1234,
        warnings: vec![],
    }
}

fn pf(rel: &str, size: u64) -> PackFile {
    PackFile {
        rel: s(rel),
        pack_path: assetarium_app::protocol::pack_path("dungeon", rel),
        size,
        alias: None,
    }
}

/// An OBJ viewer whose MTL names `WOODTE~1.PNG` (contract v5 §19.26.8): the alias entry carries
/// the resolved file's `rel`, `packPath` and `size`.
fn viewer_obj() -> ViewerSource {
    ViewerSource {
        kind: s("model"),
        format: Some(s("obj")),
        main: Some(pf("Dungeon Pack/obj/crate.obj", 4096)),
        files: vec![
            pf("Dungeon Pack/obj/crate.mtl", 256),
            PackFile {
                alias: Some(s("dungeon pack/obj/woodte~1.png")),
                ..pf("Dungeon Pack/obj/WoodTexture.png", 32_768)
            },
        ],
        rig: None,
        clips: vec![],
        width: None,
        height: None,
        grid: None,
        duration_ms: None,
        problem: None,
        view: None,
    }
}

fn grid() -> SheetGridDto {
    SheetGridDto {
        tile_w: 16,
        tile_h: 16,
        cols: 8,
        rows: 4,
        margin: 0,
        spacing: 1,
        confidence: 0.95,
        method: s("name"),
        frames: vec![(s("floor_01"), 0, 0, 16, 16), (s("wall_01"), 17, 0, 16, 16)],
    }
}

fn viewer_model() -> ViewerSource {
    ViewerSource {
        kind: s("model"),
        format: Some(s("gltf")),
        main: Some(pf("Dungeon Pack/gltf/chest.gltf", 2048)),
        files: vec![
            pf("Dungeon Pack/gltf/chest.bin", 18_432),
            pf("Dungeon Pack/gltf/dungeon_texture.png", 65_536),
        ],
        rig: Some(s("rig:3f9a0c21")),
        clips: vec![s("Open_Lid"), s("Close_Lid")],
        width: None,
        height: None,
        grid: None,
        duration_ms: None,
        problem: None,
        view: None,
    }
}

fn viewers() -> Vec<ViewerSource> {
    let none = ViewerSource {
        kind: s("none"),
        format: None,
        main: None,
        files: vec![],
        rig: None,
        clips: vec![],
        width: None,
        height: None,
        grid: None,
        duration_ms: None,
        problem: Some(s(
            "tombstoned: the asset has no files in the current release",
        )),
        view: None,
    };
    vec![
        viewer_model(),
        ViewerSource {
            kind: s("sheet"),
            format: Some(s("png")),
            main: Some(pf("Dungeon Pack/Sprites/tiles_16x16.png", 4096)),
            width: Some(135),
            height: Some(67),
            grid: Some(grid()),
            ..none.clone()
        }
        .with_problem(None),
        ViewerSource {
            kind: s("audio"),
            format: Some(s("ogg")),
            main: Some(pf("Dungeon Pack/Audio/door_open.ogg", 30_000)),
            duration_ms: Some(1250),
            ..none.clone()
        }
        .with_problem(None),
        ViewerSource {
            kind: s("raster"),
            view: Some(raster_view()),
            ..none.clone()
        }
        .with_problem(None),
        // Contract v5 §19.26.5 / §19.26.8 (WP-76F).
        ViewerSource {
            kind: s("raster"),
            view: Some(raster_view_swf()),
            ..none.clone()
        }
        .with_problem(None),
        viewer_obj(),
        none,
    ]
}

trait WithProblem {
    fn with_problem(self, p: Option<String>) -> Self;
}
impl WithProblem for ViewerSource {
    fn with_problem(mut self, p: Option<String>) -> Self {
        self.problem = p;
        self
    }
}

fn detail() -> AssetDetail {
    let mut companions = BTreeMap::new();
    companions.insert(
        s("gltf"),
        vec![
            CompanionDto {
                path: s("Dungeon Pack/gltf/chest.bin"),
                via: s("gltf-buffer"),
            },
            CompanionDto {
                path: s("Dungeon Pack/gltf/dungeon_texture.png"),
                via: s("gltf-image"),
            },
        ],
    );
    let mut facets = BTreeMap::new();
    facets.insert(s("theme"), vec![s("dungeon")]);
    facets.insert(s("tile_size"), vec![s("16")]);
    AssetDetail {
        id: s(CHEST),
        handle: s("dungeon/dungeon-pack/chest"),
        redirected_from: None,
        name: s("chest"),
        kind: s("prop"),
        media: s("model"),
        category: Some(s("container")),
        pack: s("dungeon"),
        subpack: Some(s("dungeon-pack")),
        license: Some(s("CC0-1.0")),
        status: s("active"),
        first_seen: s("1.0.0"),
        last_seen: s("1.0.0"),
        changed_in: None,
        reps: vec![
            RepDto {
                format: s("gltf"),
                path: s("Dungeon Pack/gltf/chest.gltf"),
                size: Some(2048),
                hash: format!("b3:{}", "a".repeat(64)),
            },
            RepDto {
                format: s("obj"),
                path: s("Dungeon Pack/obj/chest.obj"),
                size: Some(1024),
                hash: format!("b3:{}", "b".repeat(64)),
            },
        ],
        companions,
        companions_truncated: false,
        tags: vec![
            TagDto {
                tag: s("chest"),
                source: s("rules"),
                confidence: None,
                provisional: false,
            },
            TagDto {
                tag: s("treasure"),
                source: s("llm"),
                confidence: Some(0.82),
                provisional: true,
            },
        ],
        facets,
        kits: vec![KitMembership {
            kit: s("dungeon-props"),
            role: s("member"),
        }],
        analysis: None,
        rig: None,
    }
}

/// Rigs as §19.24.2 describes KayKit's (Mannequin_Medium lacks the two hand slots).
const RIG_MEDIUM: &str = "rig:5c1e07b2";
const RIG_LARGE: &str = "rig:aa3d41f0";

fn rig_matches() -> Vec<RigMatch> {
    vec![
        RigMatch {
            signature: s(RIG_MEDIUM),
            relation: s("exact"),
            joints: 21,
            assets: 1,
            animations: 0,
            missing_here: vec![],
            missing_there: vec![],
            missing_truncated: false,
        },
        RigMatch {
            signature: s(RIG_LARGE),
            relation: s("compatible"),
            joints: 23,
            assets: 99,
            animations: 97,
            missing_here: vec![s("handslot.l"), s("handslot.r")],
            missing_there: vec![],
            missing_truncated: false,
        },
    ]
}

fn rig_summary() -> RigSummary {
    RigSummary {
        signature: s(RIG_MEDIUM),
        joints: 21,
        complete: true,
        matches: rig_matches(),
        matches_truncated: false,
    }
}

/// The rigged model of the KayKit example (detail with `rig`, §19.24.2).
fn detail_rigged() -> AssetDetail {
    AssetDetail {
        id: s("ast_2MNQ5V7W"),
        handle: s("adventurers/characters/mannequin-medium"),
        name: s("Mannequin_Medium"),
        kind: s("character"),
        subpack: Some(s("characters")),
        category: None,
        reps: vec![RepDto {
            format: s("glb"),
            path: s("Characters/glb/Mannequin_Medium.glb"),
            size: Some(412_000),
            hash: format!("b3:{}", "c".repeat(64)),
        }],
        companions: BTreeMap::new(),
        tags: vec![],
        facets: BTreeMap::new(),
        kits: vec![],
        rig: Some(rig_summary()),
        ..detail()
    }
}

fn license_candidates() -> Vec<LicenseCandidate> {
    vec![
        LicenseCandidate {
            path: s("License.txt"),
            bytes: 1_204,
            kind: s("license"),
            suggested: Some(s("CC0-1.0")),
            evidence: Some(s(
                "creative commons zero, cc0 ... https://creativecommons.org/publicdomain/zero/1.0/",
            )),
            duplicates: 0,
        },
        LicenseCandidate {
            path: s("Docs/License.pdf"),
            bytes: 48_000,
            kind: s("pdf"),
            suggested: None,
            evidence: None,
            duplicates: 0,
        },
    ]
}

fn license_detections() -> Vec<LicenseDetection> {
    vec![
        LicenseDetection {
            candidates: license_candidates(),
            suggested: Some(s("CC0-1.0")),
            suggested_file: Some(s("License.txt")),
            ambiguous: false,
            complete: true,
        },
        LicenseDetection {
            candidates: vec![
                LicenseCandidate {
                    path: s("LICENSE"),
                    bytes: 120,
                    kind: s("license"),
                    suggested: Some(s("CC0-1.0")),
                    evidence: Some(s("cc0")),
                    duplicates: 0,
                },
                LicenseCandidate {
                    path: s("Art/LICENSE-art.txt"),
                    bytes: 300,
                    kind: s("license"),
                    suggested: Some(s("CC-BY-4.0")),
                    evidence: Some(s("attribution 4.0 international")),
                    duplicates: 0,
                },
            ],
            suggested: None,
            suggested_file: None,
            ambiguous: true,
            complete: true,
        },
    ]
}

fn license_before() -> LicenseInfo {
    LicenseInfo {
        id: s("CC0-1.0"),
        file: None,
        commit_to_repo: s("forbidden"),
        detected: None,
    }
}

fn license_after() -> LicenseInfo {
    LicenseInfo {
        id: s("CC0-1.0"),
        file: Some(s("License.txt")),
        commit_to_repo: s("allowed"),
        detected: Some(s("2026-12-21")),
    }
}

fn license_spec() -> LicenseSpec {
    LicenseSpec {
        id: s("CC0-1.0"),
        file: Some(s("License.txt")),
        commit_to_repo: Some(s("allowed")),
    }
}

fn raster_view() -> RasterViewDto {
    RasterViewDto {
        sizes: asset_render_view_sizes(),
        version: s("9c41e2d07a3b"),
        width: Some(128),
        height: Some(96),
        timeline: None,
    }
}

/// An SWF with 10 frames at 24 fps (contract v5 §19.26.5): every frame is sampled.
fn timeline() -> TimelineDto {
    TimelineDto {
        frames: 10,
        frame_rate: 24.0,
        sample: (1..=10).collect(),
        sizes: vec![512, 1024],
    }
}

fn raster_view_swf() -> RasterViewDto {
    RasterViewDto {
        sizes: asset_render_view_sizes(),
        version: s("5be07d3a19c4"),
        width: Some(550),
        height: Some(400),
        timeline: Some(timeline()),
    }
}

/// `asset_render::VIEW_SIZES`, written out (the app crate does not depend on asset-render).
fn asset_render_view_sizes() -> Vec<u32> {
    vec![1024, 2048]
}

/// Facts as the analyzers store them (snake_case), converted the way `get_asset_view` does.
fn analysis() -> AssetAnalysis {
    AssetAnalysis {
        reps: vec![RepAnalysis {
            format: s("gltf"),
            path: s("Dungeon Pack/gltf/chest.gltf"),
            analyzer: s("gltf"),
            status: s("ok"),
            reason: None,
            facts: camel_keys(json!({
                "index": {"rig": "rig:3f9a0c21", "clips": 2, "triangles": 412},
                "facts": {"container": "gltf", "meshes": 2, "primitives": 2, "vertices": 380,
                          "triangles": 412, "bounds": [[-0.5, 0.0, -0.4], [0.5, 0.8, 0.4]],
                          "materials": ["dungeon_texture"],
                          "textures": [{"uri": "dungeon_texture.png", "embedded": false, "found": true}],
                          "skins": 1, "joints": ["Root", "Lid"],
                          "clips": [{"name": "Open_Lid", "duration_s": 0.5, "channels": 2},
                                    {"name": "Close_Lid", "duration_s": 0.5, "channels": 2}],
                          "morph_targets": 0, "vertex_colours": false,
                          "extensions_used": [], "warnings": []}
            })),
        }],
        truncated: false,
    }
}

fn card(row: u32, id: &str, name: &str, kind: &str, media: &str) -> AssetCard {
    AssetCard {
        row,
        id: s(id),
        handle: format!("dungeon/dungeon-pack/{name}"),
        name: s(name),
        kind: s(kind),
        media: s(media),
        pack: s("dungeon"),
        subpack: Some(s("dungeon-pack")),
        category: (media == "model").then(|| s("container")),
        tags: vec![s("dungeon")],
        formats: if media == "model" {
            vec![s("gltf"), s("obj")]
        } else {
            vec![s("png")]
        },
        status: s("active"),
        rigged: media == "model",
        animated: false,
        thumb_version: if row == 0 { s("3fa2c9e01b7d") } else { s("") },
        match_field: (row == 0).then(|| s("filename")),
    }
}

fn fixtures() -> Vec<(&'static str, serde_json::Value)> {
    let v = |x: serde_json::Result<serde_json::Value>| x.unwrap();
    let to = |x: &dyn erased::Ser| v(x.value());
    let settings = Settings::default();
    let state = AppState {
        version: s("0.1.0"),
        platform: s("windows"),
        catalog: Some(catalog()),
        setup_needed: false,
        setup_problem: None,
        settings: settings.clone(),
        jobs: vec![
            job("analyze", "running", 120, 1234),
            job("thumbs", "idle", 0, 0),
        ],
        hidden_formats: vec![s("url"), s("xml")],
    };
    let setup = AppState {
        catalog: None,
        setup_needed: true,
        jobs: vec![job("analyze", "idle", 0, 0), job("thumbs", "idle", 0, 0)],
        ..state.clone()
    };
    let filters = FilterSpec {
        packs: vec![s("dungeon")],
        kinds: vec![s("prop")],
        tags: vec![s("chest")],
        formats: vec![s("gltf")],
        rigged: Some(true),
        tile_size: Some(16),
        folder: Some(s("Dungeon Pack/gltf")),
        facets: vec![[s("theme"), s("dungeon")]],
        status: Some(s("active")),
        ..FilterSpec::default()
    };
    let query = SearchQuery {
        query: s("chest kind:prop"),
        filters: filters.clone(),
    };
    let facets = FacetCountsDto {
        generation: 42,
        total: 2,
        groups: vec![
            FacetGroup {
                name: s("pack"),
                values: vec![FacetValue {
                    value: s("dungeon"),
                    count: 2,
                }],
                other: 0,
            },
            FacetGroup {
                name: s("tile_size"),
                values: vec![FacetValue {
                    value: s("16"),
                    count: 1,
                }],
                other: 0,
            },
        ],
        hidden_formats: vec![s("url"), s("xml")],
        hidden_excluded: 3,
    };
    let cards = CardsResponse {
        generation: 42,
        cards: vec![
            card(0, CHEST, "chest", "prop", "model"),
            card(1, TILES, "tiles_16x16", "sheet", "image"),
        ],
    };
    let view = AssetView {
        detail: detail(),
        analysis: Some(analysis()),
        viewer: viewer_model(),
        formats: vec![s("gltf"), s("obj")],
        available: true,
    };
    let related = RelatedResponse {
        id: s("ast_2MNQ5V7W"),
        mode: s("rig"),
        total: 1,
        related: vec![RelatedAsset {
            hit: AssetHit {
                id: s(RUN),
                handle: s("dungeon/animations/run"),
                name: s("Run"),
                kind: s("animation"),
                media: s("model"),
                pack: s("dungeon"),
                subpack: Some(s("animations")),
                category: None,
                tags: vec![],
                formats: vec![s("glb")],
                status: s("active"),
                matched: Some(MatchDto {
                    field: s("filename"),
                    snippet: s("Run"),
                }),
            },
            why: s("rig compatible: missing here handslot.l, handslot.r"),
            rig: Some(rig_matches()[1].clone()),
        }],
    };
    let clips = vec![ClipSource {
        asset_id: s(RUN),
        name: s("Run"),
        format: s("glb"),
        main: pf("Animations/Rig_Medium_Run.glb", 50_000),
        files: vec![],
        clips: vec![s("Run"), s("Run_Fast")],
        relation: s("compatible"),
        missing_on_model: vec![s("handslot.l"), s("handslot.r")],
    }];
    let sync = SyncResult {
        written: vec![WrittenFile {
            dest: s("assets/vendor/dungeon/Dungeon Pack/gltf/chest.gltf"),
            hash: format!("b3:{}", "a".repeat(64)),
        }],
        skipped: vec![SkippedAsset {
            id: s("ast_ZZZZZZZZ"),
            reason: s("not found"),
        }],
        removed: vec![],
        kept: vec![KeptFile {
            dest: s("assets/vendor/dungeon/readme.txt"),
            reason: s("edited by hand"),
        }],
        lock_updated: true,
        dry_run: false,
        warnings: vec![],
    };
    let tag_req = TagRequest {
        ids: vec![s(CHEST)],
        add: vec![s("treasure")],
        remove: vec![s("box")],
        category: Some(s("container")),
        kind: None,
        facets: vec![s("theme=dungeon")],
        note: Some(s("reviewed in the app")),
        reviewed: true,
    };
    let tag_res = TagResult {
        updated: vec![TaggedAsset {
            id: s(CHEST),
            tags: vec![s("chest"), s("treasure")],
            category: Some(s("container")),
        }],
        files: vec![s("packs/dungeon/tags.yaml")],
        not_found: vec![],
    };
    let progress = Progress {
        job: s("analyze"),
        stage: s("analyze"),
        pack: Some(s("dungeon")),
        done: 120,
        total: 1234,
    };
    let events = vec![
        AppEvent::CatalogChanged { generation: 43 },
        AppEvent::JobProgress(job("analyze", "done", 1234, 1234)),
    ];
    vec![
        (
            "AppError",
            to(&AppError::new("stale", "the catalog changed; search again")),
        ),
        ("Settings", to(&settings)),
        ("PackDto", to(&vec![pack()])),
        ("CatalogInfo", to(&catalog())),
        ("JobStatus", to(&state.jobs)),
        ("AppState", to(&state)),
        ("AppStateSetup", to(&setup)),
        ("FilterSpec", to(&filters)),
        ("SearchQuery", to(&query)),
        ("FacetCounts", to(&facets)),
        ("FacetGroup", to(&facets.groups)),
        ("AssetCard", to(&cards.cards)),
        ("CardsResponse", to(&cards)),
        (
            "PackFile",
            to(&[viewer_model().files, viewer_obj().files].concat()),
        ),
        ("SheetGrid", to(&grid())),
        ("ViewerSource", to(&viewers())),
        ("AssetDetail", to(&vec![detail(), detail_rigged()])),
        ("AssetAnalysis", to(&analysis())),
        ("AssetView", to(&view)),
        ("RelatedResponse", to(&related)),
        ("ClipSource", to(&clips)),
        (
            "ProjectDto",
            to(&vec![ProjectDto {
                path: s(r"C:\Projects\dungeon-crawler"),
                exists: true,
                engine: Some(s("godot4")),
            }]),
        ),
        (
            "ImportItem",
            to(&vec![ImportItemDto {
                id: s(CHEST),
                format: Some(s("gltf")),
                dest: None,
            }]),
        ),
        ("SyncResult", to(&sync)),
        ("TagRequest", to(&tag_req)),
        ("TagResult", to(&tag_res)),
        ("Progress", to(&progress)),
        ("AppEvent", to(&events)),
        // Contract v5 §19.24 / §19.25 (WP-71/72-F).
        ("RigSummary", to(&rig_summary())),
        ("RigMatch", to(&rig_matches())),
        ("LicenseDetection", to(&license_detections())),
        ("LicenseCandidate", to(&license_candidates())),
        ("LicenseSpec", to(&license_spec())),
        ("LicenseInfo", to(&vec![license_before(), license_after()])),
        (
            "SetLicenseRequest",
            to(&vec![
                SetLicenseRequest {
                    pack: s("kaykit-adventurers"),
                    license: Some(license_spec()),
                },
                SetLicenseRequest {
                    pack: s("kaykit-adventurers"),
                    license: None,
                },
            ]),
        ),
        (
            "SetLicenseResult",
            to(&SetLicenseResult {
                pack: s("kaykit-adventurers"),
                before: Some(license_before()),
                after: Some(license_after()),
                changed: true,
                staged_updates: vec![s("1.1")],
                warnings: vec![s(
                    "staged update 1.1 was staged before this change: stage it again",
                )],
            }),
        ),
        (
            "PackLicenseReport",
            to(&vec![
                PackLicenseReport {
                    pack: s("kaykit-adventurers"),
                    current: None,
                    detection: Some(license_detections()[0].clone()),
                    own: false,
                },
                PackLicenseReport {
                    pack: s("dungeon"),
                    current: Some(license_after()),
                    detection: None,
                    own: false,
                },
            ]),
        ),
        ("RasterView", to(&vec![raster_view(), raster_view_swf()])),
        // Contract v5 §19.26.5 (WP-76F).
        ("Timeline", to(&timeline())),
    ]
}

/// `serde::Serialize` is not object-safe; this is enough of an erased form for the table above.
mod erased {
    pub trait Ser {
        fn value(&self) -> serde_json::Result<serde_json::Value>;
    }
    impl<T: serde::Serialize> Ser for T {
        fn value(&self) -> serde_json::Result<serde_json::Value> {
            serde_json::to_value(self)
        }
    }
}

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../src/api/fixtures")
}

#[test]
fn search_binary_fixture() {
    let bytes = assetarium_app::dto::encode_rows(0x1_0000_0002, &[42, 0, u32::MAX]);
    assert_eq!(std::fs::read(dir().join("search.bin")).unwrap(), bytes);
}

#[test]
fn dto_json_fixtures() {
    let update = std::env::var("ASSETARIUM_UPDATE_FIXTURES").is_ok_and(|v| v == "1");
    let dir = dir();
    if update {
        std::fs::create_dir_all(&dir).unwrap();
    }
    let mut drift = Vec::new();
    let mut names = Vec::new();
    for (name, value) in fixtures() {
        let file = format!("{name}.json");
        names.push(file.clone());
        // Every key is camelCase except inside data-keyed maps (facets, companions).
        check_camel(&value, name, false);
        let text = serde_json::to_string_pretty(&value).unwrap() + "\n";
        let path = dir.join(&file);
        if update {
            std::fs::write(&path, &text).unwrap();
        } else if std::fs::read_to_string(&path)
            .ok()
            .map(|s| s.replace("\r\n", "\n"))
            .as_deref()
            != Some(text.as_str())
        {
            drift.push(file);
        }
    }
    let extra: Vec<String> = std::fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| n.ends_with(".json") && !names.contains(n))
                .collect()
        })
        .unwrap_or_default();
    assert!(
        drift.is_empty() && extra.is_empty(),
        "src/api/fixtures drifted from dto.rs (changed: {drift:?}, unknown: {extra:?}); \
         a DTO change is a contract change: rerun with ASSETARIUM_UPDATE_FIXTURES=1 and commit"
    );
}

fn check_camel(v: &serde_json::Value, path: &str, data_keys: bool) {
    match v {
        serde_json::Value::Object(m) => {
            for (k, x) in m {
                if !data_keys {
                    assert!(
                        !k.contains('_') || k.starts_with('$'),
                        "{path}.{k} is not camelCase"
                    );
                }
                let data = k == "facets" || k == "companions";
                check_camel(x, &format!("{path}.{k}"), data);
            }
        }
        serde_json::Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                check_camel(x, &format!("{path}[{i}]"), false);
            }
        }
        _ => {}
    }
}
