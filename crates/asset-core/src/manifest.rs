//! Release manifests (NDJSON). Owner: WP-12. Contract: implementation-plan §4.3.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::clock::Clock;
use crate::error::{CoreError, GuardError};
use crate::lock::atomic_write;
use crate::relpath::RelPath;
use crate::scan::{ScanOptions, ScanResult};
use crate::slug::slugify;
use crate::types::{BlobHash, Media, PackId, ReleaseVersion, Sha256Hash, SubpackId};

/// Highest `$manifest` version this build reads and writes.
pub const MANIFEST_FORMAT: u32 = 1;

/// Media from the extension only (§5.1 table). `ext` is matched case-insensitively, without the dot.
/// `bin` and `mtl` are companion-only and therefore `Other`.
pub fn media_for_ext(ext: &str) -> Media {
    match ext.to_ascii_lowercase().as_str() {
        "fbx" | "gltf" | "glb" | "obj" | "dae" => Media::Model,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tga" => Media::Image,
        "wav" | "ogg" | "mp3" | "flac" => Media::Audio,
        "ttf" | "otf" | "fnt" => Media::Font,
        "blend" | "psd" | "aseprite" | "kra" | "xcf" | "ma" | "max" => Media::Source,
        "txt" | "md" | "pdf" | "html" | "json" => Media::Document,
        "zip" | "7z" | "rar" => Media::Archive,
        _ => Media::Other,
    }
}

/// Lowercase media name as written in `k`.
pub fn media_name(m: Media) -> &'static str {
    match m {
        Media::Model => "model",
        Media::Image => "image",
        Media::Audio => "audio",
        Media::Font => "font",
        Media::Source => "source",
        Media::Document => "document",
        Media::Archive => "archive",
        Media::Other => "other",
    }
}

/// `k` = `<media>/<ext>`; a file with no extension is `other/` (the contract does not say).
pub fn kind_key(path: &RelPath) -> String {
    let ext = path.ext_lower().unwrap_or_default();
    format!("{}/{}", media_name(media_for_ext(&ext)), ext)
}

mod opt_sha_hex {
    use super::Sha256Hash;
    use serde::de::Error as _;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(v: &Option<Sha256Hash>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(h) => s.serialize_str(&h.to_hex()),
            None => s.serialize_none(),
        }
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Sha256Hash>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|s| Sha256Hash::from_hex(&s).map_err(D::Error::custom))
            .transpose()
    }
}

/// First line. Keys in this order (§4.3).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestHeader {
    #[serde(rename = "$manifest")]
    pub format: u32,
    pub pack: PackId,
    pub version: ReleaseVersion,
    pub seq: u64,
    pub hashes: Vec<String>,
    pub files: u64,
    pub bytes: u64,
    pub ignored: u64,
    /// `scan` or `import`.
    pub source: String,
    /// From the injected clock at write time; excluded from byte-identity comparisons (M1).
    pub created: String,
    /// Top folder (`""` = files at the root) -> sub-pack slug (`_root` for the root).
    pub subpacks: BTreeMap<String, SubpackId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub subpack_signals: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManifestEntry {
    #[serde(rename = "p")]
    pub path: RelPath,
    #[serde(rename = "s")]
    pub size: u64,
    /// Absent only when the manifest's `source` is `import`.
    #[serde(rename = "h", default, skip_serializing_if = "Option::is_none")]
    pub blake3: Option<BlobHash>,
    #[serde(default, skip_serializing_if = "Option::is_none", with = "opt_sha_hex")]
    pub sha256: Option<Sha256Hash>,
    /// `<media>/<ext>`.
    #[serde(rename = "k")]
    pub kind: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub header: ManifestHeader,
    /// Sorted by path bytes, unique.
    pub entries: Vec<ManifestEntry>,
    /// Unreadable files in the scan this was built from (not stored; 0 when read from disk).
    pub unreadable: usize,
}

/// First-import folder -> slug map: `slugify(folder)`, `""` -> `_root`; two folders that slug alike
/// get `-2`, `-3` in folder byte order. WP-31 replaces this with identity matching on updates.
pub fn default_subpacks(files: &[RelPath]) -> BTreeMap<String, SubpackId> {
    let mut folders: Vec<&str> = files.iter().map(|p| p.top().unwrap_or("")).collect();
    folders.sort_unstable();
    folders.dedup();
    let mut taken: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut map = BTreeMap::new();
    for f in folders {
        let slug = if f.is_empty() {
            "_root".to_owned()
        } else {
            let base: String = slugify(f).chars().take(60).collect();
            let base = base.trim_end_matches('-');
            let base = if base.is_empty() { "sub" } else { base };
            let mut cand = base.to_owned();
            let mut n = 2;
            while taken.contains(&cand) || cand == "_root" {
                cand = format!("{base}-{n}");
                n += 1;
            }
            cand
        };
        taken.insert(slug.clone());
        map.insert(
            f.to_owned(),
            slug.parse()
                .unwrap_or_else(|_| "sub".parse().expect("valid")),
        );
    }
    map
}

