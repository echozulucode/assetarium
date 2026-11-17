//! WP-14: ledger first mint, guard and writer (implementation-plan §4.4, §5.5, §13).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;
use std::time::Duration;

use asset_core::clock::FixedClock;
use asset_core::error::{CoreError, GuardError};
use asset_core::group::{group_release, GroupFile, GroupResult};
use asset_core::id::IdMinter;
use asset_core::ledger::guard;
use asset_core::ledger::write::{
    commit_release, committed_release, first_mint, manifest_path, pending_manifests,
    FirstMintInput, LedgerSnapshot,
};
use asset_core::ledger::{Ledger, LedgerStatus};
use asset_core::lock::CatalogLock;
use asset_core::manifest::Manifest;
use asset_core::pack::PackYaml;
use asset_core::relpath::RelPath;
use asset_core::rules::RulePack;
use asset_core::scan::{scan, ScanOptions};
use asset_core::types::{AssetId, PackId, ReleaseVersion, SubpackId};

fn put(root: &Path, rel: &str, bytes: &[u8]) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, bytes).unwrap();
}

fn clock() -> FixedClock {
    FixedClock("2026-11-20T10:00:00Z".into())
}

fn long_stem() -> String {
    "L".repeat(100)
}

fn tree(root: &Path) {
    let d = "KayKit Dungeon";
    put(
        root,
        &format!("{d}/Assets/gltf/banner_blue.gltf"),
        br#"{"buffers":[{"uri":"banner_blue.bin"}],"images":[{"uri":"tex.png"}]}"#,
    );
    put(root, &format!("{d}/Assets/gltf/banner_blue.bin"), b"bin");
    put(root, &format!("{d}/Assets/gltf/tex.png"), b"png-gltf");
    put(root, &format!("{d}/Assets/fbx/banner_blue.fbx"), b"fbx");
    put(root, &format!("{d}/Assets/fbx/atlas.png"), b"png-fbx");
    put(
        root,
        &format!("{d}/Assets/obj/crate.obj"),
        b"mtllib crate.mtl\nv 0 0 0\n",
    );
    put(
        root,
        &format!("{d}/Assets/obj/crate.mtl"),
        b"newmtl m\nmap_Kd skin.png\n",
    );
    put(root, &format!("{d}/Assets/obj/skin.png"), b"png-obj");
    put(
        root,
        &format!("{d}/Assets/gltf/{}.gltf", long_stem()),
        b"{}",
    );
    // Empty handle stem (no ASCII after slugging).
    put(root, &format!("{d}/sounds/\u{3042}\u{3044}.wav"), b"wav");
    // Handle collision: wood.png and wood.wav share the handle name `wood`.
    put(root, &format!("{d}/art/wood.png"), b"wood-png");
    put(root, &format!("{d}/art/wood.wav"), b"wood-wav");
    // Root-level file.
    put(root, "License.txt", b"cc0");
}

struct Fx {
    manifest: Manifest,
    groups: GroupResult,
    yaml: PackYaml,
    slug: String,
}

fn fixture_with(version: &str, seq: u64, extra: Option<(&str, &[u8])>) -> Fx {
    let d = tempfile::tempdir().unwrap();
    tree(d.path());
    if let Some((p, b)) = extra {
        put(d.path(), p, b);
    }
    let opts = ScanOptions::default();
    let s = scan(d.path(), &opts, &clock()).unwrap();
    let pack: PackId = "kay-pack".parse().unwrap();
    let manifest =
        Manifest::from_scan(pack.clone(), version.parse().unwrap(), seq, &s, &opts, None);
    let map = manifest.header.subpacks.clone();
    let slug = map["KayKit Dungeon"].to_string();
    let files: Vec<GroupFile> = manifest
        .entries
        .iter()
        .map(|e| GroupFile {
            path: e.path.clone(),
            size: e.size,
            hash: None, // exercise the manifest lookup
        })
        .collect();
    let sp = |p: &RelPath| -> SubpackId { map[p.top().unwrap_or("")].clone() };
    let root = d.path().to_owned();
    let groups = group_release(&files, &sp, &RulePack::default_pack(), &mut |p| {
        fs::read(root.join(p.as_str()))
    });
    Fx {
        manifest,
        groups,
        yaml: PackYaml::new(pack),
        slug,
    }
}

