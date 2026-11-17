//! Shared synthetic-catalog writer for the WP-17 tests and the 250k bench. Writes catalog files
//! (pack.yaml, manifest, ledger) directly; no asset files exist anywhere and every name is made up.
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use asset_core::clock::FixedClock;
use asset_core::ledger::{
    LedgerCompanion, LedgerEntry, LedgerFile, LedgerHeader, LedgerStatus, LEDGER_FORMAT,
};
use asset_core::manifest::{kind_key, Manifest, ManifestEntry, ManifestHeader, MANIFEST_FORMAT};
use asset_core::types::{BlobHash, ContentHash};
use asset_core::RelPath;

const CROCKFORD: &[u8; 32] = b"0123456789abcdefghjkmnpqrstvwxyz";

#[derive(Clone, Debug)]
pub enum Kind {
    /// fbx + gltf representations, a `.bin` (via ref) for the gltf and a texture (via sibling) for the fbx.
    Model,
    /// A single `.png` standalone asset in `dir` below the folder.
    Image { dir: String },
    /// Ledger entry only (status tombstoned), no files.
    Tombstone,
}

#[derive(Clone, Debug)]
pub struct Group {
    pub folder: String,
    /// Logical stem; also the file stem on disk (may be NFD).
    pub name: String,
    pub kind: Kind,
    /// Handle name override (default: the name with characters outside `[a-z0-9_.-]` replaced by `-`).
    pub handle: Option<String>,
    pub old_handles: Vec<String>,
    pub rig: Option<String>,
}

impl Group {
    pub fn model(folder: &str, name: &str) -> Self {
        Self::new(folder, name, Kind::Model)
    }
    pub fn image(folder: &str, dir: &str, name: &str) -> Self {
        Self::new(folder, name, Kind::Image { dir: dir.into() })
    }
    pub fn tombstone(folder: &str, name: &str) -> Self {
        Self::new(folder, name, Kind::Tombstone)
    }
    fn new(folder: &str, name: &str, kind: Kind) -> Self {
        Self {
            folder: folder.into(),
            name: name.into(),
            kind,
            handle: None,
            old_handles: vec![],
            rig: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PackSpec {
    pub slug: String,
    pub title: String,
    pub version: String,
    pub seq: u32,
    /// Changes every file hash of the pack.
    pub rev: u32,
    /// (folder, subpack slug, alias, title)
    pub subpacks: Vec<(String, String, String, Option<String>)>,
    pub groups: Vec<Group>,
    pub license: Option<String>,
}

impl PackSpec {
    pub fn new(slug: &str, title: &str) -> Self {
        Self {
            slug: slug.into(),
            title: title.into(),
            version: "1.0.0".into(),
            seq: 1,
            rev: 0,
            subpacks: vec![],
            groups: vec![],
            license: Some("CC0-1.0".into()),
        }
    }
    pub fn subpack(mut self, folder: &str, slug: &str, alias: &str, title: Option<&str>) -> Self {
        self.subpacks.push((
            folder.into(),
            slug.into(),
            alias.into(),
            title.map(Into::into),
        ));
        self
    }
    pub fn group(mut self, g: Group) -> Self {
        self.groups.push(g);
        self
    }
}

/// What a written pack contains, for assertions.
#[derive(Clone, Debug, Default)]
pub struct Written {
    pub assets: Vec<WrittenAsset>,
    pub files: usize,
}

#[derive(Clone, Debug)]
pub struct WrittenAsset {
    pub id: String,
    pub handle: String,
    pub name: String,
    pub gltf: Option<(String, BlobHash)>,
}

pub fn catalog_pack_dir(catalog: &Path, slug: &str) -> PathBuf {
    catalog.join("packs").join(slug)
}

pub fn asset_id(pack: &str, folder: &str, name: &str) -> String {
    let h = blake3::hash(format!("{pack}|{folder}|{name}").as_bytes());
    let mut n: u64 = 0;
    for b in &h.as_bytes()[..5] {
        n = (n << 8) | u64::from(*b);
    }
    let mut s = String::from("ast_");
    for i in (0..8).rev() {
        s.push(CROCKFORD[((n >> (i * 5)) & 31) as usize] as char);
    }
    s
}

fn handle_name(g: &Group) -> String {
    g.handle.clone().unwrap_or_else(|| {
        g.name
            .to_lowercase()
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                    c
                } else {
                    '-'
                }
            })
            .collect()
    })
}

fn file_hash(spec: &PackSpec, path: &str) -> BlobHash {
    BlobHash::of(format!("{}|{}|{}", spec.slug, path, spec.rev).as_bytes())
}

fn size_of(path: &str) -> u64 {
    100 + (path.len() as u64 * 37) % 9000
}

