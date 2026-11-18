//! Ledger reader and writer; the header is the commit point. Owner: WP-14.
//! Contract: implementation-plan §4.0, §4.4, §5.5 (Guard, first mint), §3 (minting, handles).
//!
//! # Commit point and recovery
//!
//! A release is committed when the ledger header names its `release` and `seq` (§4.4 [H4]). The
//! apply order is: guard pre-checks, write the manifest, write the ledger ([`commit_release`]).
//! A crash between the two renames leaves a manifest whose `seq` is greater than the ledger
//! header's: a *pending* manifest ([`pending_manifests`]). Readers use the ledger header as "the
//! current release" ([`committed_release`]) and ignore pending manifests.
//!
//! Recovery rule: the next apply for that version stages the same bytes again; [`commit_release`]
//! overwrites a pending manifest with them (a pending manifest is never trusted) and continues to
//! the ledger. It refuses to overwrite a *committed* manifest (`seq` not above the ledger's) unless
//! the bytes are identical: committed manifests are immutable.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};

use crate::clock::Clock;
use crate::error::{CoreError, GuardError};
use crate::group::{GroupFile, GroupResult, GroupedAsset};
use crate::id::IdMinter;
use crate::ledger::{
    guard, Ledger, LedgerCompanion, LedgerEntry, LedgerFile, LedgerHeader, LedgerStatus,
    LEDGER_FORMAT,
};
use crate::lock::{atomic_write, compare_then_rename, hash_file, CatalogLock};
use crate::manifest::{Manifest, ManifestHeader};
use crate::pack::PackYaml;
use crate::slug;
use crate::types::{
    AssetId, BlobHash, CompanionVia, ContentHash, FormatId, Handle, Media, ReleaseVersion,
    SubpackId,
};

/// A ledger as read, with the BLAKE3 of the exact bytes it was parsed from (the Guard's `prev`).
#[derive(Clone, Debug)]
pub struct LedgerSnapshot {
    pub hash: BlobHash,
    pub ledger: Ledger,
}

fn line_err(file: &str, line: usize, msg: impl Into<String>) -> CoreError {
    CoreError::Manifest {
        file: file.to_owned(),
        line,
        msg: msg.into(),
    }
}

impl Ledger {
    /// Parse ledger text. `file` is only used in error messages. Refuses a newer `$ledger`
    /// (`NewerFormat`), unsorted or duplicate IDs and mismatched header counts, with line numbers.
    pub fn parse(text: &str, file: &str) -> Result<Ledger, CoreError> {
        let mut lines = text.split('\n');
        let first = lines.next().unwrap_or("");
        let probe: serde_json::Value =
            serde_json::from_str(first).map_err(|e| line_err(file, 1, format!("header: {e}")))?;
        let found = probe
            .get("$ledger")
            .and_then(serde_json::Value::as_u64)
            .ok_or_else(|| line_err(file, 1, "first line is not a ledger header"))?;
        if found > u64::from(LEDGER_FORMAT) {
            return Err(GuardError::NewerFormat {
                file: file.to_owned(),
                found: u32::try_from(found).unwrap_or(u32::MAX),
                supported: LEDGER_FORMAT,
            }
            .into());
        }
        let header: LedgerHeader =
            serde_json::from_value(probe).map_err(|e| line_err(file, 1, format!("header: {e}")))?;

        let rest: Vec<&str> = lines.collect();
        let mut entries: Vec<LedgerEntry> = Vec::new();
        for (i, l) in rest.iter().enumerate() {
            let line = i + 2;
            if l.is_empty() {
                if i + 1 == rest.len() {
                    break; // the final LF
                }
                return Err(line_err(file, line, "blank line"));
            }
            let e: LedgerEntry =
                serde_json::from_str(l).map_err(|e| line_err(file, line, e.to_string()))?;
            if let Some(prev) = entries.last() {
                if prev.id.as_str() >= e.id.as_str() {
                    return Err(line_err(
                        file,
                        line,
                        format!("not in id order or duplicate: {}", e.id),
                    ));
                }
            }
            entries.push(e);
        }
        let ledger = Ledger { header, entries };
        guard::check_counts(&ledger).map_err(|e| line_err(file, 1, e.to_string()))?;
        Ok(ledger)
    }

    /// Read and parse a ledger file.
    pub fn read(path: &Path) -> Result<Ledger, CoreError> {
        Ok(Self::read_snapshot(path)?.ledger)
    }

