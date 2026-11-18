//! WP-32 fixtures: a synthetic three-sub-pack folder (text glTF/OBJ/MTL files, 1-pixel PNGs, a
//! `.url` and a root license), listings of it in all three formats, a fixture project, and the
//! helpers the update tests share. Everything is written from constants, so hashes never depend on
//! how the repository was checked out, and nothing comes from a real asset folder (I5).
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use asset_catalog::config::{Config, Flags};
use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::update::apply::current_inputs;
use asset_catalog::update::report::{
    AttentionItem, ReportInputs, ReportKind, ReportSource, UpdateReport, REPORT_FORMAT,
};
use asset_catalog::update::stage::{
    self, ReleaseInput, StageEnv, StageOutcome, StageRequest, Staged, STAGED_LEDGER,
    STAGED_MANIFEST, STAGED_REPORT,
};
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use asset_core::index::build::{packs_dir, LEDGER_NAME};
use asset_core::ledger::reconcile::{AssetCounts, FileCounts};
use asset_core::ledger::write::{manifest_path, LedgerSnapshot};
use asset_core::ledger::{Ledger, LedgerStatus};
use asset_core::manifest::Manifest;
use asset_core::scan::{self, ScanOptions};
use asset_core::types::{PackId, ReleaseVersion};

pub const CLOCK: &str = "2026-01-01T00:00:00Z";
pub const PACK: &str = "fixture";

/// A valid 1x1 PNG (67 bytes) followed by `name` after IEND: decoders stop at IEND, and every
/// file gets distinct bytes.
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

/// (pack-relative path, bytes). Ten models in Alpha (so a 3-of-10 tombstone is 30%), a model with
/// two formats and a texture in Beta, a lamp and a palette in Gamma, a root license and a `.url`.
pub fn fixture_files() -> Vec<(String, Vec<u8>)> {
    let mut v: Vec<(String, Vec<u8>)> = Vec::new();
    for i in 0..10 {
        let stem = format!("alpha_{i:02}");
        let image = (i == 0).then_some("alpha_tex.png");
        v.push((
            format!("Alpha Pack 1.0/gltf/{stem}.gltf"),
            gltf(&format!("{stem}.bin"), image).into_bytes(),
        ));
        v.push((
            format!("Alpha Pack 1.0/gltf/{stem}.bin"),
            format!("BIN-{stem}").into_bytes(),
        ));
    }
    v.push(("Alpha Pack 1.0/gltf/alpha_tex.png".into(), png("alpha_tex")));
    v.push(("Gamma Pack 1.0/Textures/palette.png".into(), png("palette")));
    v.push((
        "Beta Pack 1.0/gltf/chair.gltf".into(),
        gltf("chair.bin", None).into_bytes(),
    ));
    v.push(("Beta Pack 1.0/gltf/chair.bin".into(), b"BIN-chair".to_vec()));
    v.push((
        "Beta Pack 1.0/obj/chair.obj".into(),
        b"mtllib chair.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n".to_vec(),
    ));
    v.push((
        "Beta Pack 1.0/obj/chair.mtl".into(),
        b"newmtl chair\nmap_Kd chair_tex.png\n".to_vec(),
    ));
    v.push(("Beta Pack 1.0/obj/chair_tex.png".into(), png("chair_tex")));
    v.push((
        "Beta Pack 1.0/obj/table.obj".into(),
        b"v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n".to_vec(),
    ));
    v.push((
        "Gamma Pack 1.0/gltf/lamp.gltf".into(),
        gltf("lamp.bin", None).into_bytes(),
    ));
    v.push(("Gamma Pack 1.0/gltf/lamp.bin".into(), b"BIN-lamp".to_vec()));
    v.push((
        "Gamma Pack 1.0/Docs/notes.txt".into(),
        b"Notes for the lamp pack.\n".to_vec(),
    ));
    v.push(("License.txt".into(), b"Test license text.\n".to_vec()));
    v.push((
        "Discord Server.url".into(),
        b"[InternetShortcut]\nURL=https://example.invalid/\n".to_vec(),
    ));
    v
}