/// Write `pack.yaml`, the manifest `releases/<version>.manifest.ndjson` and `assets.ndjson`.
pub fn write_pack(catalog: &Path, spec: &PackSpec) -> Written {
    let dir = catalog_pack_dir(catalog, &spec.slug);
    fs::create_dir_all(dir.join("releases")).unwrap();

    // pack.yaml
    let mut y = format!(
        "assetarium: 1\npack: {}\ntitle: {}\npublisher: Test Publisher\nrules: default\n",
        spec.slug, spec.title
    );
    if let Some(l) = &spec.license {
        y.push_str(&format!(
            "license: {{ id: {l}, commit_to_repo: allowed }}\n"
        ));
    }
    if !spec.subpacks.is_empty() {
        y.push_str("subpacks:\n");
        for (_, slug, alias, title) in &spec.subpacks {
            match title {
                Some(t) => y.push_str(&format!("  {slug}: {{ alias: {alias}, title: {t} }}\n")),
                None => y.push_str(&format!("  {slug}: {{ alias: {alias} }}\n")),
            }
        }
    }
    fs::write(dir.join("pack.yaml"), y).unwrap();

    let folder_slug: BTreeMap<String, String> = spec
        .subpacks
        .iter()
        .map(|(f, s, _, _)| (f.clone(), s.clone()))
        .collect();
    let alias_of = |folder: &str| -> String {
        spec.subpacks
            .iter()
            .find(|(f, ..)| f == folder)
            .map_or_else(|| "root".to_owned(), |(_, _, a, _)| a.clone())
    };
    let slug_of = |folder: &str| -> String {
        folder_slug
            .get(folder)
            .cloned()
            .unwrap_or_else(|| "_root".to_owned())
    };

    let mut files: BTreeMap<String, ()> = BTreeMap::new();
    let mut entries: Vec<LedgerEntry> = Vec::new();
    let mut written = Written::default();
    let hash_of = |p: &str| ContentHash::B3(file_hash(spec, p));
    for g in &spec.groups {
        let f = &g.folder;
        let id = asset_id(&spec.slug, f, &g.name);
        let handle = format!("{}/{}/{}", spec.slug, alias_of(f), handle_name(g));
        let mut reps = BTreeMap::new();
        let mut comps: BTreeMap<String, Vec<LedgerCompanion>> = BTreeMap::new();
        let (media, key, status);
        let mut gltf = None;
        match &g.kind {
            Kind::Model => {
                let fbx = format!("{f}/fbx/{}.fbx", g.name);
                let gl = format!("{f}/gltf/{}.gltf", g.name);
                let bin = format!("{f}/gltf/{}.bin", g.name);
                let tex = format!("{f}/Textures/{}_tex.png", g.name);
                for p in [&fbx, &gl, &bin, &tex] {
                    files.insert(p.clone(), ());
                }
                reps.insert(
                    "fbx".to_owned(),
                    LedgerFile {
                        p: fbx.clone(),
                        h: hash_of(&fbx),
                    },
                );
                reps.insert(
                    "gltf".to_owned(),
                    LedgerFile {
                        p: gl.clone(),
                        h: hash_of(&gl),
                    },
                );
                comps.insert(
                    "gltf".into(),
                    vec![LedgerCompanion {
                        p: bin.clone(),
                        h: hash_of(&bin),
                        via: "ref".into(),
                    }],
                );
                comps.insert(
                    "fbx".into(),
                    vec![LedgerCompanion {
                        p: tex.clone(),
                        h: hash_of(&tex),
                        via: "sibling".into(),
                    }],
                );
                gltf = Some((gl.clone(), file_hash(spec, &gl)));
                media = "model";
                key = g.name.to_lowercase();
                status = LedgerStatus::Active;
            }
            Kind::Image { dir } => {
                let p = format!("{f}/{dir}/{}.png", g.name);
                files.insert(p.clone(), ());
                reps.insert(
                    "png".to_owned(),
                    LedgerFile {
                        p: p.clone(),
                        h: hash_of(&p),
                    },
                );
                media = "image";
                key = format!("{dir}/{}", g.name).to_lowercase();
                status = LedgerStatus::Active;
            }
            Kind::Tombstone => {
                let p = format!("{f}/gone/{}.png", g.name);
                reps.insert(
                    "png".to_owned(),
                    LedgerFile {
                        p: p.clone(),
                        h: hash_of(&p),
                    },
                );
                media = "image";
                key = format!("gone/{}", g.name).to_lowercase();
                status = LedgerStatus::Tombstoned;
            }
        }
        let ver = spec.version.parse().unwrap();
        entries.push(LedgerEntry {
            id: id.parse().unwrap(),
            handle: handle.parse().unwrap(),
            subpack: slug_of(f).parse().unwrap(),
            key,
            name: g.name.clone(),
            media: media.into(),
            reps,
            companions: comps,
            first_seen: spec.version.parse().unwrap(),
            last_seen: ver,
            changed_in: None,
            status,
            old_handles: g
                .old_handles
                .iter()
                .map(|h| {
                    format!("{}/{}/{h}", spec.slug, alias_of(f))
                        .parse()
                        .unwrap()
                })
                .collect(),
            parent: None,
            region: None,
            rig: g.rig.clone(),
        });
        written.assets.push(WrittenAsset {
            id,
            handle,
            name: g.name.clone(),
            gltf,
        });
    }
    entries.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    written.files = files.len();

    // Manifest (sorted by byte order of the path).
    let mut m_entries: Vec<ManifestEntry> = files
        .keys()
        .map(|p| {
            let rp = RelPath::parse(p).unwrap();
            ManifestEntry {
                size: size_of(p),
                blake3: Some(file_hash(spec, p)),
                sha256: None,
                kind: kind_key(&rp),
                path: rp,
            }
        })
        .collect();
    m_entries.sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
    let mut subs: BTreeMap<String, String> = folder_slug.clone();
    for g in &spec.groups {
        subs.entry(g.folder.clone())
            .or_insert_with(|| "_root".into());
    }
    let manifest = Manifest {
        header: ManifestHeader {
            format: MANIFEST_FORMAT,
            pack: spec.slug.parse().unwrap(),
            version: spec.version.parse().unwrap(),
            seq: u64::from(spec.seq),
            hashes: vec!["blake3".into()],
            files: 0,
            bytes: 0,
            ignored: 0,
            source: "scan".into(),
            created: String::new(),
            subpacks: subs
                .into_iter()
                .map(|(k, v)| (k, v.parse().unwrap()))
                .collect(),
            subpack_signals: BTreeMap::new(),
        },
        entries: m_entries,
        unreadable: 0,
    };
    manifest
        .write(
            &dir.join("releases")
                .join(format!("{}.manifest.ndjson", spec.version)),
            &FixedClock("2026-01-01T00:00:00Z".into()),
        )
        .unwrap();

    // Ledger.
    let active = entries
        .iter()
        .filter(|e| e.status == LedgerStatus::Active)
        .count();
    let header = LedgerHeader {
        format: LEDGER_FORMAT,
        pack: spec.slug.parse().unwrap(),
        release: spec.version.parse().unwrap(),
        seq: spec.seq,
        prev: None,
        assets: entries.len(),
        active,
        tombstoned: entries.len() - active,
        created: "2026-01-01T00:00:00Z".into(),
    };
    let mut out = serde_json::to_string(&header).unwrap();
    out.push('\n');
    for e in &entries {
        out.push_str(&serde_json::to_string(e).unwrap());
        out.push('\n');
    }
    fs::write(dir.join("assets.ndjson"), out).unwrap();
    written
}