    /// Read a ledger with the hash of the bytes that were parsed (no second read).
    pub fn read_snapshot(path: &Path) -> Result<LedgerSnapshot, CoreError> {
        let bytes = fs::read(path)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|e| line_err(&path.display().to_string(), 1, format!("not UTF-8: {e}")))?;
        let ledger = Self::parse(text, &path.display().to_string())?;
        Ok(LedgerSnapshot {
            hash: BlobHash::of(&bytes),
            ledger,
        })
    }

    /// Like [`Ledger::read_snapshot`], `None` when the file does not exist.
    pub fn read_snapshot_opt(path: &Path) -> Result<Option<LedgerSnapshot>, CoreError> {
        match Self::read_snapshot(path) {
            Ok(s) => Ok(Some(s)),
            Err(CoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Canonical bytes: compact JSON lines, LF, the header, then entries sorted by `id`. The
    /// header is written as stored (including `created`); byte-identical for identical input.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut entries: Vec<&LedgerEntry> = self.entries.iter().collect();
        entries.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
        let mut out = serde_json::to_string(&self.header).expect("ledger header serializes");
        out.push('\n');
        for e in entries {
            out.push_str(&serde_json::to_string(e).expect("ledger entry serializes"));
            out.push('\n');
        }
        out.into_bytes()
    }

    /// Set the header counts from the entries.
    pub fn recount(&mut self) {
        let active = self
            .entries
            .iter()
            .filter(|e| e.status == LedgerStatus::Active)
            .count();
        self.header.assets = self.entries.len();
        self.header.active = active;
        self.header.tombstoned = self.entries.len() - active;
    }

    /// Every check of the Guard that does not touch the disk (§5.5): `check_transition`, plus
    /// `LedgerMissing` when there is no `prev` but a committed manifest exists.
    pub fn check_write(
        pack_has_committed_manifest: bool,
        prev: Option<&LedgerSnapshot>,
        next: &Ledger,
    ) -> Result<(), CoreError> {
        if prev.is_none() && pack_has_committed_manifest {
            return Err(GuardError::LedgerMissing(next.header.pack.clone()).into());
        }
        guard::check_transition(prev, next)
    }

    /// Guarded write of `next` to `path`. `lock` proves the catalog lock is held.
    ///
    /// Refusals, in order: header counts, `prev` chain, `IdOnTwoAssets`, `IdDropped`,
    /// `HandleReissued` (pure checks); then, against the disk: `LedgerMissing` when the file is
    /// absent while `pack_has_committed_manifest` (the caller passes whether any committed manifest
    /// exists for the pack), `LedgerChanged` when the file no longer hashes to `prev.hash`, and
    /// `FileChanged` when `prev` is `None` but a file exists. The final compare-then-rename repeats
    /// the hash check just before the rename. Creates the parent folder.
    pub fn write(
        path: &Path,
        prev: Option<&LedgerSnapshot>,
        next: &Ledger,
        pack_has_committed_manifest: bool,
        lock: &CatalogLock,
    ) -> Result<(), CoreError> {
        let _ = lock; // proof of possession only
        Self::check_write(pack_has_committed_manifest, prev, next)?;
        let on_disk = hash_file(path)?;
        let missing = || GuardError::LedgerMissing(next.header.pack.clone());
        match (prev, on_disk) {
            (Some(_), None) => return Err(missing().into()),
            (Some(p), Some(found)) if found != p.hash => {
                return Err(GuardError::LedgerChanged {
                    expected: p.hash,
                    found,
                }
                .into())
            }
            (None, Some(_)) => {
                return Err(GuardError::FileChanged(path.display().to_string()).into())
            }
            _ => {}
        }
        if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(dir)?;
        }
        let expected = prev.map(|p| p.hash);
        match compare_then_rename(path, expected, &next.to_bytes()) {
            Err(CoreError::Guard(GuardError::FileChanged(_))) if prev.is_some() => {
                // Lost a race after the check above.
                let found = hash_file(path)?;
                Err(match (expected, found) {
                    (Some(expected), Some(found)) => GuardError::LedgerChanged { expected, found },
                    _ => missing(),
                }
                .into())
            }
            r => r,
        }
    }
}

/// The committed release of a pack: `(release, seq)` from the ledger header, `None` without a
/// ledger. This is the index-facing "current release"; pending manifests never count (§4.4).
pub fn committed_release(ledger_path: &Path) -> Result<Option<(ReleaseVersion, u32)>, CoreError> {
    Ok(Ledger::read_snapshot_opt(ledger_path)?
        .map(|s| (s.ledger.header.release, s.ledger.header.seq)))
}

/// `<pack_dir>/releases/<version>.manifest.ndjson`
pub fn manifest_path(pack_dir: &Path, version: &ReleaseVersion) -> PathBuf {
    pack_dir
        .join("releases")
        .join(format!("{version}.manifest.ndjson"))
}

