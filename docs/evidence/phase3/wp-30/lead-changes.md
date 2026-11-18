# Lead changes for the WP-30 freeze commit

Commit these on `main` (from `b019a13`) before WP-31 and WP-32 start. Verified on a copy of the worktree at `b019a13` (`/work/wp30-check`, deleted afterwards): `cargo fmt --all -- --check` clean, `cargo clippy --workspace --all-targets -- -D warnings` clean, `cargo check --workspace --all-targets` clean, on the container's stable toolchain (`RUSTUP_TOOLCHAIN=stable`; the repository pins 1.97.0). The test suite was **not** run (as instructed). A throwaway parity check (`walk_tree` + `hash_path` + `finish_scan` against `scan` on a fixture with a key collision, an ignored `.url` and a `.git` folder) passed.

## 1. Files to copy from `stubs/` (whole files)

| File | Was | Owner from this commit |
|---|---|---|
| `crates/asset-core/src/ledger/reconcile.rs` | one-line stub | WP-31 |
| `crates/asset-core/src/subpack.rs` | one-line stub | WP-31 |
| `crates/asset-catalog/src/update/stage.rs` | one-line stub | WP-32 |
| `crates/asset-catalog/src/update/apply.rs` | one-line stub | WP-32 |
| `crates/asset-catalog/src/update/report.rs` | one-line stub | WP-32 |
| `crates/asset-catalog/src/update/impact.rs` | one-line stub | WP-32 |
| `crates/assetarium-cli/src/commands/pack_update.rs` | empty `Args` | WP-32 |
| `crates/assetarium-cli/src/commands/pack_diff.rs` | empty `Args` | WP-32 |
| `crates/assetarium-cli/src/commands/pack_regroup.rs` | empty `Args` | WP-32 |
| `crates/assetarium-cli/src/commands/projects.rs` | empty `Args` | WP-32 |
| `crates/assetarium-cli/src/commands/pack_add.rs` | WP-16 | WP-32 (the diff is also in section 3) |

The CLI command files keep `crate::not_yet(...)` bodies, so the binary behaves as today until WP-32 lands. The core stubs contain real bodies for the small helpers WP-32 needs early (contract §18.1); everything else is `todo!("WP-31")` / `todo!("WP-32")`.

## 2. Lead-owned and cross-WP edits (exact diff below)

| File | Change | Why |
|---|---|---|
| `crates/asset-core/src/scan.rs` | add `WalkEntry`, `WalkResult`, `walk_tree`, `HashedPath`, `hash_path`, `finish_scan` (real bodies; `scan` itself untouched) | resumable hashing (§18.6) needs the walk and the per-file hash separately; WP-32 must not reimplement the ignore and link rules |
| `crates/asset-core/src/rules.rs` | `Serialize` on the raw rule types; `RulePack::digest()` | report input `rules` (§18.7) |
| `crates/asset-core/src/ledger/write.rs` | `ledger_hash`, `logical_stem`, `ledger_companions`, `default_alias` become `pub(crate)` | WP-31 builds ledger lines exactly as `first_mint` does |
| `crates/asset-catalog/src/ingest.rs` | add `PackAddListedRequest` and `pack_add_listed_with` (`todo!`); header names WP-32 | `pack add --from-manifest` (§18.3); file moves to WP-32 |
| `crates/assetarium-cli/src/main.rs` | `exit::INCOMPLETE = 6` | `--budget-secs` (§18.6) |
| `crates/assetarium-cli/src/commands/pack_add.rs` | `--from` optional; `--from-manifest`, `--format`, `--refs-from`, `--allow-missing-refs`, `--budget-secs`, `--rescan`; listing branch is `not_yet` | §18.3; file moves to WP-32 |
| `justfile` | `replay-s1 OKF V61ROOT` → `replay-s1-core DIR` and `replay-s1 DIR` | §18.10 |
| `crates/asset-catalog/Cargo.toml` | `rayon = "1"` (already in the lock through asset-core; `Cargo.lock` gains one dependency line for asset-catalog) | parallel hashing in `hash_folder` |

Not changed: `asset-core/src/lib.rs`, `asset-catalog/src/lib.rs`, `update/mod.rs`, `commands/mod.rs`, `support.rs`, `asset-core/src/error.rs` (no new variants are needed, §18 row 3), `dto.rs`, `config.rs`, `index/schema.rs` (no `cache.sqlite3` migration: the hash cache is an NDJSON file, §18.6).