/// A manifest for a release that the ledger does not name yet (pending, ignored by the index).
pub fn write_pending_manifest(catalog: &Path, spec: &PackSpec, version: &str, seq: u32) {
    let mut p = spec.clone();
    p.version = version.into();
    p.seq = seq;
    p.rev = 99;
    let dir = catalog_pack_dir(catalog, &spec.slug);
    let ledger = fs::read(dir.join("assets.ndjson")).unwrap();
    let pack_yaml = fs::read(dir.join("pack.yaml")).unwrap();
    write_pack(catalog, &p);
    fs::write(dir.join("assets.ndjson"), ledger).unwrap();
    fs::write(dir.join("pack.yaml"), pack_yaml).unwrap();
}

/// Let the file system clock move on so a rewrite changes (size, mtime) (§6 signatures).
pub fn tick() {
    std::thread::sleep(std::time::Duration::from_millis(25));
}

/// The two-pack fixture used by the index and search tests.
pub fn two_pack_catalog(root: &Path) -> (PathBuf, PackSpec, PackSpec) {
    let cat = root.join("catalog");
    fs::create_dir_all(&cat).unwrap();
    let a = PackSpec::new("dungeon-kit", "Dungeon Kit")
        .subpack(
            "Dungeon Pack 1.1",
            "dungeon-pack-1-1",
            "dungeon",
            Some("Dungeon Pack"),
        )
        .group(Group::model("Dungeon Pack 1.1", "banner_blue"))
        .group(Group::model("Dungeon Pack 1.1", "banner_red"))
        .group(Group::model("Dungeon Pack 1.1", "wall_corner"))
        .group(Group::image("Dungeon Pack 1.1", "Sprites", "torch"))
        .group(Group::tombstone("Dungeon Pack 1.1", "old_barrel"));
    let b = PackSpec::new("tiny-town", "Tiny Town")
        .subpack("Tilemap", "tilemap", "tiles", None)
        .group(Group::image("Tilemap", "Tiles", "tile_grass"))
        .group(Group::image("Tilemap", "Tiles", "tile_water"))
        .group(Group::image("Tilemap", "Tiles", "tile_dirt"))
        .group(Group::model("Tilemap", "crate_small"));
    write_pack(&cat, &a);
    write_pack(&cat, &b);
    (cat, a, b)
}