/// Cap on the header line read from a manifest (the header holds the sub-pack map).
const MAX_MANIFEST_HEADER: u64 = 16 * 1024 * 1024;

pub(crate) fn manifest_header(path: &Path) -> Result<ManifestHeader, CoreError> {
    let f = fs::File::open(path)?;
    let mut line = String::new();
    BufReader::new(f.take(MAX_MANIFEST_HEADER)).read_line(&mut line)?;
    serde_json::from_str(line.trim_end_matches('\n')).map_err(|e| CoreError::Manifest {
        file: path.display().to_string(),
        line: 1,
        msg: format!("header: {e}"),
    })
}

/// Manifests in `<pack_dir>/releases/` whose `seq` is greater than the ledger header's: written but
/// not committed (§4.4 commit point). Sorted by `seq`, then version. Reads only each header line.
/// `header` is `None` for a pack without a ledger, which makes every manifest pending.
pub fn pending_manifests(
    pack_dir: &Path,
    header: Option<&LedgerHeader>,
) -> Result<Vec<(ReleaseVersion, u64, PathBuf)>, CoreError> {
    let dir = pack_dir.join("releases");
    let rd = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let committed = header.map(|h| u64::from(h.seq));
    let mut out = Vec::new();
    for entry in rd {
        let path = entry?.path();
        let is_manifest = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".manifest.ndjson") && !n.starts_with('.'));
        if !is_manifest {
            continue;
        }
        let h = manifest_header(&path)?;
        if committed.is_none_or(|c| h.seq > c) {
            out.push((h.version, h.seq, path));
        }
    }
    out.sort_by(|a, b| (a.1, a.0.as_str()).cmp(&(b.1, b.0.as_str())));
    Ok(out)
}

/// [`pending_manifests`] for a pack with a ledger, skipping a file whose header cannot be read: a
/// torn write names no release and claims no seq (WP-33 M3).
pub fn pending_manifests_lenient(
    pack_dir: &Path,
    header: &LedgerHeader,
) -> Result<Vec<(ReleaseVersion, u64, PathBuf)>, CoreError> {
    let dir = pack_dir.join("releases");
    let rd = match fs::read_dir(&dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e.into()),
    };
    let mut out = Vec::new();
    for entry in rd {
        let path = entry?.path();
        let is_manifest = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(".manifest.ndjson") && !n.starts_with('.'));
        if !is_manifest {
            continue;
        }
        if let Ok(h) = manifest_header(&path) {
            if h.seq > u64::from(header.seq) {
                out.push((h.version, h.seq, path));
            }
        }
    }
    out.sort_by(|a, b| (a.1, a.0.as_str()).cmp(&(b.1, b.0.as_str())));
    Ok(out)
}