## 3. Ownership changes (record in implementation-plan §13)

- `pack add --from-manifest` stays with **WP-32**, as §13 says. `crates/asset-catalog/src/ingest.rs` and `crates/assetarium-cli/src/commands/pack_add.rs` move from WP-16 (done) to WP-32 (same role, surface-engineer). WP-32 may change anything in them, keeping `pack add --from DIR` behaviour and the WP-16/WP-18 tests green.
- `scan.rs`, `rules.rs`, `ledger/write.rs`: the lead commits the additions above; for the rest of Phase 3 any further change belongs to WP-31 (core-engineer) and goes through the lead if it alters a public signature. WP-32 reports bugs in `walk_tree`/`hash_path`/`finish_scan` to the lead rather than editing them.
- New paths: WP-31 `crates/asset-core/examples/replay_s1.rs`, `crates/asset-core/tests/wp31_*.rs`, `crates/asset-core/tests/fixtures/wp31/`; WP-32 `crates/asset-catalog/examples/replay_s1.rs`, `crates/asset-catalog/tests/wp32_*.rs`, `crates/asset-catalog/tests/fixtures/wp32/`, `crates/assetarium-cli/tests/wp32_cli.rs`, `crates/assetarium-cli/tests/fixtures/wp32/`.

## 4. Documents

- `docs/implementation-plan.md`: front matter `contract_version: 4`; append `contract-v4.md` as §18; in §13 replace the WP-31 and WP-32 rows' acceptance cells with "see `wp-31.md` / `wp-32.md` (WP-30)" or paste their acceptance lists; §2.3 justfile row `replay-s1 DIR`, `replay-s1-core DIR`.
- QA evidence of WP-13/WP-14/WP-16 is not invalidated: the sections they list (§5.1, §4.4, §9 Phase 1 rows) change only by additions.

## 5. The diff

Paths are relative to the repository root (`a/` = `b019a13`, `b/` = proposed).

