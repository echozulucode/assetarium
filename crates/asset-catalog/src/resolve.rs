//! Resolve wrapper (`ResolvedFiles`). Owner: WP-16. Contract: implementation-plan §7, §8, §9, §10.
//!
//! An asset ID or handle plus a format becomes the representation file and its companions on this
//! machine. Every path goes through `asset_core::paths::resolve`: validated `RelPath`, canonical
//! root as prefix, so a hostile catalog line cannot point outside the pack folder.

use asset_core::lock::hash_file;
use asset_core::paths::{self, Resolved};
use asset_core::types::{BlobHash, PackId, Status};
use asset_core::RelPath;

use crate::dto::{ResolvedFile, ResolvedFiles};
use crate::reader::{map_core, CatalogReader};
use crate::CatalogError;

/// Preferred representation order when no format is asked for (§10).
pub const FORMAT_ORDER: [&str; 4] = ["gltf", "glb", "fbx", "obj"];

/// At most this many companions of one format are returned by `get_asset` and `resolve_asset_files`.
pub const MAX_COMPANIONS: usize = 200;

/// `verify` hashes at most this many bytes (§10).
pub const VERIFY_LIMIT_BYTES: u64 = 256 * 1024 * 1024;

/// The format to use: the one asked for, or the first of [`FORMAT_ORDER`] the asset has, else the
/// first available in name order. `available` need not be sorted.
pub fn pick_format(available: &[String], want: Option<&str>) -> Result<String, CatalogError> {
    let mut sorted: Vec<&String> = available.iter().collect();
    sorted.sort();
    if let Some(w) = want {
        let w = w.trim().to_ascii_lowercase();
        return sorted
            .iter()
            .find(|f| f.as_str() == w)
            .map(|f| (*f).clone())
            .ok_or_else(|| {
                CatalogError::NotFound(format!(
                    "format {w} not available; this asset has: {}",
                    sorted
                        .iter()
                        .map(|s| s.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            });
    }
    for f in FORMAT_ORDER {
        if let Some(x) = sorted.iter().find(|s| s.as_str() == f) {
            return Ok((*x).clone());
        }
    }
    sorted
        .first()
        .map(|s| (*s).clone())
        .ok_or_else(|| CatalogError::NotFound("the asset has no representation".into()))
}

impl CatalogReader {
    /// `resolve_asset_files`: the files of one asset in one format, with absolute paths, whether
    /// each exists, and with `verify` whether its BLAKE3 matches the catalog.
    pub fn resolve_files(
        &self,
        key: &str,
        format: Option<&str>,
        verify: bool,
    ) -> Result<ResolvedFiles, CatalogError> {
        let rows = self.asset_rows(key)?;
        if rows.status != Status::Active {
            return Err(CatalogError::NotFound(format!(
                "asset {} is tombstoned: it has no files in the current release",
                rows.id
            )));
        }
        let formats: Vec<String> = rows.reps.iter().map(|r| r.format.clone()).collect();
        let format = pick_format(&formats, format)?;
        let pack: PackId = rows.pack.parse().map_err(map_core)?;
        let roots = self.roots();
        let root = roots.root(&pack).map_err(|e| {
            CatalogError::Unavailable(format!(
                "{e}; run `assetarium-cli pack locate {pack} DIR` on this machine"
            ))
        })?;

        // Representation first, then that format's companions in path order.
        let mut entries: Vec<(&str, &str, u64, &str)> = Vec::new();
        for r in rows.reps.iter().filter(|r| r.format == format) {
            entries.push(("representation", &r.rel, r.size, &r.hash));
        }
        let mut truncated = false;
        for c in rows.companions.iter().filter(|c| c.format == format) {
            if entries.iter().filter(|e| e.0 == "companion").count() >= MAX_COMPANIONS {
                truncated = true;
                break;
            }
            entries.push(("companion", &c.rel, c.size, &c.hash));
        }
        if verify {
            let total: u64 = entries.iter().map(|e| e.2).sum();
            if total > VERIFY_LIMIT_BYTES {
                return Err(CatalogError::Invalid(format!(
                    "--verify is limited to {} MB per asset; this one is {} MB",
                    VERIFY_LIMIT_BYTES >> 20,
                    total >> 20
                )));
            }
        }
        let mut files = Vec::with_capacity(entries.len());
        for (role, rel, size, hash) in entries {
            let rp: RelPath = rel
                .parse()
                .map_err(|e: asset_core::PathError| map_core(asset_core::CoreError::Path(e)))?;
            let Resolved { path, exists } = paths::resolve(&roots, &pack, &rp)
                .map_err(|e| map_core(asset_core::CoreError::Path(e)))?;
            let hash_ok = if verify {
                Some(match (exists, hash.parse::<BlobHash>()) {
                    (true, Ok(want)) => {
                        matches!(hash_file(&path), Ok(Some(got)) if got == want)
                    }
                    _ => false,
                })
            } else {
                None
            };
            files.push(ResolvedFile {
                role: role.to_owned(),
                rel: rel.to_owned(),
                abs: paths::display_path(&path),
                size,
                exists,
                hash_ok,
            });
        }
        Ok(ResolvedFiles {
            truncated,
            id: rows.id,
            handle: rows.handle,
            redirected_from: rows.redirected_from,
            pack: rows.pack,
            release: rows.release,
            format,
            root: paths::display_path(root),
            files,
        })
    }
}