/// Apply one release: guard pre-checks, write the manifest (overwriting a pending one with the
/// staged bytes), then write the ledger. The ledger rename is the commit point.
///
/// `manifest_bytes` are the staged bytes (`Manifest::to_bytes`); `next.header.release/seq` must
/// name the same release as the manifest header. A committed manifest (seq at or below the
/// ledger's) is never overwritten, except by identical bytes.
pub fn commit_release(
    pack_dir: &Path,
    manifest_bytes: &[u8],
    prev: Option<&LedgerSnapshot>,
    next: &Ledger,
    lock: &CatalogLock,
) -> Result<(), CoreError> {
    let text = std::str::from_utf8(manifest_bytes)
        .map_err(|e| CoreError::invalid(format!("manifest is not UTF-8: {e}")))?;
    let first = text.split('\n').next().unwrap_or("");
    let mh: ManifestHeader = serde_json::from_str(first)
        .map_err(|e| CoreError::invalid(format!("manifest header: {e}")))?;
    if mh.version != next.header.release || mh.seq != u64::from(next.header.seq) {
        return Err(CoreError::invalid(
            "manifest and ledger header name different releases",
        ));
    }
    let ledger_path = pack_dir.join("assets.ndjson");
    let mpath = manifest_path(pack_dir, &mh.version);
    // `prev: None` is the first mint: every manifest in the pack is pending (no ledger names any),
    // so a manifest left by a crashed first apply is simply overwritten below.
    Ledger::check_write(false, prev, next)?;
    match prev {
        None => {
            // A ledger already on disk means the manifest may be committed: refuse before
            // anything is written (the later ledger write would refuse too, but too late).
            if hash_file(&ledger_path)?.is_some() {
                return Err(GuardError::FileChanged(ledger_path.display().to_string()).into());
            }
        }
        Some(p) => {
            if hash_file(&ledger_path)? != Some(p.hash) {
                return Err(match hash_file(&ledger_path)? {
                    Some(found) => GuardError::LedgerChanged {
                        expected: p.hash,
                        found,
                    }
                    .into(),
                    None => GuardError::LedgerMissing(next.header.pack.clone()).into(),
                });
            }
            // The file already there decides, by its own header seq (WP-33 M3): a manifest at or
            // below the committed seq is committed, whatever the new one says.
            match fs::read(&mpath) {
                Ok(existing) => {
                    if existing != manifest_bytes {
                        let first = existing.split(|b| *b == b'\n').next().unwrap_or(&[]);
                        let committed = match serde_json::from_slice::<ManifestHeader>(first) {
                            Ok(h) => h.seq <= u64::from(p.ledger.header.seq),
                            // A torn copy from a crash is pending; only the file of the committed
                            // release itself is never replaced.
                            Err(_) => p.ledger.header.release == mh.version,
                        };
                        if committed {
                            return Err(CoreError::invalid(format!(
                                "manifest {} is committed and immutable",
                                mpath.display()
                            )));
                        }
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
            // A pending manifest of another release would read as committed once this one is
            // (its seq is not above the new ledger's).
            for (v, s, path) in pending_manifests_lenient(pack_dir, &p.ledger.header)? {
                if v != mh.version && s <= u64::from(next.header.seq) {
                    return Err(CoreError::invalid(format!(
                        "pending manifest {} (release {v}, seq {s}) would read as committed after \
                         this release; remove it first",
                        path.display()
                    )));
                }
            }
        }
    }
    if let Some(dir) = mpath.parent() {
        fs::create_dir_all(dir)?;
    }
    atomic_write(&mpath, manifest_bytes)?;
    // First mint: the manifest just written is not "committed" until the ledger names it.
    Ledger::write(&ledger_path, prev, next, false, lock)
}

// ---------------------------------------------------------------------------------------------
// First mint
// ---------------------------------------------------------------------------------------------

/// Inputs of [`first_mint`].
pub struct FirstMintInput<'a> {
    /// One release grouped by WP-13.
    pub groups: &'a GroupResult,
    /// The release's manifest: pack, version, seq and per-file hashes.
    pub manifest: &'a Manifest,
    /// For sub-pack aliases.
    pub pack_yaml: &'a PackYaml,
    pub clock: &'a dyn Clock,
    pub minter: &'a mut IdMinter,
    /// True for an ID present in any ledger of the catalog, active or tombstoned.
    pub id_taken: &'a dyn Fn(&AssetId) -> bool,
    /// True for a handle ever issued in the catalog, current or old, any pack.
    pub handle_issued: &'a dyn Fn(&str) -> bool,
}

pub(crate) fn ledger_hash(f: &GroupFile, manifest: &Manifest) -> Result<ContentHash, CoreError> {
    if let Some(h) = f.hash {
        return Ok(h);
    }
    let e = manifest
        .get(&f.path)
        .ok_or_else(|| CoreError::invalid(format!("{} is not in the manifest", f.path)))?;
    match (e.blake3, e.sha256) {
        (Some(b), _) => Ok(ContentHash::B3(b)),
        (None, Some(s)) => Ok(ContentHash::Sha256(s)),
        (None, None) => Err(CoreError::invalid(format!("{} has no hash", f.path))),
    }
}

/// Logical stem: last segment of the logical name; standalone assets also drop the extension.
pub(crate) fn logical_stem(a: &GroupedAsset) -> String {
    let last = a.logical.rsplit('/').next().unwrap_or(&a.logical);
    if a.media == Media::Model {
        return last.to_owned();
    }
    match last.rfind('.') {
        Some(i) if i > 0 => last[..i].to_owned(),
        _ => last.to_owned(),
    }
}

/// Companions of one asset per format, copied from grouping (§5.1 step 4): grouping already
/// attributed each companion to the representation(s) that own it.
pub(crate) fn ledger_companions(
    a: &GroupedAsset,
    manifest: &Manifest,
) -> Result<BTreeMap<String, Vec<LedgerCompanion>>, CoreError> {
    let mut out: BTreeMap<String, Vec<LedgerCompanion>> = BTreeMap::new();
    for (format, comps) in &a.companions {
        let mut list: Vec<LedgerCompanion> = Vec::with_capacity(comps.len());
        for c in comps {
            list.push(LedgerCompanion {
                p: c.file.path.to_string(),
                h: ledger_hash(&c.file, manifest)?,
                via: match c.via {
                    CompanionVia::Ref => "ref",
                    CompanionVia::Sibling => "sibling",
                    CompanionVia::Rule => "rule",
                }
                .to_owned(),
            });
        }
        list.sort_by(|x, y| x.p.cmp(&y.p));
        if !list.is_empty() {
            out.insert(format.to_string(), list);
        }
    }
    Ok(out)
}

pub(crate) fn default_alias(sp: &SubpackId, pack_yaml: &PackYaml) -> String {
    pack_yaml
        .subpacks
        .get(sp)
        .and_then(|l| l.alias.clone())
        .unwrap_or_else(|| {
            if sp.as_str() == "_root" {
                "root".to_owned()
            } else {
                sp.to_string()
            }
        })
}

/// Turn one grouped release into the pack's first ledger (§5.5 step 5, §3).
///
/// One entry per asset group (representations and standalone assets; orphan companions are not
/// assets). Groups are processed in ascending logical key (format-collision suffix included), so a
/// seeded minter gives a byte-reproducible ledger whatever the input order. IDs come from the
/// minter, retried against `id_taken` and the IDs minted so far; handles are `<pack>/<alias>/<name>`
/// suffixed `-2`, `-3`, … against `handle_issued` and the handles issued so far. Ledger `key` is the
/// group key below the sub-pack folder (a format collision keeps its `#N`); `h` prefers BLAKE3.
pub fn first_mint(input: FirstMintInput<'_>) -> Result<Ledger, CoreError> {
    let FirstMintInput {
        groups,
        manifest,
        pack_yaml,
        clock,
        minter,
        id_taken,
        handle_issued,
    } = input;
    let mh = &manifest.header;
    if mh.pack != pack_yaml.pack {
        return Err(CoreError::invalid(
            "manifest and pack.yaml name different packs",
        ));
    }
    let seq = u32::try_from(mh.seq).map_err(|_| CoreError::invalid("seq does not fit a ledger"))?;

    let mut sorted: Vec<&GroupedAsset> = groups.assets.iter().collect();
    sorted.sort_by(|a, b| a.key.cmp(&b.key));

    let mut minted: BTreeSet<AssetId> = BTreeSet::new();
    let mut handles: BTreeSet<String> = BTreeSet::new();
    let mut entries: Vec<LedgerEntry> = Vec::with_capacity(sorted.len());
    for a in sorted {
        let id = minter.mint(&|id: &AssetId| minted.contains(id) || id_taken(id));
        minted.insert(id.clone());

        let alias = default_alias(&a.subpack, pack_yaml);
        let name = slug::handle_name(&logical_stem(a), id.as_str());
        let base = Handle::new(&mh.pack, &alias, &name)?;
        let free = slug::next_free_handle(base.as_str(), &|h: &str| {
            handles.contains(h) || handle_issued(h)
        });
        handles.insert(free.clone());
        let handle: Handle = free.parse()?;

        let mut reps: BTreeMap<String, LedgerFile> = BTreeMap::new();
        for r in &a.representations {
            let f = LedgerFile {
                p: r.file.path.to_string(),
                h: ledger_hash(&r.file, manifest)?,
            };
            let format: &FormatId = &r.format;
            if reps.insert(format.to_string(), f).is_some() {
                return Err(CoreError::invalid(format!(
                    "asset {} has two {format} representations",
                    a.key
                )));
            }
        }
        let prefix = format!("{}/", a.subpack);
        let key = a.key.strip_prefix(&prefix).unwrap_or(&a.key).to_owned();
        entries.push(LedgerEntry {
            id,
            handle,
            subpack: a.subpack.clone(),
            key,
            name: logical_stem(a),
            media: crate::manifest::media_name(a.media).to_owned(),
            reps,
            companions: ledger_companions(a, manifest)?,
            first_seen: mh.version.clone(),
            last_seen: mh.version.clone(),
            changed_in: None,
            status: LedgerStatus::Active,
            old_handles: Vec::new(),
            parent: None,
            region: None,
            rig: None,
        });
    }
    entries.sort_by(|a, b| a.id.as_str().cmp(b.id.as_str()));
    let mut ledger = Ledger {
        header: LedgerHeader {
            format: LEDGER_FORMAT,
            pack: mh.pack.clone(),
            release: mh.version.clone(),
            seq,
            prev: None,
            assets: 0,
            active: 0,
            tombstoned: 0,
            created: clock.now_utc(),
        },
        entries,
    };
    ledger.recount();
    guard::check_ledger(&ledger)?;
    guard::check_handles(&ledger, &[])?;
    Ok(ledger)
}