```diff
--- a/crates/asset-core/src/scan.rs	2026-11-17 20:45:14.492409183 -0600
+++ b/crates/asset-core/src/scan.rs	2026-11-17 21:04:11.367346632 -0600
@@ -387,6 +387,157 @@
     Ok(r)
 }
 
+// ---------------------------------------------------------------------------------------------
+// Primitives for resumable hashing (contract v4 §18.6). Added by the lead in WP-30; `scan` is
+// unchanged. Callers that hash in several runs (`pack update --from DIR --budget-secs N`) walk
+// once, hash what their cache does not know, then assemble a `ScanResult` with `finish_scan`.
+// ---------------------------------------------------------------------------------------------
+
+/// One indexable file found by [`walk_tree`]: stat only, not opened.
+#[derive(Clone, Debug, PartialEq, Eq)]
+pub struct WalkEntry {
+    pub path: RelPath,
+    /// Absolute path on this machine. Never stored in a catalog file (I2).
+    pub abs: PathBuf,
+    pub size: u64,
+    pub mtime_ns: i64,
+}
+
+/// What [`walk_tree`] found: every field of a [`ScanResult`] except hashes, key collisions and
+/// warnings.
+#[derive(Clone, Debug, Default)]
+pub struct WalkResult {
+    /// In path order (byte order of the stored path).
+    pub entries: Vec<WalkEntry>,
+    pub ignored: usize,
+    pub skipped_links: Vec<String>,
+    pub nested_repos: Vec<String>,
+    pub unindexable: Vec<Skipped>,
+    pub unreadable: Vec<Skipped>,
+}
+
+/// The walk of [`scan`] without hashing: same ignores, link and nested-repository rules.
+pub fn walk_tree(root: &Path, opts: &ScanOptions) -> Result<WalkResult, CoreError> {
+    let ignore = IgnoreSet::new(&opts.ignore)?;
+    let w = walk(root, &ignore)?;
+    let mut entries: Vec<WalkEntry> = w
+        .candidates
+        .into_iter()
+        .map(|c| WalkEntry {
+            path: c.rel,
+            abs: c.abs,
+            size: c.size,
+            mtime_ns: c.mtime_ns,
+        })
+        .collect();
+    entries.sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
+    Ok(WalkResult {
+        entries,
+        ignored: w.ignored,
+        skipped_links: w.skipped_links,
+        nested_repos: w.nested_repos,
+        unindexable: w.unindexable,
+        unreadable: w.unreadable,
+    })
+}
+
+/// The hashes of one file and, when asked and the file is reference-bearing, its parsed references.
+#[derive(Clone, Debug, PartialEq, Eq)]
+pub struct HashedPath {
+    /// Bytes actually hashed.
+    pub size: u64,
+    /// Modification time from the stat taken before the read, ns since the epoch.
+    pub mtime_ns: i64,
+    pub blake3: BlobHash,
+    pub sha256: Option<Sha256Hash>,
+    /// `Some` only when `extract_refs` and the extension is `.gltf`, `.glb`, `.obj` or `.mtl`.
+    pub refs: Option<crate::refs::RefsResult>,
+}
+
+/// Hash `abs` (one read feeds both hashers, as in [`scan`]) and, if `extract_refs`, parse its
+/// references from a bounded second read (`refs::read_for_extract`). The file is stat'ed before
+/// and after; a different size or mtime is an error (the file changed while being read).
+pub fn hash_path(
+    abs: &Path,
+    rel: &RelPath,
+    sha256: bool,
+    extract_refs: bool,
+) -> io::Result<HashedPath> {
+    let before = fs::metadata(abs)?;
+    let mut buf = vec![0u8; READ_BUF];
+    let (blake3, sha, size) = hash_file(abs, sha256, &mut buf)?;
+    let refs = match rel.ext_lower() {
+        Some(ext) if extract_refs && crate::refs::is_ref_bearing_ext(&ext) => {
+            let bytes = crate::refs::read_for_extract(abs, rel)?;
+            Some(crate::refs::extract(rel, &bytes))
+        }
+        _ => None,
+    };
+    let after = fs::metadata(abs)?;
+    if before.len() != after.len() || mtime_ns(&before) != mtime_ns(&after) || size != after.len() {
+        return Err(io::Error::other("file changed while it was being read"));
+    }
+    Ok(HashedPath {
+        size,
+        mtime_ns: mtime_ns(&before),
+        blake3,
+        sha256: sha,
+        refs,
+    })
+}
+
+/// Assemble a [`ScanResult`] from a walk and the files hashed for it, exactly as [`scan`] does:
+/// files sorted in path order, key collisions and `non_nfc_name` warnings computed. `unreadable`
+/// adds read errors met while hashing to the walk's own.
+pub fn finish_scan(
+    walk: WalkResult,
+    files: Vec<ScannedFile>,
+    unreadable: Vec<Skipped>,
+    clock: &dyn Clock,
+) -> ScanResult {
+    let mut r = ScanResult {
+        files,
+        ignored: walk.ignored,
+        skipped_links: walk.skipped_links,
+        nested_repos: walk.nested_repos,
+        unindexable: walk.unindexable,
+        unreadable: walk.unreadable,
+        scanned_at: clock.now_utc(),
+        ..ScanResult::default()
+    };
+    r.unreadable.extend(unreadable);
+    r.files
+        .sort_by(|a, b| a.path.as_str().as_bytes().cmp(b.path.as_str().as_bytes()));
+    r.skipped_links.sort();
+    r.nested_repos.sort();
+    r.unindexable.sort_by(|a, b| a.path.cmp(&b.path));
+    r.unreadable.sort_by(|a, b| a.path.cmp(&b.path));
+    let mut owners: HashMap<String, &RelPath> = HashMap::new();
+    let mut nfc = BTreeSet::new();
+    for f in &r.files {
+        non_nfc_prefixes(&f.path, &mut nfc);
+        let key = f.path.key();
+        match owners.get(&key) {
+            Some(owner) => r.key_collisions.push(KeyCollision {
+                key,
+                owner: (*owner).clone(),
+                other: f.path.clone(),
+            }),
+            None => {
+                owners.insert(key, &f.path);
+            }
+        }
+    }
+    r.warnings = nfc
+        .into_iter()
+        .map(|path| ScanWarning {
+            path,
+            kind: WarningKind::NonNfcName,
+        })
+        .collect();
+    r
+}
+
 /// Size and mtime remembered from an earlier scan, so a later check can be stat-only.
 #[derive(Clone, Debug, Default)]
 pub struct StatCache {
--- a/crates/asset-core/src/rules.rs	2026-11-17 20:45:14.492409183 -0600
+++ b/crates/asset-core/src/rules.rs	2026-11-17 20:59:24.464710638 -0600
@@ -4,7 +4,7 @@
 use std::path::Path;
 
 use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
-use serde::Deserialize;
+use serde::{Deserialize, Serialize};
 
 use crate::error::CoreError;
 use crate::relpath::RelPath;
@@ -14,13 +14,13 @@
 const KAYKIT_YAML: &str = include_str!("../../../rules/kaykit.yaml");
 const MAX_PACK_BYTES: u64 = 1024 * 1024;
 
-#[derive(Clone, Debug, Default, Deserialize)]
+#[derive(Clone, Debug, Default, Deserialize, Serialize)]
 struct RawCompanion {
     rep: String,
     files: String,
 }
 
-#[derive(Clone, Debug, Default, Deserialize)]
+#[derive(Clone, Debug, Default, Deserialize, Serialize)]
 pub struct Family {
     #[serde(default)]
     pub strip_suffix_tokens: Vec<String>,
@@ -28,7 +28,7 @@
     pub colour_folders: Vec<String>,
 }
 
-#[derive(Clone, Debug, Default, Deserialize)]
+#[derive(Clone, Debug, Default, Deserialize, Serialize)]
 struct RawGrouping {
     #[serde(default)]
     format_dirs: Vec<String>,
@@ -43,7 +43,7 @@
 }
 
 /// Unknown keys (notably `classification`, Phase 5) are ignored.
-#[derive(Clone, Debug, Deserialize)]
+#[derive(Clone, Debug, Deserialize, Serialize)]
 struct RawPack {
     #[serde(rename = "$rules")]
     rules: u32,
@@ -230,6 +230,15 @@
     pub fn family(&self) -> Option<&Family> {
         self.family.as_ref()
     }
+
+    /// Digest of the effective grouping rules (contract v4 §18.7, report input `rules`): BLAKE3 of
+    /// the compact JSON of the merged `$rules` document (publisher, then grouping keys in declared
+    /// order, lists in their merged order). Unknown YAML keys, comments and layout do not count;
+    /// any change that can change grouping does.
+    pub fn digest(&self) -> crate::types::BlobHash {
+        let json = serde_json::to_vec(&self.raw).expect("rule pack serializes");
+        crate::types::BlobHash::of(&json)
+    }
 }
 
 /// The embedded packs plus any loaded from a directory (a loaded pack replaces an embedded one
--- a/crates/asset-core/src/ledger/write.rs	2026-11-17 20:45:14.488409183 -0600
+++ b/crates/asset-core/src/ledger/write.rs	2026-11-17 20:59:29.710002924 -0600
@@ -369,7 +369,7 @@
     pub handle_issued: &'a dyn Fn(&str) -> bool,
 }
 
-fn ledger_hash(f: &GroupFile, manifest: &Manifest) -> Result<ContentHash, CoreError> {
+pub(crate) fn ledger_hash(f: &GroupFile, manifest: &Manifest) -> Result<ContentHash, CoreError> {
     if let Some(h) = f.hash {
         return Ok(h);
     }
@@ -384,7 +384,7 @@
 }
 
 /// Logical stem: last segment of the logical name; standalone assets also drop the extension.
-fn logical_stem(a: &GroupedAsset) -> String {
+pub(crate) fn logical_stem(a: &GroupedAsset) -> String {
     let last = a.logical.rsplit('/').next().unwrap_or(&a.logical);
     if a.media == Media::Model {
         return last.to_owned();
@@ -397,7 +397,7 @@
 
 /// Companions of one asset per format, copied from grouping (§5.1 step 4): grouping already
 /// attributed each companion to the representation(s) that own it.
-fn ledger_companions(
+pub(crate) fn ledger_companions(
     a: &GroupedAsset,
     manifest: &Manifest,
 ) -> Result<BTreeMap<String, Vec<LedgerCompanion>>, CoreError> {
@@ -424,7 +424,7 @@
     Ok(out)
 }
 
-fn default_alias(sp: &SubpackId, pack_yaml: &PackYaml) -> String {
+pub(crate) fn default_alias(sp: &SubpackId, pack_yaml: &PackYaml) -> String {
     pack_yaml
         .subpacks
         .get(sp)
--- a/crates/asset-catalog/src/ingest.rs	2026-11-17 20:45:14.116409161 -0600
+++ b/crates/asset-catalog/src/ingest.rs	2026-11-17 21:03:15.583292542 -0600
@@ -1,4 +1,4 @@
-//! `pack add` and `pack locate` orchestration (scan, manifest, group, refs cache, first mint, pack.yaml, commit, roots, index sync). Owner: WP-16. Contract: implementation-plan §4, §5.1, §5.5, §8, §9.
+//! `pack add` and `pack locate` orchestration (scan, manifest, group, refs cache, first mint, pack.yaml, commit, roots, index sync). Owner: WP-16; WP-32 from contract v4. Contract: implementation-plan §4, §5.1, §5.5, §8, §9.
 //!
 //! # Test-only environment variables
 //!
@@ -647,6 +647,42 @@
     })
 }
 
+/// Flags of `pack add <pack> --from-manifest FILE --format F --version V ...` (§9, §18.3).
+/// Owner: WP-32 (contract v4 moves `ingest.rs` to WP-32).
+#[derive(Debug)]
+pub struct PackAddListedRequest {
+    pub pack: PackId,
+    pub version: ReleaseVersion,
+    pub title: Option<String>,
+    pub publisher: Option<String>,
+    pub license: Option<String>,
+    pub rules: Option<String>,
+    pub ignore: Vec<String>,
+    /// The listing file as given (for messages only; never stored in the catalog).
+    pub listing: PathBuf,
+    /// `update::stage::read_listing` output.
+    pub files: Vec<crate::update::stage::ListedFile>,
+    /// From `--refs-from` (`update::stage::borrow_refs`) merged with `cache.sqlite3`.
+    pub refs: crate::update::stage::RefsTable,
+    pub allow_missing_refs: bool,
+}
+
+/// First ingest of a pack from a listing (§9 `pack add --from-manifest`, §18.3): as
+/// [`pack_add_with`] except that nothing is scanned or read from a pack folder and no root is
+/// written. The manifest comes from `update::stage::manifest_from_listing` (`source: import`,
+/// seq 1, `subpack::first_release`); grouping takes references from `req.refs` only; a
+/// reference-bearing file without references refuses (`Denied`, exit 5) unless
+/// `allow_missing_refs`, and is then listed in the warnings as `refs_missing`.
+pub fn pack_add_listed_with(
+    cfg: &Config,
+    req: &PackAddListedRequest,
+    clock: &dyn Clock,
+    minter: &mut IdMinter,
+) -> Result<PackAddResult, CatalogError> {
+    let _ = (cfg, req, clock, minter);
+    todo!("WP-32")
+}
+
 /// Which manifest entries `pack locate` checks: the first [`LOCATE_SAMPLE`] by BLAKE3 of the path
 /// (§8). Deterministic, and not chosen by whoever supplied the folder.
 pub fn locate_sample(manifest: &Manifest) -> Vec<usize> {
--- a/crates/assetarium-cli/src/main.rs	2026-11-17 20:45:14.632409192 -0600
+++ b/crates/assetarium-cli/src/main.rs	2026-11-17 21:03:15.583720280 -0600
@@ -1,4 +1,4 @@
-//! `assetarium-cli`: commands and the MCP server. Contract: `docs/implementation-plan.md` §9.
+//! `assetarium-cli`: commands and the MCP server. Contract: `docs/implementation-plan.md` §9, §18.
 //! Only the lead edits this file (implementation-plan §13): it declares and dispatches every
 //! command; each command file owns its `Args` and behaviour.
 
@@ -19,6 +19,8 @@
     pub const NOTHING_FOUND: u8 = 3;
     pub const CHECK_FAILED: u8 = 4;
     pub const REFUSED: u8 = 5;
+    /// Work saved, not finished (`--budget-secs` ran out): run the same command again (contract v4).
+    pub const INCOMPLETE: u8 = 6;
 }
 
 /// Global flags, shared by every command.
--- a/crates/assetarium-cli/src/commands/pack_add.rs	2026-11-17 20:45:14.628409191 -0600
+++ b/crates/assetarium-cli/src/commands/pack_add.rs	2026-11-17 21:03:15.594065840 -0600
@@ -1,4 +1,5 @@
-//! `pack add` command. Owner: WP-16. Contract: implementation-plan §9.
+//! `pack add` command. Owner: WP-16, then WP-32 from contract v4 (`--from-manifest`).
+//! Contract: implementation-plan §9, §18.3.
 //! This file owns its own `Args`; `main.rs` only dispatches.
 //!
 //! The environment variables `ASSETARIUM_TEST_SEED` and `ASSETARIUM_TEST_CLOCK` are test-only
@@ -15,12 +16,35 @@
 use crate::Global;
 
 #[derive(clap::Args, Debug)]
+#[command(group(
+    clap::ArgGroup::new("source")
+        .required(true)
+        .args(["from", "from_manifest"])
+))]
 pub struct Args {
     /// Pack ID, 2-48 characters of [a-z0-9-] (assigned by you, kept forever)
     pub pack: String,
     /// The pack folder to ingest (read only; nothing is written into it)
     #[arg(long)]
-    pub from: PathBuf,
+    pub from: Option<PathBuf>,
+    /// Ingest a release whose files are gone, from a listing (no root is written)
+    #[arg(long)]
+    pub from_manifest: Option<PathBuf>,
+    /// Listing format: assetarium, okf or hashlist
+    #[arg(long, requires = "from_manifest", default_value = "assetarium")]
+    pub format: String,
+    /// Folder holding the same bytes (for example a later release), read for the listing's references
+    #[arg(long, requires = "from_manifest")]
+    pub refs_from: Option<PathBuf>,
+    /// Add even when reference-bearing files have no references (grouping will differ)
+    #[arg(long, requires = "from_manifest")]
+    pub allow_missing_refs: bool,
+    /// Stop reading --refs-from after this many seconds; the same command continues (exit 6)
+    #[arg(long, requires = "refs_from")]
+    pub budget_secs: Option<u64>,
+    /// Forget the saved walk of --refs-from and walk it again
+    #[arg(long, requires = "refs_from")]
+    pub rescan: bool,
     /// Release version label, e.g. 1.0.0
     #[arg(long)]
     pub version: String,
@@ -45,12 +69,26 @@
 }
 
 pub fn run(global: &Global, args: Args) -> ExitCode {
+    if args.from_manifest.is_some() {
+        // WP-32: listing form (`ingest::pack_add_listed_with`, `update::stage::borrow_refs`).
+        let _ = (
+            args.format,
+            args.refs_from,
+            args.allow_missing_refs,
+            args.budget_secs,
+            args.rescan,
+        );
+        return crate::not_yet(global, "pack add --from-manifest", "WP-32");
+    }
+    let Some(from) = args.from else {
+        return crate::not_yet(global, "pack add", "WP-32");
+    };
     support::run(global, |cfg| {
         let pack: PackId = args.pack.parse().map_err(map_core)?;
         let version: ReleaseVersion = args.version.parse().map_err(map_core)?;
         let req = PackAddRequest {
             pack,
-            from: args.from,
+            from,
             version,
             title: args.title,
             publisher: args.publisher,
--- a/justfile	2026-11-17 20:45:15.600409249 -0600
+++ b/justfile	2026-11-17 21:06:44.306881714 -0600
@@ -41,6 +41,13 @@
 oracle-kaykit ROOT OKF *ARGS:
     cargo run -q --release -p asset-core --example oracle_kaykit -- "{{ROOT}}" "{{OKF}}" {{ARGS}}
 
-# Phase 3 acceptance: v5 -> v6.1 replay (implementation-plan §5.6); not in ci
-replay-s1 OKF V61ROOT:
-    @echo "replay-s1 arrives with WP-31/WP-32 (Phase 3)"
+# Phase 3 acceptance, core level (WP-31): v5 -> v6.1 replay from listings, no asset file read
+# (implementation-plan §5.6, §18.10). DIR holds v5.okf.ndjson, v61.manifest.ndjson, refs.ndjson,
+# subpacks.yaml. Exit 0 = every number matches, 1 = mismatch. Not in ci.
+replay-s1-core DIR *ARGS:
+    cargo run -q --release -p asset-core --example replay_s1 -- "{{DIR}}" {{ARGS}}
+
+# Phase 3 acceptance, end to end (WP-32): pack add --from-manifest, pack update staging, apply,
+# index, through the asset-catalog API in a temporary catalog. Same DIR, same numbers. Not in ci.
+replay-s1 DIR *ARGS:
+    cargo run -q --release -p asset-catalog --example replay_s1 -- "{{DIR}}" {{ARGS}}
--- a/crates/asset-catalog/Cargo.toml	2026-11-17 20:45:13.753983779 -0600
+++ b/crates/asset-catalog/Cargo.toml	2026-11-17 21:06:44.307294377 -0600
@@ -19,6 +19,8 @@
 blake3.workspace = true
 toml_edit = "0.23"
 globset = "0.4"
+# WP-32: parallel hashing in update::stage::hash_folder (contract v4 §18.6)
+rayon = "1"
 schemars = { version = "1", optional = true }
 
 [dev-dependencies]
```