fn fixture() -> Fx {
    fixture_with("1.0.0", 1, None)
}

fn mint_with(fx: &Fx, seed: u64, groups: &GroupResult) -> Ledger {
    let mut minter = IdMinter::seeded(seed);
    first_mint(FirstMintInput {
        groups,
        manifest: &fx.manifest,
        pack_yaml: &fx.yaml,
        clock: &clock(),
        minter: &mut minter,
        id_taken: &|_| false,
        handle_issued: &|_| false,
    })
    .unwrap()
}

fn mint(fx: &Fx) -> Ledger {
    mint_with(fx, 7, &fx.groups)
}

fn entry<'a>(l: &'a Ledger, key: &str) -> &'a asset_core::ledger::LedgerEntry {
    l.entries.iter().find(|e| e.key == key).unwrap_or_else(|| {
        panic!(
            "no key {key}: {:?}",
            l.entries.iter().map(|e| &e.key).collect::<Vec<_>>()
        )
    })
}

fn guard_err(r: Result<impl std::fmt::Debug, CoreError>) -> GuardError {
    match r {
        Err(CoreError::Guard(g)) => g,
        other => panic!("expected a GuardError, got {other:?}"),
    }
}

fn catalog() -> tempfile::TempDir {
    tempfile::tempdir().unwrap()
}

// ---- first mint -------------------------------------------------------------------------------

#[test]
fn first_mint_kaykit_shape() {
    let fx = fixture();
    let l = mint(&fx);
    let slug = &fx.slug;
    assert_eq!(l.header.pack.as_str(), "kay-pack");
    assert_eq!(l.header.release.as_str(), "1.0.0");
    assert_eq!((l.header.seq, l.header.prev.is_none()), (1, true));
    assert_eq!(l.header.created, "2026-11-20T10:00:00Z");
    assert_eq!(l.header.assets, l.entries.len());
    assert_eq!((l.header.active, l.header.tombstoned), (l.entries.len(), 0));
    assert!(l.entries.windows(2).all(|w| w[0].id < w[1].id));
    assert!(l.entries.iter().all(|e| e.status == LedgerStatus::Active
        && e.first_seen == e.last_seen
        && e.changed_in.is_none()));

    // banner_blue: gltf + fbx representations, companions by format.
    let b = entry(&l, "assets/banner_blue");
    assert_eq!(b.name, "banner_blue");
    assert_eq!(b.media, "model");
    assert_eq!(b.handle.as_str(), format!("kay-pack/{slug}/banner_blue"));
    assert_eq!(b.reps.keys().collect::<Vec<_>>(), ["fbx", "gltf"]);
    assert_eq!(
        b.reps["gltf"].p,
        "KayKit Dungeon/Assets/gltf/banner_blue.gltf"
    );
    assert!(b.reps["gltf"].h.to_string().starts_with("b3:"));
    let g: Vec<_> = b.companions["gltf"]
        .iter()
        .map(|c| (c.p.as_str(), c.via.as_str()))
        .collect();
    assert_eq!(
        g,
        [
            ("KayKit Dungeon/Assets/gltf/banner_blue.bin", "ref"),
            ("KayKit Dungeon/Assets/gltf/tex.png", "ref")
        ]
    );
    let f: Vec<_> = b.companions["fbx"]
        .iter()
        .map(|c| (c.p.as_str(), c.via.as_str()))
        .collect();
    assert_eq!(f, [("KayKit Dungeon/Assets/fbx/atlas.png", "sibling")]);

    // crate: obj with mtl and the texture the mtl names.
    let c = entry(&l, "assets/crate");
    assert_eq!(c.reps.keys().collect::<Vec<_>>(), ["obj"]);
    let o: Vec<_> = c.companions["obj"].iter().map(|c| c.p.as_str()).collect();
    assert_eq!(
        o,
        [
            "KayKit Dungeon/Assets/obj/crate.mtl",
            "KayKit Dungeon/Assets/obj/skin.png"
        ]
    );

    // Orphan companions are never assets; companion files are not assets either.
    assert!(!l
        .entries
        .iter()
        .any(|e| e.key.ends_with(".bin") || e.key.ends_with(".mtl")));
    assert!(!l
        .entries
        .iter()
        .any(|e| e.key.contains("tex.png") || e.key.contains("skin.png")));

    // Root-level file: `_root` sub-pack, alias `root`.
    let r = entry(&l, "license.txt");
    assert_eq!(r.subpack.as_str(), "_root");
    assert_eq!(r.handle.as_str(), "kay-pack/root/license");
    assert_eq!((r.name.as_str(), r.media.as_str()), ("License", "document"));

    // Long stem truncated to 92 characters.
    let long = entry(&l, &format!("assets/{}", long_stem().to_lowercase()));
    assert_eq!(long.handle.name(), "l".repeat(92));
    assert_eq!(long.name, long_stem());

    // Empty stem falls back to a-<last 4 of the ID>.
    let e = entry(&l, "sounds/\u{3042}\u{3044}.wav");
    assert_eq!(e.handle.name(), format!("a-{}", e.id.suffix4()));

    // Handle collision: the later key takes `-2`.
    assert_eq!(entry(&l, "art/wood.png").handle.name(), "wood");
    assert_eq!(entry(&l, "art/wood.wav").handle.name(), "wood-2");

    // Handles and IDs unique.
    guard::check_ledger(&l).unwrap();
    guard::check_handles(&l, &[]).unwrap();
}