impl Manifest {
    /// Build from a scan. `subpacks = None` uses [`default_subpacks`]. `created` stays empty until written.
    pub fn from_scan(
        pack: PackId,
        version: ReleaseVersion,
        seq: u64,
        scan: &ScanResult,
        opts: &ScanOptions,
        subpacks: Option<BTreeMap<String, SubpackId>>,
    ) -> Manifest {
        let entries: Vec<ManifestEntry> = scan
            .files
            .iter()
            .map(|f| ManifestEntry {
                path: f.path.clone(),
                size: f.size,
                blake3: Some(f.blake3),
                sha256: f.sha256,
                kind: kind_key(&f.path),
            })
            .collect();
        let subpacks = subpacks.unwrap_or_else(|| {
            default_subpacks(&entries.iter().map(|e| e.path.clone()).collect::<Vec<_>>())
        });
        let mut hashes = vec!["blake3".to_owned()];
        if opts.sha256 {
            hashes.push("sha256".to_owned());
        }
        Manifest {
            header: ManifestHeader {
                format: MANIFEST_FORMAT,
                pack,
                version,
                seq,
                hashes,
                files: entries.len() as u64,
                bytes: entries.iter().map(|e| e.size).sum(),
                ignored: scan.ignored as u64,
                source: "scan".to_owned(),
                created: String::new(),
                subpacks,
                subpack_signals: BTreeMap::new(),
            },
            entries,
            unreadable: scan.unreadable.len(),
        }
    }

    /// Entry for `path`, by binary search.
    pub fn get(&self, path: &RelPath) -> Option<&ManifestEntry> {
        self.entries
            .binary_search_by(|e| e.path.as_str().as_bytes().cmp(path.as_str().as_bytes()))
            .ok()
            .map(|i| &self.entries[i])
    }

    /// Canonical bytes: compact JSON lines, LF, header `created` set from `clock`. Refuses an
    /// incomplete manifest (`GuardError::IncompleteManifest`).
    pub fn to_bytes(&self, clock: &dyn Clock) -> Result<Vec<u8>, CoreError> {
        if self.unreadable > 0 {
            return Err(GuardError::IncompleteManifest(self.unreadable).into());
        }
        let mut header = self.header.clone();
        header.created = clock.now_utc();
        header.files = self.entries.len() as u64;
        header.bytes = self.entries.iter().map(|e| e.size).sum();
        let mut out =
            serde_json::to_string(&header).map_err(|e| CoreError::other(e.to_string()))?;
        out.push('\n');
        for e in &self.entries {
            out.push_str(&serde_json::to_string(e).map_err(|e| CoreError::other(e.to_string()))?);
            out.push('\n');
        }
        Ok(out.into_bytes())
    }

    /// Atomic write (the caller holds the catalog lock). Creates the parent folder.
    pub fn write(&self, path: &Path, clock: &dyn Clock) -> Result<(), CoreError> {
        let bytes = self.to_bytes(clock)?;
        if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        atomic_write(path, &bytes)
    }

    pub fn read(path: &Path) -> Result<Manifest, CoreError> {
        let name = path.display().to_string();
        let text = fs::read_to_string(path)?;
        Self::parse(&text, &name)
    }

    /// `file` is only used in error messages.
    pub fn parse(text: &str, file: &str) -> Result<Manifest, CoreError> {
        let err = |line: usize, msg: String| CoreError::Manifest {
            file: file.to_owned(),
            line,
            msg,
        };
        let mut lines = text.split('\n');
        let first = lines.next().unwrap_or("");
        let probe: serde_json::Value =
            serde_json::from_str(first).map_err(|e| err(1, format!("header: {e}")))?;
        let found = probe
            .get("$manifest")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| err(1, "first line is not a manifest header".to_owned()))?;
        if found > u64::from(MANIFEST_FORMAT) {
            return Err(GuardError::NewerFormat {
                file: file.to_owned(),
                found: u32::try_from(found).unwrap_or(u32::MAX),
                supported: MANIFEST_FORMAT,
            }
            .into());
        }
        let header: ManifestHeader =
            serde_json::from_value(probe).map_err(|e| err(1, format!("header: {e}")))?;

        let mut entries: Vec<ManifestEntry> = Vec::new();
        let rest: Vec<&str> = lines.collect();
        for (i, l) in rest.iter().enumerate() {
            let line = i + 2;
            if l.is_empty() {
                if i + 1 == rest.len() {
                    break; // the final LF
                }
                return Err(err(line, "blank line".to_owned()));
            }
            let e: ManifestEntry = serde_json::from_str(l).map_err(|e| err(line, e.to_string()))?;
            if let Some(prev) = entries.last() {
                if prev.path.as_str().as_bytes() >= e.path.as_str().as_bytes() {
                    return Err(err(
                        line,
                        format!("not in path order or duplicate: {}", e.path),
                    ));
                }
            }
            entries.push(e);
        }
        if header.files != entries.len() as u64 {
            return Err(err(
                1,
                format!(
                    "header says {} files, found {}",
                    header.files,
                    entries.len()
                ),
            ));
        }
        let bytes: u64 = entries.iter().map(|e| e.size).sum();
        if header.bytes != bytes {
            return Err(err(
                1,
                format!("header says {} bytes, entries sum to {bytes}", header.bytes),
            ));
        }
        Ok(Manifest {
            header,
            entries,
            unreadable: 0,
        })
    }
}