pub fn write_files(root: &Path, files: &[(String, Vec<u8>)]) {
    for (rel, bytes) in files {
        let p = root.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
}

pub fn write_fixture(root: &Path) {
    write_files(root, &fixture_files());
}

/// Copy a folder tree (the "v2 = a copy of v1, then renamed, edited, deleted" recipe).
pub fn copy_tree(from: &Path, to: &Path) {
    for e in walkdir_files(from) {
        let rel = e.strip_prefix(from).unwrap();
        let dst = to.join(rel);
        fs::create_dir_all(dst.parent().unwrap()).unwrap();
        fs::copy(&e, dst).unwrap();
    }
}

pub fn walkdir_files(root: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            if p.is_dir() {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

/// A test machine: a temporary catalog, data folder and index, resolved without the environment.
pub struct Env {
    pub tmp: tempfile::TempDir,
    pub cfg: Config,
}

impl Env {
    pub fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().canonicalize().unwrap();
        let flags = Flags {
            catalog: Some(t.join("catalog")),
            index: Some(t.join("data/index.sqlite3")),
            roots: Some(t.join("data/roots.toml")),
        };
        let cfg = Config::resolve_with(&flags, &t.join("data"), &|_| None).unwrap();
        Env { tmp, cfg }
    }

    pub fn root(&self) -> PathBuf {
        self.tmp.path().canonicalize().unwrap()
    }

    pub fn dir(&self, name: &str) -> PathBuf {
        let p = self.root().join(name);
        fs::create_dir_all(&p).unwrap();
        p
    }

    pub fn catalog(&self) -> PathBuf {
        self.cfg.catalog().unwrap().to_path_buf()
    }

    pub fn pack_dir(&self, pack: &str) -> PathBuf {
        packs_dir(&self.catalog()).join(pack)
    }

    /// `pack add --from DIR` of the fixture as release `1.0.0` of `PACK`.
    pub fn add_fixture(&self, seed: u64) -> PathBuf {
        let src = self.dir("src/v1");
        write_fixture(&src);
        self.add_folder(PACK, &src, "1.0.0", seed, false);
        src
    }

    pub fn add_folder(&self, pack: &str, src: &Path, version: &str, seed: u64, sha256: bool) {
        ingest::pack_add_with(
            &self.cfg,
            &PackAddRequest {
                pack: pack.parse().unwrap(),
                from: src.to_path_buf(),
                version: version.parse().unwrap(),
                title: Some("Fixture".into()),
                publisher: None,
                license: Some("CC0-1.0".into()),
                rules: None,
                sha256,
                ignore: vec!["*.url".into()],
            },
            &FixedClock(CLOCK.into()),
            &mut IdMinter::seeded(seed),
        )
        .unwrap();
    }

    pub fn ledger(&self, pack: &str) -> LedgerSnapshot {
        Ledger::read_snapshot(&self.pack_dir(pack).join(LEDGER_NAME)).unwrap()
    }

    pub fn manifest(&self, pack: &str, version: &str) -> Manifest {
        Manifest::read(&manifest_path(
            &self.pack_dir(pack),
            &version.parse::<ReleaseVersion>().unwrap(),
        ))
        .unwrap()
    }

    /// Real staging from a folder (needs WP-31's reconcile and sub-pack identity).
    pub fn stage_folder(&self, version: &str, dir: &Path, seed: u64) -> Staged {
        match self.stage_folder_with(version, dir, seed, None, None) {
            StageOutcome::Staged(s) => *s,
            StageOutcome::Incomplete(p) => panic!("incomplete: {p:?}"),
        }
    }

    pub fn stage_folder_with(
        &self,
        version: &str,
        dir: &Path,
        seed: u64,
        seq: Option<u64>,
        budget: Option<std::time::Duration>,
    ) -> StageOutcome {
        self.try_stage_folder(version, dir, seed, seq, budget)
            .unwrap()
    }

    pub fn try_stage_folder(
        &self,
        version: &str,
        dir: &Path,
        seed: u64,
        seq: Option<u64>,
        budget: Option<std::time::Duration>,
    ) -> Result<StageOutcome, asset_catalog::CatalogError> {
        let clock = FixedClock(CLOCK.into());
        let mut minter = IdMinter::seeded(seed);
        stage::stage_update(
            &self.cfg,
            StageRequest {
                pack: PACK.parse().unwrap(),
                version: version.parse().unwrap(),
                seq,
                input: ReleaseInput::Folder {
                    dir: dir.to_path_buf(),
                    budget,
                    rescan: false,
                },
            },
            StageEnv {
                clock: &clock,
                minter: &mut minter,
            },
        )
    }

    /// Stage without reconcile: the next ledger is the committed one with its header advanced and
    /// `mutate` applied; the next manifest is a scan of `dir` with the committed sub-pack map.
    /// Everything `apply` checks (inputs, gate, IDs, commit) sees a normal staged update.
    pub fn fake_stage(
        &self,
        version: &str,
        dir: &Path,
        mutate: impl FnOnce(&mut Ledger),
    ) -> Staged {
        let pack: PackId = PACK.parse().unwrap();
        let version: ReleaseVersion = version.parse().unwrap();
        let snap = self.ledger(PACK);
        let prev_manifest = self.manifest(PACK, snap.ledger.header.release.as_str());
        let opts = ScanOptions::default();
        let clock = FixedClock(CLOCK.into());
        let scanned = scan::scan(
            dir,
            &ScanOptions {
                ignore: vec!["*.url".into()],
                ..opts.clone()
            },
            &clock,
        )
        .unwrap();
        let seq = u64::from(snap.ledger.header.seq) + 1;
        let manifest = Manifest::from_scan(
            pack.clone(),
            version.clone(),
            seq,
            &scanned,
            &opts,
            Some(prev_manifest.header.subpacks.clone()),
        );
        let mut next = snap.ledger.clone();
        next.header.release = version.clone();
        next.header.seq = u32::try_from(seq).unwrap();
        next.header.prev = Some(snap.hash);
        next.header.created = CLOCK.to_owned();
        // The staged ledger must describe the staged manifest (WP-33 M2): carry each file's new
        // hash, as reconcile does, before the test's own mutation.
        for e in next.entries.iter_mut() {
            let fix = |p: &str, h: &mut asset_core::types::ContentHash| {
                if let Some(m) = p.parse().ok().and_then(|r| manifest.get(&r)) {
                    match (*h, m.blake3, m.sha256) {
                        (asset_core::types::ContentHash::B3(_), Some(b), _) => {
                            *h = asset_core::types::ContentHash::B3(b)
                        }
                        (asset_core::types::ContentHash::Sha256(_), _, Some(s)) => {
                            *h = asset_core::types::ContentHash::Sha256(s)
                        }
                        _ => {}
                    }
                }
            };
            for f in e.reps.values_mut() {
                fix(&f.p.clone(), &mut f.h);
            }
            for c in e.companions.values_mut().flatten() {
                fix(&c.p.clone(), &mut c.h);
            }
        }
        mutate(&mut next);
        next.recount();

        let sdir = stage::staging_dir(&self.cfg, &pack, &version);
        fs::create_dir_all(&sdir).unwrap();
        fs::write(
            sdir.join(STAGED_MANIFEST),
            manifest.to_bytes(&clock).unwrap(),
        )
        .unwrap();
        fs::write(sdir.join(STAGED_LEDGER), next.to_bytes()).unwrap();
        let from = snap.ledger.header.release.clone();
        let inputs = current_inputs(&self.cfg, &pack, &from, &sdir).unwrap();
        let report = fake_report(&pack, &from, &version, seq, inputs, &next);
        fs::write(sdir.join(STAGED_REPORT), report.to_bytes()).unwrap();
        Staged { dir: sdir, report }
    }
}

pub fn fake_report(
    pack: &PackId,
    from: &ReleaseVersion,
    to: &ReleaseVersion,
    seq: u64,
    inputs: ReportInputs,
    next: &Ledger,
) -> UpdateReport {
    UpdateReport {
        report: REPORT_FORMAT,
        kind: ReportKind::Update,
        pack: pack.to_string(),
        from: from.to_string(),
        to: to.to_string(),
        seq,
        source: ReportSource {
            kind: "folder".into(),
            path: "/fixture/source".into(),
        },
        inputs,
        files: Default::default(),
        assets: AssetCounts {
            tombstoned: next
                .entries
                .iter()
                .filter(|e| e.status == LedgerStatus::Tombstoned)
                .count(),
            ..Default::default()
        },
        subpacks: Vec::new(),
        reclassify: Vec::new(),
        impact: Vec::new(),
        attention: Vec::<AttentionItem>::new(),
    }
}

/// The unused-import guard for helpers other test files may not call.
pub fn _counts() -> FileCounts {
    FileCounts::default()
}

/// Names of the sub-pack folders of the fixture.
pub const SUBPACK_FOLDERS: [&str; 3] = ["Alpha Pack 1.0", "Beta Pack 1.0", "Gamma Pack 1.0"];

/// Listings of a folder in the three formats (hash values from `scan`, SHA-256 on).
pub fn listing_text(root: &Path, format: &str, with_blake3: bool) -> String {
    let clock = FixedClock(CLOCK.into());
    let scanned = scan::scan(
        root,
        &ScanOptions {
            sha256: true,
            ignore: vec![],
        },
        &clock,
    )
    .unwrap();
    let mut out = String::new();
    match format {
        "assetarium" => {
            let m = Manifest::from_scan(
                "listed".parse().unwrap(),
                "9".parse().unwrap(),
                9,
                &scanned,
                &ScanOptions {
                    sha256: true,
                    ignore: vec![],
                },
                None,
            );
            return String::from_utf8(m.to_bytes(&clock).unwrap()).unwrap();
        }
        "okf" => {
            for f in &scanned.files {
                let ext = f
                    .path
                    .ext_lower()
                    .map(|e| format!(".{e}"))
                    .unwrap_or_default();
                out.push_str(&format!(
                    "{{\"extension\": \"{ext}\", \"manifest\": \"sources/manifests/x.yaml\", \"path\": \"{}\", \"sha256\": \"{}\", \"size_bytes\": {}, \"source_id\": \"doc:x\"}}\n",
                    f.path,
                    f.sha256.unwrap().to_hex(),
                    f.size
                ));
            }
        }
        "hashlist" => {
            for f in &scanned.files {
                let b3 = if with_blake3 {
                    format!(", \"blake3\": \"{}\"", f.blake3.to_hex())
                } else {
                    String::new()
                };
                out.push_str(&format!(
                    "{{\"path\": \"{}\", \"size\": {}, \"sha256\": \"{}\"{b3}, \"read_ns\": 12}}\n",
                    f.path,
                    f.size,
                    f.sha256.unwrap().to_hex(),
                ));
            }
        }
        other => panic!("unknown format {other}"),
    }
    out
}

/// A fixture project: `assets.toml` (written through the project module) and an `assets.lock`
/// that locks `locked` = (asset ID, format).
pub fn write_project(dir: &Path, pack: &str, release: &str, locked: &[(&str, &str)]) {
    fs::create_dir_all(dir).unwrap();
    fs::write(dir.join("project.godot"), "config_version=5\n").unwrap();
    asset_catalog::project::toml::create(&dir.join("assets.toml"), "godot4").unwrap();
    let mut lock = String::from("assetarium = 1\n");
    for (id, format) in locked {
        lock.push_str(&format!(
            "\n[[asset]]\nselector = \"{id}\"\nid = \"{id}\"\npack = \"{pack}\"\nrelease = \"{release}\"\nformat = \"{format}\"\nfiles = [\n  {{ role = \"rep\", src = \"A/x.{format}\", dest = \"assets/vendor/{pack}/A/x.{format}\", h = \"b3:{}\", size = 1 }},\n]\n",
            "0".repeat(64)
        ));
    }
    fs::write(dir.join("assets.lock"), lock).unwrap();
}