#[test]
fn alias_from_pack_yaml() {
    let mut fx = fixture();
    let d = tempfile::tempdir().unwrap();
    let y = d.path().join("pack.yaml");
    fs::write(
        &y,
        format!(
            "assetarium: 1\npack: kay-pack\nsubpacks:\n  {}: {{ alias: dungeon }}\n",
            fx.slug
        ),
    )
    .unwrap();
    fx.yaml = PackYaml::load(&y).unwrap();
    let l = mint(&fx);
    assert_eq!(
        entry(&l, "assets/banner_blue").handle.as_str(),
        "kay-pack/dungeon/banner_blue"
    );
    // `_root` keeps its default alias.
    assert_eq!(entry(&l, "license.txt").handle.alias(), "root");
}

#[test]
fn issued_handles_and_taken_ids_are_respected() {
    let fx = fixture();
    let base = mint(&fx);
    // Re-mint with every handle of the first run already issued elsewhere, and its IDs taken.
    let ids: BTreeSet<String> = base.entries.iter().map(|e| e.id.to_string()).collect();
    let handles: BTreeSet<String> = base.entries.iter().map(|e| e.handle.to_string()).collect();
    let mut minter = IdMinter::seeded(7);
    let l = first_mint(FirstMintInput {
        groups: &fx.groups,
        manifest: &fx.manifest,
        pack_yaml: &fx.yaml,
        clock: &clock(),
        minter: &mut minter,
        id_taken: &|id| ids.contains(id.as_str()),
        handle_issued: &|h| handles.contains(h),
    })
    .unwrap();
    assert!(l.entries.iter().all(|e| !ids.contains(e.id.as_str())));
    assert!(l
        .entries
        .iter()
        .all(|e| !handles.contains(e.handle.as_str())));
    assert_eq!(
        entry(&l, "assets/banner_blue").handle.name(),
        "banner_blue-2"
    );
    assert_eq!(entry(&l, "art/wood.png").handle.name(), "wood-3");
    assert_eq!(entry(&l, "art/wood.wav").handle.name(), "wood-4");
    guard::check_handles(&l, &[&base]).unwrap();
    guard::check_minted_ids(
        &l.entries.iter().map(|e| e.id.clone()).collect::<Vec<_>>(),
        &[&base],
    )
    .unwrap();
}

// ---- determinism ------------------------------------------------------------------------------

#[test]
fn byte_identical_and_stable_under_shuffle() {
    let fx = fixture();
    let a = mint(&fx).to_bytes();
    let b = mint(&fx).to_bytes();
    assert_eq!(a, b);
    assert!(a.ends_with(b"\n") && !a.contains(&b'\r'));

    let mut shuffled = fx.groups.clone();
    shuffled.assets.reverse();
    shuffled.file_refs.reverse();
    for asset in &mut shuffled.assets {
        asset.representations.reverse();
        for list in asset.companions.values_mut() {
            list.reverse();
        }
    }
    assert_eq!(a, mint_with(&fx, 7, &shuffled).to_bytes());
    // A different seed gives different IDs.
    assert_ne!(a, mint_with(&fx, 8, &fx.groups).to_bytes());
}

#[test]
fn read_round_trips_byte_identical() {
    let fx = fixture();
    let l = mint(&fx);
    let d = catalog();
    let p = d.path().join("assets.ndjson");
    fs::write(&p, l.to_bytes()).unwrap();
    let s = Ledger::read_snapshot(&p).unwrap();
    assert_eq!(s.ledger, l);
    assert_eq!(s.ledger.to_bytes(), l.to_bytes());
    assert_eq!(s.hash, asset_core::types::BlobHash::of(&l.to_bytes()));
    assert_eq!(Ledger::read(&p).unwrap(), l);
}

// ---- read refusals ----------------------------------------------------------------------------

#[test]
fn read_refusals_with_line_numbers() {
    let fx = fixture();
    let l = mint(&fx);
    let text = String::from_utf8(l.to_bytes()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let d = catalog();
    let p = d.path().join("assets.ndjson");

    // Newer format.
    fs::write(&p, "{\"$ledger\":2,\"pack\":\"x\"}\n").unwrap();
    assert!(matches!(
        guard_err(Ledger::read(&p)),
        GuardError::NewerFormat {
            found: 2,
            supported: 1,
            ..
        }
    ));

    // Counts mismatch (header says one more asset).
    let mut bad = l.clone();
    bad.header.assets += 1;
    fs::write(&p, bad.to_bytes()).unwrap();
    match Ledger::read(&p) {
        Err(CoreError::Manifest { line: 1, msg, .. }) => assert!(msg.contains("counts"), "{msg}"),
        o => panic!("{o:?}"),
    }
    let mut bad = l.clone();
    bad.header.tombstoned += 1;
    fs::write(&p, bad.to_bytes()).unwrap();
    assert!(Ledger::read(&p).is_err());

    // Garbage line.
    let mut v: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
    v[3] = "{not json".into();
    fs::write(&p, v.join("\n") + "\n").unwrap();
    assert!(matches!(
        Ledger::read(&p),
        Err(CoreError::Manifest { line: 4, .. })
    ));

    // Unsorted ids.
    let mut v: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
    v.swap(2, 3);
    fs::write(&p, v.join("\n") + "\n").unwrap();
    assert!(matches!(
        Ledger::read(&p),
        Err(CoreError::Manifest { line: 4, .. })
    ));

    // Duplicate id.
    let mut v: Vec<String> = lines.iter().map(|s| (*s).to_owned()).collect();
    v[3] = v[2].clone();
    fs::write(&p, v.join("\n") + "\n").unwrap();
    assert!(matches!(
        Ledger::read(&p),
        Err(CoreError::Manifest { line: 4, .. })
    ));

    // Not a ledger.
    fs::write(&p, "{\"x\":1}\n").unwrap();
    assert!(matches!(
        Ledger::read(&p),
        Err(CoreError::Manifest { line: 1, .. })
    ));
}

// ---- writer guard -----------------------------------------------------------------------------

fn next_of(snap: &LedgerSnapshot) -> Ledger {
    let mut n = snap.ledger.clone();
    n.header.prev = Some(snap.hash);
    n.header.release = "1.1.0".parse().unwrap();
    n.header.seq = 2;
    n
}

#[test]
fn write_first_then_rewrite_chain() {
    let fx = fixture();
    let l = mint(&fx);
    let d = catalog();
    let lock = CatalogLock::acquire_default(d.path()).unwrap();
    let p = d.path().join("packs/kay-pack/assets.ndjson");
    Ledger::write(&p, None, &l, false, &lock).unwrap();
    assert_eq!(fs::read(&p).unwrap(), l.to_bytes());
    let snap = Ledger::read_snapshot(&p).unwrap();

    // Wrong chain: prev not set.
    let mut n = next_of(&snap);
    n.header.prev = None;
    assert!(matches!(
        Ledger::write(&p, Some(&snap), &n, true, &lock),
        Err(CoreError::Invalid(_))
    ));

    let n = next_of(&snap);
    Ledger::write(&p, Some(&snap), &n, true, &lock).unwrap();
    assert_eq!(Ledger::read(&p).unwrap().header.seq, 2);
    // No temp file left behind.
    let names: Vec<_> = fs::read_dir(p.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["assets.ndjson"]);
}

#[test]
fn refuses_ledger_changed() {
    let fx = fixture();
    let l = mint(&fx);
    let d = catalog();
    let lock = CatalogLock::acquire_default(d.path()).unwrap();
    let p = d.path().join("assets.ndjson");
    Ledger::write(&p, None, &l, false, &lock).unwrap();
    let snap = Ledger::read_snapshot(&p).unwrap();
    // Someone else rewrote it.
    let mut other = l.clone();
    other.header.created = "2030-01-01T00:00:00Z".into();
    fs::write(&p, other.to_bytes()).unwrap();
    let g = guard_err(Ledger::write(&p, Some(&snap), &next_of(&snap), true, &lock));
    match g {
        GuardError::LedgerChanged { expected, found } => {
            assert_eq!(expected, snap.hash);
            assert_eq!(found, asset_core::types::BlobHash::of(&other.to_bytes()));
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(fs::read(&p).unwrap(), other.to_bytes(), "file untouched");
    // `prev: None` over an existing file is refused too.
    assert!(matches!(
        guard_err(Ledger::write(&p, None, &l, false, &lock)),
        GuardError::FileChanged(_)
    ));
}

#[test]
fn refuses_ledger_missing() {
    let fx = fixture();
    let l = mint(&fx);
    let d = catalog();
    let lock = CatalogLock::acquire_default(d.path()).unwrap();
    let p = d.path().join("assets.ndjson");
    // Absent while a committed manifest exists.
    assert!(matches!(
        guard_err(Ledger::write(&p, None, &l, true, &lock)),
        GuardError::LedgerMissing(pack) if pack.as_str() == "kay-pack"
    ));
    assert!(!p.exists());
    // Read, then deleted before the write.
    Ledger::write(&p, None, &l, false, &lock).unwrap();
    let snap = Ledger::read_snapshot(&p).unwrap();
    fs::remove_file(&p).unwrap();
    assert!(matches!(
        guard_err(Ledger::write(&p, Some(&snap), &next_of(&snap), true, &lock)),
        GuardError::LedgerMissing(_)
    ));
    assert!(!p.exists());
}

#[test]
fn refuses_id_dropped() {
    let fx = fixture();
    let l = mint(&fx);
    let d = catalog();
    let lock = CatalogLock::acquire_default(d.path()).unwrap();
    let p = d.path().join("assets.ndjson");
    Ledger::write(&p, None, &l, false, &lock).unwrap();
    let snap = Ledger::read_snapshot(&p).unwrap();
    let mut n = next_of(&snap);
    let dropped = n.entries.remove(2).id;
    n.recount();
    assert!(matches!(
        guard_err(Ledger::write(&p, Some(&snap), &n, true, &lock)),
        GuardError::IdDropped(id) if id == dropped
    ));
    assert_eq!(fs::read(&p).unwrap(), l.to_bytes());
    // Tombstoning instead of dropping is accepted.
    let mut n = next_of(&snap);
    n.entries[2].status = LedgerStatus::Tombstoned;
    n.recount();
    Ledger::write(&p, Some(&snap), &n, true, &lock).unwrap();
}

#[test]
fn refuses_counts_mismatch_on_write() {
    let fx = fixture();
    let l = mint(&fx);
    let d = catalog();
    let lock = CatalogLock::acquire_default(d.path()).unwrap();
    let p = d.path().join("assets.ndjson");
    let mut bad = l.clone();
    bad.header.active -= 1;
    assert!(matches!(
        Ledger::write(&p, None, &bad, false, &lock),
        Err(CoreError::Invalid(m)) if m.contains("counts")
    ));
    assert!(!p.exists());
}

#[test]
fn refuses_locked() {
    let d = catalog();
    let _held = CatalogLock::acquire_default(d.path()).unwrap();
    // A writer needs a `CatalogLock` to call `Ledger::write`; a second one cannot be had.
    let r = CatalogLock::acquire(d.path(), Duration::from_millis(100));
    assert!(matches!(guard_err(r), GuardError::Locked));
}

// ---- pure guard assertions --------------------------------------------------------------------

#[test]
fn guard_id_collision() {
    let fx = fixture();
    let l = mint(&fx);
    let existing = l.entries[0].id.clone();
    let fresh: AssetId = "ast_00000000".parse().unwrap();
    assert!(matches!(
        guard_err(guard::check_minted_ids(&[fresh.clone(), existing.clone()], &[&l])),
        GuardError::IdCollision(id) if id == existing
    ));
    guard::check_minted_ids(&[fresh], &[&l]).unwrap();
    // A tombstoned ID still counts.
    let mut t = l.clone();
    t.entries[0].status = LedgerStatus::Tombstoned;
    assert!(matches!(
        guard_err(guard::check_minted_ids(&[existing], &[&t])),
        GuardError::IdCollision(_)
    ));
}

#[test]
fn guard_ids_unique() {
    let fx = fixture();
    let mut l = mint(&fx);
    l.entries[1].id = l.entries[0].id.clone();
    assert!(matches!(
        guard_err(guard::check_unique_ids(&l)),
        GuardError::IdOnTwoAssets(_)
    ));
}

#[test]
fn guard_handle_reissued() {
    let fx = fixture();
    let a = mint(&fx);
    // Another ledger (another seed: other IDs) that reuses handles of `a`.
    let b = mint_with(&fx, 99, &fx.groups);
    assert!(matches!(
        guard_err(guard::check_handles(&b, &[&a])),
        GuardError::HandleReissued(_)
    ));
    // The same asset keeping its handle is fine.
    guard::check_handles(&a, &[&a]).unwrap();
    // Two assets in one ledger with one handle.
    let mut dup = a.clone();
    dup.entries[1].handle = dup.entries[0].handle.clone();
    assert!(matches!(
        guard_err(guard::check_handles(&dup, &[])),
        GuardError::HandleReissued(_)
    ));
    // An old handle of one asset taken by another.
    let mut old = a.clone();
    let h = old.entries[0].handle.clone();
    old.entries[1].old_handles.push(h);
    assert!(matches!(
        guard_err(guard::check_handles(&old, &[])),
        GuardError::HandleReissued(_)
    ));
    // A handle disappearing from its asset (not moved to old_handles) is a reissue risk.
    let mut lost = a.clone();
    lost.entries[0].handle = lost.entries[1]
        .old_handles
        .first()
        .cloned()
        .unwrap_or_else(|| "kay-pack/root/replacement".parse().unwrap());
    assert!(matches!(
        guard_err(guard::check_handles_kept(&a, &lost)),
        GuardError::HandleReissued(_)
    ));
    // Moving it to old_handles is fine.
    let mut moved = a.clone();
    let prev_handle = moved.entries[0].handle.clone();
    moved.entries[0].handle = "kay-pack/root/replacement".parse().unwrap();
    moved.entries[0].old_handles.push(prev_handle);
    guard::check_handles_kept(&a, &moved).unwrap();
}

// ---- commit point -----------------------------------------------------------------------------

#[test]
fn commit_point_crash_and_retry() {
    let d = catalog();
    let pack_dir = d.path().join("packs/kay-pack");
    let ledger_path = pack_dir.join("assets.ndjson");
    let lock = CatalogLock::acquire_default(d.path()).unwrap();

    // Release 1.0.0 (seq 1): committed normally.
    let fx1 = fixture();
    let l1 = mint(&fx1);
    let m1 = fx1.manifest.to_bytes(&clock()).unwrap();
    commit_release(&pack_dir, &m1, None, &l1, &lock).unwrap();
    assert!(pending_manifests(&pack_dir, Some(&l1.header))
        .unwrap()
        .is_empty());
    assert_eq!(
        committed_release(&ledger_path).unwrap(),
        Some(("1.0.0".parse::<ReleaseVersion>().unwrap(), 1))
    );

    // Release 1.1.0 (seq 2): crash after the manifest rename, before the ledger rename.
    let fx2 = fixture_with("1.1.0", 2, Some(("KayKit Dungeon/art/new.png", b"new")));
    let m2 = fx2.manifest.to_bytes(&clock()).unwrap();
    let snap = Ledger::read_snapshot(&ledger_path).unwrap();
    let mut l2 = snap.ledger.clone();
    l2.header.prev = Some(snap.hash);
    l2.header.release = "1.1.0".parse().unwrap();
    l2.header.seq = 2;
    let v2 = manifest_path(&pack_dir, &"1.1.0".parse().unwrap());
    asset_core::lock::atomic_write(&v2, &m2).unwrap(); // the crash point

    // The state after the crash: ledger untouched, manifest pending, current release still 1.0.0.
    assert_eq!(fs::read(&ledger_path).unwrap(), snap_bytes(&snap));
    let pending = pending_manifests(&pack_dir, Some(&snap.ledger.header)).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].0.as_str(), "1.1.0");
    assert_eq!(pending[0].1, 2);
    assert_eq!(pending[0].2, v2);
    assert_eq!(
        committed_release(&ledger_path).unwrap().unwrap().0.as_str(),
        "1.0.0"
    );

    // Retry with the same staged bytes: overwrites the pending manifest and commits.
    commit_release(&pack_dir, &m2, Some(&snap), &l2, &lock).unwrap();
    assert!(
        pending_manifests(&pack_dir, Some(&Ledger::read(&ledger_path).unwrap().header))
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        committed_release(&ledger_path).unwrap(),
        Some(("1.1.0".parse().unwrap(), 2))
    );
    assert_eq!(fs::read(&v2).unwrap(), m2);

    // A retry that restages different bytes over a pending manifest also succeeds (the pending one
    // is never trusted) ...
    // ... but a committed manifest is immutable.
    let snap2 = Ledger::read_snapshot(&ledger_path).unwrap();
    let mut l3 = snap2.ledger.clone();
    l3.header.prev = Some(snap2.hash);
    let mut tampered = m2.clone();
    tampered.extend_from_slice(b"\n");
    assert!(matches!(
        commit_release(&pack_dir, &tampered, Some(&snap2), &l3, &lock),
        Err(CoreError::Invalid(_))
    ));
}

fn snap_bytes(s: &LedgerSnapshot) -> Vec<u8> {
    s.ledger.to_bytes()
}

#[test]
fn commit_release_guard_failure_writes_no_manifest() {
    let d = catalog();
    let pack_dir = d.path().join("packs/kay-pack");
    let lock = CatalogLock::acquire_default(d.path()).unwrap();
    let fx = fixture();
    let l = mint(&fx);
    let m = fx.manifest.to_bytes(&clock()).unwrap();
    commit_release(&pack_dir, &m, None, &l, &lock).unwrap();
    let snap = Ledger::read_snapshot(&pack_dir.join("assets.ndjson")).unwrap();

    let fx2 = fixture_with("1.1.0", 2, None);
    let m2 = fx2.manifest.to_bytes(&clock()).unwrap();
    let mut n = next_of(&snap);
    n.entries.pop();
    n.recount();
    assert!(matches!(
        guard_err(commit_release(&pack_dir, &m2, Some(&snap), &n, &lock)),
        GuardError::IdDropped(_)
    ));
    assert!(pending_manifests(&pack_dir, Some(&snap.ledger.header))
        .unwrap()
        .is_empty());
    // Pack without a ledger: every manifest is pending.
    let p2 = d.path().join("packs/none");
    assert!(pending_manifests(&p2, None).unwrap().is_empty());
}

/// WP-18c M1: `prev: None` against a pack that already has a ledger refuses before anything is
/// written; the committed manifest keeps its bytes.
#[test]
fn commit_release_first_mint_refuses_existing_ledger_without_touching_manifest() {
    let d = catalog();
    let pack_dir = d.path().join("packs/kay-pack");
    let lock = CatalogLock::acquire_default(d.path()).unwrap();
    let fx = fixture();
    let l = mint(&fx);
    let m = fx.manifest.to_bytes(&clock()).unwrap();
    commit_release(&pack_dir, &m, None, &l, &lock).unwrap();
    let mpath = manifest_path(&pack_dir, &"1.0.0".parse().unwrap());
    let before = fs::read(&mpath).unwrap();

    let fx2 = fixture_with("1.0.0", 1, Some(("KayKit Dungeon/art/other.png", b"other")));
    let m2 = fx2.manifest.to_bytes(&clock()).unwrap();
    assert_ne!(m, m2);
    assert!(matches!(
        guard_err(commit_release(&pack_dir, &m2, None, &l, &lock)),
        GuardError::FileChanged(_)
    ));
    assert_eq!(fs::read(&mpath).unwrap(), before);
}

/// WP-18c M1: a non-NotFound error reading the existing manifest is a refusal, not a skip.
/// (A directory where the manifest should be gives a read error that is not NotFound.)
#[test]
fn commit_release_unreadable_existing_manifest_is_refused() {
    let d = catalog();
    let pack_dir = d.path().join("packs/kay-pack");
    let lock = CatalogLock::acquire_default(d.path()).unwrap();
    let fx = fixture();
    let l = mint(&fx);
    let m = fx.manifest.to_bytes(&clock()).unwrap();
    commit_release(&pack_dir, &m, None, &l, &lock).unwrap();
    let snap = Ledger::read_snapshot(&pack_dir.join("assets.ndjson")).unwrap();

    let fx2 = fixture_with("1.1.0", 2, None);
    let m2 = fx2.manifest.to_bytes(&clock()).unwrap();
    let n = next_of(&snap);
    let v2 = manifest_path(&pack_dir, &"1.1.0".parse().unwrap());
    fs::create_dir_all(&v2).unwrap();
    assert!(matches!(
        commit_release(&pack_dir, &m2, Some(&snap), &n, &lock),
        Err(CoreError::Io(_))
    ));
}
