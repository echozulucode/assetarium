//! WP-32: staging, apply, reports, listings, resumable hashing, `pack diff`, `pack regroup`.
//! Contract: implementation-plan §5.7 and §18 (contract v4).
//!
//! Tests that exercise `apply` use `Env::fake_stage` (a staged update built without reconcile), so
//! they do not depend on WP-31. Tests that run the real `stage_update` / `stage_regroup` need
//! WP-31's reconcile and sub-pack identity and carry the marker `needs WP-31` on their `#[ignore]`.

#[path = "fixtures/wp32/common.rs"]
mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use asset_catalog::update::apply::{self, ApplyRequest};
use asset_catalog::update::report::{self, AttentionCode, ReportKind, UpdateReport};
use asset_catalog::update::stage::{
    self, HashCache, HashCacheEntry, HashOutcome, HashRequest, ListingFormat, RefsTable,
    ReleaseInput, StageEnv, StageOutcome, StageRequest, STAGED_LEDGER, STAGED_MANIFEST,
    STAGED_REPORT,
};
use asset_catalog::CatalogError;
use asset_core::clock::FixedClock;
use asset_core::error::GuardError;
use asset_core::id::IdMinter;
use asset_core::ledger::{Ledger, LedgerStatus};
use asset_core::lock::CatalogLock;
use asset_core::manifest::kind_key;
use asset_core::pack::PackYaml;
use asset_core::scan::{self, ScanOptions};
use asset_core::types::{BlobHash, PackId, Sha256Hash, SubpackId};
use asset_core::{CoreError, RelPath};
use common::{Env, CLOCK, PACK};

fn apply_req(staged_dir: &Path, accept: &[&str]) -> ApplyRequest {
    ApplyRequest {
        pack: PACK.parse().unwrap(),
        report: staged_dir.join(STAGED_REPORT),
        accept_tombstones: accept
            .iter()
            .map(|s| s.parse::<SubpackId>().unwrap())
            .collect(),
        relink: false,
        kind: ReportKind::Update,
    }
}

fn guard_of(e: &CatalogError) -> &GuardError {
    match e {
        CatalogError::Core(CoreError::Guard(g)) => g,
        other => panic!("expected a guard error, got {other:?}"),
    }
}

fn v2_of(env: &Env, v1: &Path) -> PathBuf {
    let v2 = env.dir("src/v2");
    common::copy_tree(v1, &v2);
    fs::write(
        v2.join("License.txt"),
        "Test license text, second edition.\n",
    )
    .unwrap();
    v2
}

/// BLAKE3 of every file under `root` plus the file list, for "nothing changed" checks.
fn tree_digest(root: &Path) -> BTreeMap<String, BlobHash> {
    common::walkdir_files(root)
        .into_iter()
        .map(|p| {
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .to_string_lossy()
                .replace('\\', "/");
            (rel, BlobHash::of(&fs::read(&p).unwrap()))
        })
        .collect()
}

fn slug_of(folder: &str) -> SubpackId {
    asset_core::slug::slugify(folder).parse().unwrap()
}

// ------------------------------------------------------------------------------------------
// Apply (no reconcile needed)
// ------------------------------------------------------------------------------------------

#[test]
fn apply_writes_the_staged_bytes() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let r = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap();
    assert!(r.applied);
    assert_eq!(r.release, "2.0.0");
    assert_eq!(r.seq, 2);
    let pack_dir = env.pack_dir(PACK);
    assert_eq!(
        fs::read(pack_dir.join("assets.ndjson")).unwrap(),
        fs::read(staged.dir.join(STAGED_LEDGER)).unwrap()
    );
    assert_eq!(
        fs::read(pack_dir.join("releases/2.0.0.manifest.ndjson")).unwrap(),
        fs::read(staged.dir.join(STAGED_MANIFEST)).unwrap()
    );
    assert_eq!(
        r.ledger,
        BlobHash::of(&fs::read(pack_dir.join("assets.ndjson")).unwrap()).to_string()
    );
    // The previous release stays as it was, and the index follows the commit.
    assert!(pack_dir.join("releases/1.0.0.manifest.ndjson").exists());
    assert!(
        r.warnings
            .iter()
            .all(|w| !w.starts_with("index_not_updated")),
        "{:?}",
        r.warnings
    );
}

#[test]
fn stale_report_names_each_input() {
    type Tweak = Box<dyn FnOnce(&Env, &Path, &Path)>;
    // (input name, tweak(env, v1, staging dir)). `v1` is the folder of the first release.
    let cases: Vec<(&str, Tweak)> = vec![
        (
            "prev_ledger",
            Box::new(|env: &Env, v1: &Path, _dir: &Path| {
                // Another update is staged from the same release and applied first.
                let v3 = env.dir("src/v3");
                common::copy_tree(v1, &v3);
                fs::write(v3.join("License.txt"), "third\n").unwrap();
                let other = env.fake_stage("3.0.0", &v3, |_| {});
                apply::apply(&env.cfg, &apply_req(&other.dir, &[])).unwrap();
            }),
        ),
        (
            "prev_manifest",
            Box::new(|env: &Env, _v1: &Path, _dir: &Path| {
                let p = env.pack_dir(PACK).join("releases/1.0.0.manifest.ndjson");
                let mut b = fs::read(&p).unwrap();
                b.push(b'\n');
                fs::write(p, b).unwrap();
            }),
        ),
        (
            "manifest",
            Box::new(|_env: &Env, _v1: &Path, dir: &Path| {
                let p = dir.join(STAGED_MANIFEST);
                let mut b = fs::read(&p).unwrap();
                b.push(b'\n');
                fs::write(p, b).unwrap();
            }),
        ),
        (
            "ledger",
            Box::new(|_env: &Env, _v1: &Path, dir: &Path| {
                let p = dir.join(STAGED_LEDGER);
                let mut b = fs::read(&p).unwrap();
                b.push(b'\n');
                fs::write(p, b).unwrap();
            }),
        ),
        (
            "rules",
            Box::new(|env: &Env, _v1: &Path, _dir: &Path| {
                // `rules:` changes the effective rule pack; it is reported before `pack_yaml`.
                let p = PackYaml::path_in(&env.catalog(), &PACK.parse().unwrap());
                let mut t = fs::read_to_string(&p).unwrap();
                assert!(!t.contains("rules:"));
                t.push_str("rules: kaykit\n");
                fs::write(p, t).unwrap();
            }),
        ),
        (
            "pack_yaml",
            Box::new(|env: &Env, _v1: &Path, _dir: &Path| {
                let p = PackYaml::path_in(&env.catalog(), &PACK.parse().unwrap());
                let t = fs::read_to_string(&p).unwrap();
                assert!(t.contains("title: Fixture"));
                fs::write(p, t.replace("title: Fixture", "title: Fixture, renamed")).unwrap();
            }),
        ),
        (
            "taxonomy",
            Box::new(|env: &Env, _v1: &Path, _dir: &Path| {
                fs::write(
                    env.catalog().join("taxonomy.yaml"),
                    "assetarium: 1\nversion: \"1\"\n",
                )
                .unwrap();
            }),
        ),
        (
            "tool",
            Box::new(|_env: &Env, _v1: &Path, dir: &Path| {
                let p = dir.join(STAGED_REPORT);
                let mut r = UpdateReport::read(&p).unwrap();
                r.inputs.tool = "assetarium-cli 0.0.1 contract 3".into();
                fs::write(p, r.to_bytes()).unwrap();
            }),
        ),
    ];
    for (want, tweak) in cases {
        let env = Env::new();
        let v1 = env.add_fixture(7);
        let v2 = v2_of(&env, &v1);
        let staged = env.fake_stage("2.0.0", &v2, |_| {});
        tweak(&env, &v1, &staged.dir);
        let pack_dir = env.pack_dir(PACK);
        let ledger_before = fs::read(pack_dir.join("assets.ndjson")).unwrap();
        let had_manifest = pack_dir.join("releases/2.0.0.manifest.ndjson").exists();
        let err = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap_err();
        match guard_of(&err) {
            GuardError::StaleReport { input } => assert_eq!(*input, want, "{err}"),
            other => panic!("{want}: expected StaleReport, got {other:?}"),
        }
        // Nothing was written.
        assert_eq!(
            fs::read(pack_dir.join("assets.ndjson")).unwrap(),
            ledger_before,
            "{want}"
        );
        assert_eq!(
            pack_dir.join("releases/2.0.0.manifest.ndjson").exists(),
            had_manifest,
            "{want}"
        );
    }
}

#[test]
fn second_apply_is_stale() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap();
    let err = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap_err();
    assert!(
        matches!(
            guard_of(&err),
            GuardError::StaleReport {
                input: "prev_ledger"
            }
        ),
        "{err}"
    );
}

fn tombstone_n(l: &mut Ledger, slug: &SubpackId, n: usize) {
    let mut left = n;
    for e in l.entries.iter_mut().filter(|e| &e.subpack == slug) {
        if left == 0 {
            break;
        }
        e.status = LedgerStatus::Tombstoned;
        left -= 1;
    }
}

#[test]
fn gate_blocks_until_accepted() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let alpha = slug_of("Alpha Pack 1.0");
    let staged = env.fake_stage("2.0.0", &v2, |l| {
        let active = l.entries.iter().filter(|e| e.subpack == alpha).count();
        assert_eq!(active, 10, "the fixture's Alpha sub-pack has ten assets");
        tombstone_n(l, &alpha, 3);
    });
    let err = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap_err();
    match guard_of(&err) {
        GuardError::TombstonesNotAccepted(slugs) => assert_eq!(slugs, &vec![alpha.to_string()]),
        other => panic!("{other:?}"),
    }
    assert!(!env
        .pack_dir(PACK)
        .join("releases/2.0.0.manifest.ndjson")
        .exists());
    apply::apply(&env.cfg, &apply_req(&staged.dir, &[alpha.as_str()])).unwrap();
    assert_eq!(env.ledger(PACK).ledger.header.tombstoned, 3);
}

#[test]
fn exactly_twenty_percent_does_not_fire() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let alpha = slug_of("Alpha Pack 1.0");
    let staged = env.fake_stage("2.0.0", &v2, |l| tombstone_n(l, &alpha, 2));
    apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap();
}

#[test]
fn accepting_a_quiet_slug_is_usage() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let err = apply::apply(&env.cfg, &apply_req(&staged.dir, &["gamma-pack-1-0"])).unwrap_err();
    assert!(matches!(err, CatalogError::Invalid(_)), "{err:?}");
    assert!(!env
        .pack_dir(PACK)
        .join("releases/2.0.0.manifest.ndjson")
        .exists());
}

#[test]
fn edited_attention_cannot_bypass_gate() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let alpha = slug_of("Alpha Pack 1.0");
    let staged = env.fake_stage("2.0.0", &v2, |l| tombstone_n(l, &alpha, 3));
    // The report claims a blocking item, then loses it: neither matters.
    let p = staged.dir.join(STAGED_REPORT);
    let mut r = UpdateReport::read(&p).unwrap();
    r.attention.clear();
    r.assets.tombstoned = 0;
    fs::write(&p, r.to_bytes()).unwrap();
    let err = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap_err();
    assert!(
        matches!(guard_of(&err), GuardError::TombstonesNotAccepted(_)),
        "{err}"
    );
}

#[test]
fn apply_rechecks_other_packs() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    // The staged update mints one new asset the way a seeded `stage_update` would.
    let staged = env.fake_stage("2.0.0", &v2, |l| {
        let taken: std::collections::BTreeSet<String> =
            l.entries.iter().map(|e| e.id.to_string()).collect();
        let id = IdMinter::seeded(7).mint(&|i| taken.contains(i.as_str()));
        let mut e = l
            .entries
            .iter()
            .find(|e| e.key.contains("lamp"))
            .unwrap()
            .clone();
        e.id = id;
        e.key = "lamp_copy".into();
        e.name = "lamp_copy".into();
        e.handle = "fixture/gamma-pack-1-0/lamp_copy".parse().unwrap();
        e.first_seen = "2.0.0".parse().unwrap();
        e.last_seen = "2.0.0".parse().unwrap();
        e.changed_in = None;
        l.entries.push(e);
    });
    // Another pack added after staging, with the same seed, takes that ID.
    let other = env.dir("src/other");
    for (rel, body) in [
        ("Props/crate.obj", "v 0 0 0\n"),
        ("Props/barrel.obj", "v 1 1 1\n"),
    ] {
        let p = other.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, body).unwrap();
    }
    env.add_folder("other", &other, "1.0.0", 7, false);
    let ledger_before = fs::read(env.pack_dir(PACK).join("assets.ndjson")).unwrap();
    let err = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap_err();
    assert!(
        matches!(guard_of(&err), GuardError::IdCollision(_)),
        "{err}"
    );
    assert_eq!(
        fs::read(env.pack_dir(PACK).join("assets.ndjson")).unwrap(),
        ledger_before
    );
    assert!(!env
        .pack_dir(PACK)
        .join("releases/2.0.0.manifest.ndjson")
        .exists());
}

#[test]
fn pending_manifest_from_a_crash_is_overwritten() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    // A crash after the manifest rename and before the ledger rename: the staged manifest (or a
    // torn copy of it) is in releases/ and the ledger still names release 1.0.0.
    let pending = env.pack_dir(PACK).join("releases/2.0.0.manifest.ndjson");
    fs::write(&pending, b"torn").unwrap();
    assert_eq!(env.ledger(PACK).ledger.header.release.as_str(), "1.0.0");
    apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap();
    assert_eq!(
        fs::read(&pending).unwrap(),
        fs::read(staged.dir.join(STAGED_MANIFEST)).unwrap()
    );
    assert_eq!(env.ledger(PACK).ledger.header.release.as_str(), "2.0.0");

    // The copy of the staged bytes itself works the same way.
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let pending = env.pack_dir(PACK).join("releases/2.0.0.manifest.ndjson");
    fs::copy(staged.dir.join(STAGED_MANIFEST), &pending).unwrap();
    apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap();
    assert_eq!(env.ledger(PACK).ledger.header.release.as_str(), "2.0.0");
}

#[test]
fn apply_refuses_the_wrong_kind_and_pack() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let mut req = apply_req(&staged.dir, &[]);
    req.kind = ReportKind::Regroup;
    assert!(matches!(
        apply::apply(&env.cfg, &req),
        Err(CatalogError::Invalid(_))
    ));
    let mut req = apply_req(&staged.dir, &[]);
    req.pack = "other-pack".parse().unwrap();
    assert!(matches!(
        apply::apply(&env.cfg, &req),
        Err(CatalogError::Invalid(_))
    ));
    let mut req = apply_req(&staged.dir, &[]);
    req.relink = true;
    // The report names a folder source (the real v2 folder, which --relink now verifies against
    // the staged manifest, WP-33 L5), so --relink points roots.toml at it.
    let shown = asset_core::paths::display_path(&v2.canonicalize().unwrap());
    let rp = staged.dir.join(STAGED_REPORT);
    let mut rep = UpdateReport::read(&rp).unwrap();
    rep.source.path = shown.clone();
    fs::write(&rp, rep.to_bytes()).unwrap();
    let r = apply::apply(&env.cfg, &req).unwrap();
    assert_eq!(r.relinked.as_deref(), Some(shown.as_str()));
}

#[test]
fn report_json_key_order() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let staged = env.fake_stage("2.0.0", &v2, |_| {});
    let bytes = fs::read(staged.dir.join(STAGED_REPORT)).unwrap();
    let text = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        text.ends_with('\n') && text.matches('\n').count() == 1,
        "compact, one line"
    );
    assert_eq!(
        top_level_keys(&text),
        [
            "report",
            "kind",
            "pack",
            "from",
            "to",
            "seq",
            "source",
            "inputs",
            "files",
            "assets",
            "subpacks",
            "reclassify",
            "impact",
            "attention"
        ]
    );
    assert_eq!(
        object_keys(&text, "inputs"),
        [
            "prev_ledger",
            "prev_manifest",
            "manifest",
            "ledger",
            "rules",
            "pack_yaml",
            "taxonomy",
            "tool"
        ]
    );
    assert_eq!(
        object_keys(&text, "files"),
        [
            "unchanged",
            "moved_same_key",
            "moved_blob_only",
            "changed",
            "new",
            "removed",
            "ignored",
            "unindexable",
            "unreadable",
            "key_collision",
            "refs_missing"
        ]
    );
    assert_eq!(
        object_keys(&text, "assets"),
        [
            "unchanged",
            "moved",
            "changed",
            "new",
            "tombstoned",
            "revived"
        ]
    );
    // Round trip, byte for byte.
    assert_eq!(
        UpdateReport::read(&staged.dir.join(STAGED_REPORT))
            .unwrap()
            .to_bytes(),
        bytes
    );
}

/// Keys of the top-level JSON object, in file order.
fn top_level_keys(text: &str) -> Vec<String> {
    keys_at_depth(text, 1, None)
}

/// Keys of the object that is the value of top-level key `name`.
fn object_keys(text: &str, name: &str) -> Vec<String> {
    keys_at_depth(text, 2, Some(name))
}

fn keys_at_depth(text: &str, want: usize, parent: Option<&str>) -> Vec<String> {
    let b = text.as_bytes();
    let (mut depth, mut i) = (0usize, 0usize);
    let (mut out, mut last_top) = (Vec::new(), String::new());
    while i < b.len() {
        match b[i] {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth -= 1,
            b'"' => {
                let start = i + 1;
                i += 1;
                while b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
                let s = &text[start..i];
                let is_key = b.get(i + 1) == Some(&b':');
                if is_key && depth == 1 {
                    last_top = s.to_owned();
                }
                if is_key && depth == want && parent.is_none_or(|p| p == last_top) {
                    out.push(s.to_owned());
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

// ------------------------------------------------------------------------------------------
// Listings
// ------------------------------------------------------------------------------------------

#[test]
fn listing_formats() {
    let env = Env::new();
    let dir = env.dir("src/fx");
    common::write_fixture(&dir);
    let n = common::fixture_files().len();
    for (fmt, name, with_b3) in [
        (ListingFormat::Assetarium, "assetarium", true),
        (ListingFormat::Okf, "okf", false),
        (ListingFormat::Hashlist, "hashlist", false),
        (ListingFormat::Hashlist, "hashlist", true),
    ] {
        let f = env.root().join(format!("l-{name}-{with_b3}.ndjson"));
        fs::write(&f, common::listing_text(&dir, name, with_b3)).unwrap();
        let files = stage::read_listing(&f, fmt).unwrap();
        assert_eq!(files.len(), n, "{name}");
        assert!(
            files.iter().all(|f| f.sha256.is_some()),
            "{name} carries SHA-256"
        );
        let has_b3 = files.iter().all(|f| f.blake3.is_some());
        assert_eq!(has_b3, name == "assetarium" || with_b3, "{name} blake3");
        let lic = files.iter().find(|f| f.path == "License.txt").unwrap();
        assert_eq!(lic.size, b"Test license text.\n".len() as u64);
    }

    // Errors name the line.
    let good = format!(
        "{{\"path\":\"a.png\",\"size\":1,\"sha256\":\"{}\"}}\n",
        "a".repeat(64)
    );
    let bad = |body: &str| -> String {
        let f = env.root().join("bad.ndjson");
        fs::write(&f, body).unwrap();
        stage::read_listing(&f, ListingFormat::Hashlist)
            .unwrap_err()
            .to_string()
    };
    let e = bad(&format!(
        "{good}{{\"path\":\"b.png\",\"size\":1,\"sha256\":\"{}\"}}\n",
        "G".repeat(64)
    ));
    assert!(e.contains(":2:") && e.contains("sha256"), "{e}");
    let e = bad(&format!(
        "{good}{{\"path\":\"b.png\",\"sha256\":\"{}\"}}\n",
        "a".repeat(64)
    ));
    assert!(e.contains(":2:") && e.contains("size"), "{e}");
    let e = bad(&format!("{good}{{\"path\":\"b.png\",\"size\":1}}\n"));
    assert!(e.contains(":2:") && e.contains("digest"), "{e}");
    let e = bad(&format!("{good}{good}"));
    assert!(
        e.contains(":2:") && e.contains("duplicate") && e.contains("line 1"),
        "{e}"
    );
    let e = bad(&format!(
        "{good}{{\"path\":\"{}\"}}
",
        "x".repeat(70 * 1024)
    ));
    assert!(
        e.contains(":2:") && e.contains("64 KiB") || e.contains("65536"),
        "{e}"
    );
    let e = bad(&format!("{good}not json\n"));
    assert!(e.contains(":2:"), "{e}");
    // Unknown format names are usage errors.
    assert!(matches!(
        "csv".parse::<ListingFormat>(),
        Err(CatalogError::Invalid(_))
    ));
}

#[test]
fn listing_ignores_and_unindexable() {
    let pack: PackId = "listed".parse().unwrap();
    let version = "1".parse().unwrap();
    let mut py = PackYaml::new(pack.clone());
    py.ignore = vec!["*.url".into()];
    let sha = |n: u8| Some(Sha256Hash([n; 32]));
    let f = |p: &str, n: u8| stage::ListedFile {
        path: p.into(),
        size: 3,
        blake3: None,
        sha256: sha(n),
    };
    let files = vec![
        f("ok/file.png", 1),
        f("Server.url", 2),
        f("a\\b", 3),
        f("CON.txt", 4),
        f("Case/X.png", 5),
        f("case/x.png", 6),
        f("Thumbs.db", 7),
        f("/abs/path.png", 8),
    ];
    let (m, skips) = stage::manifest_from_listing(&pack, &version, 1, &files, &py).unwrap();
    assert_eq!(skips.ignored, 2, "the .url and Thumbs.db");
    let bad: Vec<&str> = skips.unindexable.iter().map(|s| s.path.as_str()).collect();
    assert_eq!(bad.len(), 3, "{bad:?}");
    for p in ["a\\b", "CON.txt", "/abs/path.png"] {
        assert!(bad.contains(&p), "{p} in {bad:?}");
    }
    assert_eq!(skips.key_collision, 1, "case twins");
    assert_eq!(
        m.entries.len(),
        3,
        "the case twins stay in the manifest, as in a scan"
    );
    assert_eq!(m.header.source, "import");
    assert_eq!(m.header.hashes, ["sha256"]);
    assert_eq!(m.header.ignored, 2);
    assert!(m.header.subpacks.is_empty());
    assert!(m
        .entries
        .windows(2)
        .all(|w| w[0].path.as_str() < w[1].path.as_str()));
    assert_eq!(m.entries[0].kind, kind_key(&m.entries[0].path));
    assert!(m.entries.iter().all(|e| e.blake3.is_none()));

    // Entries that carry both digests declare both; mixed carriers declare the common one only.
    let both = stage::ListedFile {
        blake3: Some(BlobHash::of(b"x")),
        ..f("a.png", 9)
    };
    let (m, _) =
        stage::manifest_from_listing(&pack, &version, 1, std::slice::from_ref(&both), &py).unwrap();
    assert_eq!(m.header.hashes, ["blake3", "sha256"]);
    let (m, _) =
        stage::manifest_from_listing(&pack, &version, 1, &[both, f("b.png", 1)], &py).unwrap();
    assert_eq!(m.header.hashes, ["sha256"]);
    assert!(m.entries.iter().all(|e| e.blake3.is_none()));
    // No indexable file is an error, not an empty release.
    assert!(stage::manifest_from_listing(&pack, &version, 1, &[f("x.url", 1)], &py).is_err());
}

/// The listing ignore rules are the scanner's: the same names give the same `ignored` count.
#[test]
fn listing_ignores_match_the_scanner() {
    let env = Env::new();
    let dir = env.dir("src/ign");
    let names = [
        "Thumbs.db",
        "sub/thumbs.DB",
        "desktop.ini",
        ".DS_Store",
        "__MACOSX/x.png",
        "sub/__MACOSX/y.png",
        "a.tmp",
        "~$doc.txt",
        "b.url",
        "sub/c.URL",
        "keep.png",
        "sub/keep2.png",
        ".git/config",
        "sub/.gitattributes",
        "tmp.txt",
    ];
    for n in names {
        let p = dir.join(n);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, n).unwrap();
    }
    let opts = ScanOptions {
        sha256: false,
        ignore: vec!["*.url".into()],
    };
    let walked = scan::walk_tree(&dir, &opts).unwrap();
    let pack: PackId = "listed".parse().unwrap();
    let mut py = PackYaml::new(pack.clone());
    py.ignore = opts.ignore.clone();
    let listed: Vec<stage::ListedFile> = names
        .iter()
        .map(|n| stage::ListedFile {
            path: (*n).to_owned(),
            size: 1,
            blake3: Some(BlobHash::of(n.as_bytes())),
            sha256: None,
        })
        .collect();
    let (m, skips) =
        stage::manifest_from_listing(&pack, &"1".parse().unwrap(), 1, &listed, &py).unwrap();
    assert_eq!(skips.ignored, walked.ignored);
    let kept: Vec<&str> = m.entries.iter().map(|e| e.path.as_str()).collect();
    let walked_paths: Vec<&str> = walked.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(kept, walked_paths);
}

// ------------------------------------------------------------------------------------------
// Resumable hashing
// ------------------------------------------------------------------------------------------

fn fs_(size: u64, mtime_ns: i64) -> asset_catalog::update::stage::FileStat {
    asset_catalog::update::stage::FileStat {
        size,
        mtime_ns,
        file_id: None,
    }
}

/// Give every file of `dir` an mtime two hours ago: a hash recorded for a file modified within 2 s
/// of the recording is never reused (WP-33 M1), and fixtures written a moment ago are all like that.
fn age_tree(dir: &Path) {
    let t = std::time::SystemTime::now() - Duration::from_secs(7200);
    for f in common::walkdir_files(dir) {
        let h = fs::OpenOptions::new().write(true).open(&f).unwrap();
        h.set_modified(t).unwrap();
    }
}

fn hash_req<'a>(dir: &'a Path, opts: &'a ScanOptions, max: Option<usize>) -> HashRequest<'a> {
    HashRequest {
        dir,
        opts,
        sha256: opts.sha256,
        only: None,
        deadline: None,
        max_files: max,
        rescan: false,
        scope: "test",
    }
}

fn cache_lines(env: &Env, dir: &Path) -> usize {
    let id = stage::hashcache_id(&dir.canonicalize().unwrap());
    let p = stage::hashcache_dir(&env.cfg).join(format!("{id}.ndjson"));
    fs::read_to_string(p).unwrap().lines().count() - 1
}

fn walk_file(env: &Env, dir: &Path) -> PathBuf {
    let id = stage::hashcache_id(&dir.canonicalize().unwrap());
    stage::hashcache_dir(&env.cfg).join(format!("{id}.walk.ndjson"))
}

#[test]
fn resumable_hashing_matches_scan() {
    let env = Env::new();
    let dir = env.dir("src/h");
    common::write_fixture(&dir);
    // A key collision, an ignored file, a nested repository: the walk's own rules.
    // NTFS folds case but preserves composed and decomposed Unicode names.
    #[cfg(windows)]
    for name in ["caf\u{e9}.obj", "cafe\u{301}.obj"] {
        fs::write(dir.join(name), name).unwrap();
    }
    #[cfg(not(windows))]
    fs::write(dir.join("Beta Pack 1.0/obj/TABLE.obj"), "v 9 9 9\n").unwrap();
    fs::write(dir.join("Thumbs.db"), "x").unwrap();
    fs::create_dir_all(dir.join("Gamma Pack 1.0/nested/.git")).unwrap();
    fs::write(dir.join("Gamma Pack 1.0/nested/.git/HEAD"), "ref").unwrap();
    fs::write(dir.join("Gamma Pack 1.0/nested/model.obj"), "v 1 1 1\n").unwrap();
    age_tree(&dir);
    let opts = ScanOptions {
        sha256: true,
        ignore: vec!["*.url".into()],
    };
    let clock = FixedClock(CLOCK.into());
    let want = scan::scan(&dir, &opts, &clock).unwrap();
    let n = want.files.len();

    let mut runs = 0;
    let got = loop {
        runs += 1;
        assert!(runs < 100);
        match stage::hash_folder(&env.cfg, &hash_req(&dir, &opts, Some(2)), &clock).unwrap() {
            HashOutcome::Incomplete(p) => {
                assert!(!p.complete);
                assert_eq!(p.stage, "hash");
                assert_eq!(p.total, n);
                assert_eq!(p.done, (2 * runs).min(n), "two more files each run");
                assert!(
                    walk_file(&env, &dir).exists(),
                    "the walk is saved while incomplete"
                );
            }
            HashOutcome::Complete(s) => break s,
        }
    };
    assert_eq!(runs, n.div_ceil(2), "{n} files, two per run");
    assert!(
        !walk_file(&env, &dir).exists(),
        "the saved walk goes when the run completes"
    );

    assert_eq!(got.files, want.files);
    assert_eq!(got.ignored, want.ignored);
    assert_eq!(got.key_collisions, want.key_collisions);
    assert_eq!(got.nested_repos, want.nested_repos);
    assert_eq!(got.skipped_links, want.skipped_links);
    assert_eq!(got.unindexable.len(), want.unindexable.len());
    assert_eq!(got.warnings, want.warnings);
    assert!(got.unreadable.is_empty());
    assert!(!got.key_collisions.is_empty() && got.ignored > 0 && !got.nested_repos.is_empty());

    // One cache line per file; a re-run hashes nothing (max_files 0 still completes).
    assert_eq!(cache_lines(&env, &dir), n);
    match stage::hash_folder(&env.cfg, &hash_req(&dir, &opts, Some(0)), &clock).unwrap() {
        HashOutcome::Complete(s) => assert_eq!(s.files, want.files),
        HashOutcome::Incomplete(p) => panic!("nothing should need hashing: {p:?}"),
    }
    assert_eq!(cache_lines(&env, &dir), n);

    // Without SHA-256 the same cache serves (BLAKE3 only)...
    let b3_only = ScanOptions {
        sha256: false,
        ignore: opts.ignore.clone(),
    };
    match stage::hash_folder(&env.cfg, &hash_req(&dir, &b3_only, Some(0)), &clock).unwrap() {
        HashOutcome::Complete(s) => {
            assert!(s.files.iter().all(|f| f.sha256.is_none()));
            assert_eq!(s.files.len(), n);
        }
        HashOutcome::Incomplete(p) => panic!("{p:?}"),
    }
}

#[test]
fn rescan_picks_up_files_added_mid_run() {
    let env = Env::new();
    let dir = env.dir("src/r2");
    common::write_fixture(&dir);
    age_tree(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let n = scan::scan(&dir, &opts, &clock).unwrap().files.len();
    let HashOutcome::Incomplete(_) =
        stage::hash_folder(&env.cfg, &hash_req(&dir, &opts, Some(3)), &clock).unwrap()
    else {
        panic!("expected a partial run");
    };
    fs::write(dir.join("added-later.bin"), "late").unwrap();
    let mut req = hash_req(&dir, &opts, Some(3));
    req.rescan = true;
    let HashOutcome::Incomplete(p) = stage::hash_folder(&env.cfg, &req, &clock).unwrap() else {
        panic!("expected a partial run");
    };
    assert_eq!(p.total, n + 1, "the new walk sees the added file");
    let done = loop {
        if let HashOutcome::Complete(s) =
            stage::hash_folder(&env.cfg, &hash_req(&dir, &opts, Some(50)), &clock).unwrap()
        {
            break s;
        }
    };
    assert_eq!(done.files.len(), n + 1);
}

#[test]
fn budget_zero_walks_and_stops() {
    let env = Env::new();
    let dir = env.dir("src/b");
    common::write_fixture(&dir);
    age_tree(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let mut req = hash_req(&dir, &opts, None);
    req.deadline = Some(std::time::Instant::now());
    let HashOutcome::Incomplete(p) = stage::hash_folder(&env.cfg, &req, &clock).unwrap() else {
        panic!("a spent budget cannot complete an unhashed folder");
    };
    assert_eq!(
        (p.complete, p.stage.as_str(), p.done),
        (false, "walk", p.done)
    );
    assert!(p.total > 0);
    assert_eq!(cache_lines_opt(&env, &dir), 0, "nothing was hashed");
    // The walk is saved: the next run starts hashing at once.
    assert!(walk_file(&env, &dir).exists());
    let mut req = hash_req(&dir, &opts, None);
    req.deadline = Some(std::time::Instant::now() + Duration::from_secs(600));
    assert!(matches!(
        stage::hash_folder(&env.cfg, &req, &clock).unwrap(),
        HashOutcome::Complete(_)
    ));
}

fn cache_lines_opt(env: &Env, dir: &Path) -> usize {
    let id = stage::hashcache_id(&dir.canonicalize().unwrap());
    let p = stage::hashcache_dir(&env.cfg).join(format!("{id}.ndjson"));
    fs::read_to_string(p).map_or(0, |t| t.lines().count().saturating_sub(1))
}

#[test]
fn hash_cache_ignores_changed_stat_and_torn_line() {
    let env = Env::new();
    let dir = env.dir("src/c");
    common::write_fixture(&dir);
    age_tree(&dir);
    let opts = ScanOptions::default();
    let clock = FixedClock(CLOCK.into());
    let n = scan::scan(&dir, &opts, &clock).unwrap().files.len();
    let HashOutcome::Complete(first) =
        stage::hash_folder(&env.cfg, &hash_req(&dir, &opts, None), &clock).unwrap()
    else {
        panic!()
    };

    // A touched file (mtime) is hashed again, nothing else is.
    let touched = dir.join("License.txt");
    let f = fs::OpenOptions::new().write(true).open(&touched).unwrap();
    f.set_modified(std::time::SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
    drop(f);
    let HashOutcome::Incomplete(p) =
        stage::hash_folder(&env.cfg, &hash_req(&dir, &opts, Some(0)), &clock).unwrap()
    else {
        panic!("the touched file needs hashing");
    };
    assert_eq!((p.done, p.total), (n - 1, n));
    let HashOutcome::Complete(again) =
        stage::hash_folder(&env.cfg, &hash_req(&dir, &opts, Some(1)), &clock).unwrap()
    else {
        panic!("one file left")
    };
    assert_eq!(
        cache_lines(&env, &dir),
        n + 1,
        "one extra line for the touched file"
    );
    let old = first
        .files
        .iter()
        .find(|f| f.path.as_str() == "License.txt")
        .unwrap();
    let new = again
        .files
        .iter()
        .find(|f| f.path.as_str() == "License.txt")
        .unwrap();
    assert_eq!(old.blake3, new.blake3, "same bytes, same hash");
    assert_ne!(old.mtime_ns, new.mtime_ns);

    // A torn last line is ignored, and the next flush starts a new line.
    let id = stage::hashcache_id(&dir.canonicalize().unwrap());
    let file = stage::hashcache_dir(&env.cfg).join(format!("{id}.ndjson"));
    let mut text = fs::read_to_string(&file).unwrap();
    text.push_str("{\"p\":\"torn.bin\",\"s\":1,\"m\":2,\"h\":\"b3:ab");
    fs::write(&file, &text).unwrap();
    let mut c = HashCache::open(&env.cfg, &dir).unwrap();
    let key: RelPath = "License.txt".parse().unwrap();
    let e = c
        .get(&key, &fs_(new.size, new.mtime_ns), false)
        .expect("the good lines load");
    assert_eq!(e.blake3, new.blake3);
    assert!(
        c.get(&key, &fs_(new.size, old.mtime_ns), false).is_none(),
        "mtime differs"
    );
    assert!(
        c.get(&key, &fs_(new.size + 1, new.mtime_ns), false)
            .is_none(),
        "size differs"
    );
    assert!(
        c.get(&key, &fs_(new.size, new.mtime_ns), true).is_none(),
        "no SHA-256 recorded"
    );
    assert!(c
        .get(&"torn.bin".parse().unwrap(), &fs_(1, 2), false)
        .is_none());
    c.record(HashCacheEntry {
        path: "new.bin".parse().unwrap(),
        size: 4,
        mtime_ns: 5,
        blake3: BlobHash::of(b"new"),
        sha256: None,
        file_id: None,
        recorded_ns: 10_000_000_000,
    });
    c.flush().unwrap();
    let c2 = HashCache::open(&env.cfg, &dir).unwrap();
    assert!(c2
        .get(&"new.bin".parse().unwrap(), &fs_(4, 5), false)
        .is_some());
    assert!(c2.get(&key, &fs_(new.size, new.mtime_ns), false).is_some());
    // The cache never stores an absolute path.
    let all = fs::read_to_string(&file).unwrap();
    assert!(!all.contains(dir.to_str().unwrap()));
}

// ------------------------------------------------------------------------------------------
// Real staging (needs WP-31)
// ------------------------------------------------------------------------------------------

#[test]
fn staging_never_touches_the_catalog() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let before = tree_digest(&env.catalog());
    // No catalog lock is taken: staging succeeds while another handle holds it.
    let held = CatalogLock::acquire_default(&env.catalog()).unwrap();
    let staged = env.stage_folder("2.0.0", &v2, 7);
    let regrouped = {
        let clock = FixedClock(CLOCK.into());
        let mut minter = IdMinter::seeded(8);
        stage::stage_regroup(
            &env.cfg,
            &PACK.parse().unwrap(),
            false,
            StageEnv {
                clock: &clock,
                minter: &mut minter,
            },
        )
        .unwrap()
    };
    drop(held);
    assert_eq!(
        tree_digest(&env.catalog()),
        before,
        "the catalog is untouched"
    );
    for d in [&staged.dir, &regrouped.dir] {
        for f in [STAGED_MANIFEST, STAGED_LEDGER, STAGED_REPORT] {
            assert!(d.join(f).is_file(), "{f} in {}", d.display());
        }
        assert!(d.starts_with(stage::staging_root(&env.cfg)));
    }
    assert_eq!(staged.report.kind, ReportKind::Update);
    assert_eq!(regrouped.report.kind, ReportKind::Regroup);
}

#[test]
fn stage_then_apply_end_to_end() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = env.dir("src/v2");
    common::copy_tree(&v1, &v2);
    // moved (folder renamed), changed (two), new.
    fs::rename(
        v2.join("Gamma Pack 1.0/Docs"),
        v2.join("Gamma Pack 1.0/Documents"),
    )
    .unwrap();
    fs::write(v2.join("License.txt"), "edited\n").unwrap();
    fs::write(v2.join("Alpha Pack 1.0/gltf/alpha_01.bin"), "BIN-edited").unwrap();
    fs::write(v2.join("Notice.txt"), "notice\n").unwrap();
    let staged = env.stage_folder("2.0.0", &v2, 7);
    let r = &staged.report;
    assert_eq!(
        r.files.moved_blob_only, 1,
        "the renamed folder (its key changes)"
    );
    assert_eq!(r.files.changed, 2);
    assert_eq!(r.files.removed, 0);
    assert_eq!(r.files.new, 1);
    assert_eq!(r.files.ignored, 1);
    assert_eq!(r.assets.moved, 1);
    assert_eq!(r.assets.changed, 2);
    assert_eq!(r.assets.tombstoned, 0);
    assert_eq!(r.assets.new, 1);
    assert_eq!(r.reclassify.len(), 3, "new + changed");
    assert!(r.attention.iter().all(|a| !a.blocking));
    // Same bytes as the staged files.
    let res = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap();
    assert_eq!(res.release, "2.0.0");
    let snap = env.ledger(PACK);
    assert_eq!(snap.ledger.header.release.as_str(), "2.0.0");
    assert_eq!(
        fs::read(env.pack_dir(PACK).join("assets.ndjson")).unwrap(),
        fs::read(staged.dir.join(STAGED_LEDGER)).unwrap()
    );
    let err = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap_err();
    assert!(matches!(
        guard_of(&err),
        GuardError::StaleReport {
            input: "prev_ledger"
        }
    ));
}

#[test]
fn missing_refs_refuse_unless_allowed() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = env.dir("src/v2");
    common::copy_tree(&v1, &v2);
    // A new glTF whose bytes (and so references) no source knows.
    fs::write(
        v2.join("Gamma Pack 1.0/gltf/lantern.gltf"),
        r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"lantern.bin","byteLength":4}]}"#,
    )
    .unwrap();
    fs::write(v2.join("Gamma Pack 1.0/gltf/lantern.bin"), "BIN-lantern").unwrap();
    let listing = env.root().join("v2.hashlist.ndjson");
    fs::write(&listing, common::listing_text(&v2, "hashlist", true)).unwrap();
    let files = stage::read_listing(&listing, ListingFormat::Hashlist).unwrap();
    let go = |allow: bool| {
        let clock = FixedClock(CLOCK.into());
        let mut minter = IdMinter::seeded(7);
        stage::stage_update(
            &env.cfg,
            StageRequest {
                pack: PACK.parse().unwrap(),
                version: "2.0.0".parse().unwrap(),
                seq: None,
                input: ReleaseInput::Listing {
                    file: listing.clone(),
                    files: files.clone(),
                    refs: RefsTable::new(),
                    allow_missing_refs: allow,
                },
            },
            StageEnv {
                clock: &clock,
                minter: &mut minter,
            },
        )
    };
    let err = go(false).unwrap_err();
    assert!(matches!(err, CatalogError::Denied(_)), "{err:?}");
    assert!(err.to_string().contains("lantern.gltf"));
    let StageOutcome::Staged(s) = go(true).unwrap() else {
        panic!()
    };
    assert_eq!(s.report.files.refs_missing, 1);
    let item = s
        .report
        .attention
        .iter()
        .find(|a| a.code == AttentionCode::RefsMissing)
        .unwrap();
    assert!(!item.blocking);
    assert_eq!(s.report.source.kind, "listing");
}

#[test]
fn borrowed_refs_group_like_the_files() {
    // Catalog 1: `pack add --from DIR`.
    let env1 = Env::new();
    let v1 = env1.add_fixture(7);
    // Catalog 2: the same release from a SHA-256-only listing and `--refs-from DIR`.
    let env2 = Env::new();
    let listing = env2.root().join("v1.hashlist.ndjson");
    fs::write(&listing, common::listing_text(&v1, "hashlist", false)).unwrap();
    let files = stage::read_listing(&listing, ListingFormat::Hashlist).unwrap();
    let clock = FixedClock(CLOCK.into());
    let stage::BorrowOutcome::Complete(refs) =
        stage::borrow_refs(&env2.cfg, &v1, None, false, &clock).unwrap()
    else {
        panic!()
    };
    assert!(!refs.is_empty());
    let res = asset_catalog::ingest::pack_add_listed_with(
        &env2.cfg,
        &asset_catalog::ingest::PackAddListedRequest {
            pack: PACK.parse().unwrap(),
            version: "1.0.0".parse().unwrap(),
            title: Some("Fixture".into()),
            publisher: None,
            license: Some("CC0-1.0".into()),
            rules: None,
            sha256: true,
            ignore: vec!["*.url".into()],
            listing,
            files,
            refs,
            allow_missing_refs: false,
        },
        &clock,
        &mut IdMinter::seeded(7),
    )
    .unwrap();
    assert!(
        res.warnings.iter().all(|w| !w.starts_with("refs_missing")),
        "{:?}",
        res.warnings
    );
    assert!(
        !env2.cfg.roots.exists()
            || !fs::read_to_string(&env2.cfg.roots)
                .unwrap()
                .contains("fixture")
    );

    type Shape = (
        String,
        String,
        String,
        BTreeMap<String, String>,
        BTreeMap<String, Vec<String>>,
    );
    let shape = |env: &Env| -> Vec<Shape> {
        let mut v: Vec<Shape> = env
            .ledger(PACK)
            .ledger
            .entries
            .iter()
            .map(|e| {
                (
                    e.subpack.to_string(),
                    e.key.clone(),
                    e.media.clone(),
                    e.reps
                        .iter()
                        .map(|(f, r)| (f.clone(), r.p.clone()))
                        .collect(),
                    e.companions
                        .iter()
                        .map(|(f, c)| {
                            let mut p: Vec<String> = c.iter().map(|c| c.p.clone()).collect();
                            p.sort();
                            (f.clone(), p)
                        })
                        .collect(),
                )
            })
            .collect();
        v.sort();
        v
    };
    assert_eq!(shape(&env1), shape(&env2));
    let m = env2.manifest(PACK, "1.0.0");
    assert_eq!(m.header.hashes, ["sha256"]);
    assert_eq!(m.header.source, "import");
    assert_eq!(m.header.seq, 1);
}

#[test]
fn sha256_forced_after_an_import() {
    let env = Env::new();
    let v1 = env.dir("src/v1");
    common::write_fixture(&v1);
    let listing = env.root().join("v1.okf.ndjson");
    fs::write(&listing, common::listing_text(&v1, "okf", false)).unwrap();
    let files = stage::read_listing(&listing, ListingFormat::Okf).unwrap();
    let clock = FixedClock(CLOCK.into());
    let stage::BorrowOutcome::Complete(refs) =
        stage::borrow_refs(&env.cfg, &v1, None, false, &clock).unwrap()
    else {
        panic!()
    };
    asset_catalog::ingest::pack_add_listed_with(
        &env.cfg,
        &asset_catalog::ingest::PackAddListedRequest {
            pack: PACK.parse().unwrap(),
            version: "1.0.0".parse().unwrap(),
            title: Some("Fixture".into()),
            publisher: None,
            license: None,
            rules: None,
            sha256: false,
            ignore: vec!["*.url".into()],
            listing,
            files,
            refs,
            allow_missing_refs: false,
        },
        &clock,
        &mut IdMinter::seeded(7),
    )
    .unwrap();
    let py = PackYaml::load(&PackYaml::path_in(&env.catalog(), &PACK.parse().unwrap())).unwrap();
    assert!(!py.wants_sha256(), "pack.yaml does not opt in");
    let staged = env.stage_folder("2.0.0", &v1, 7);
    let m = Manifest::parse(
        &fs::read_to_string(staged.dir.join(STAGED_MANIFEST)).unwrap(),
        "staged",
    )
    .unwrap();
    assert_eq!(m.header.hashes, ["blake3", "sha256"]);
    assert!(m
        .entries
        .iter()
        .all(|e| e.blake3.is_some() && e.sha256.is_some()));
    // Same bytes: nothing changed, and the comparison used SHA-256 (no NoCommonHash).
    assert_eq!(staged.report.files.unchanged, m.entries.len());
}

use asset_core::manifest::Manifest;

#[test]
fn version_rules() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    // The committed version is refused.
    let e = env
        .try_stage_folder("1.0.0", &v2, 7, None, None)
        .unwrap_err();
    assert!(matches!(e, CatalogError::Denied(_)), "{e:?}");
    // A seq not above the committed one is refused.
    let e = env
        .try_stage_folder("2.0.0", &v2, 7, Some(1), None)
        .unwrap_err();
    assert!(matches!(e, CatalogError::Denied(_)), "{e:?}");
    // An older version needs --seq.
    let e = env
        .try_stage_folder("0.9.0", &v2, 7, None, None)
        .unwrap_err();
    assert!(
        matches!(guard_of(&e), GuardError::OlderRelease { .. }),
        "{e:?}"
    );
    let ok = env
        .try_stage_folder("0.9.0", &v2, 7, Some(2), None)
        .unwrap();
    assert!(matches!(ok, StageOutcome::Staged(_)));
    // Natural ordering: 1.10.0 is newer than 1.9.0.
    let ok = env.try_stage_folder("1.10.0", &v2, 7, None, None).unwrap();
    assert!(matches!(ok, StageOutcome::Staged(s) if s.report.seq == 2));
    // An unknown pack is NotFound.
    let clock = FixedClock(CLOCK.into());
    let mut minter = IdMinter::seeded(7);
    let e = stage::stage_update(
        &env.cfg,
        StageRequest {
            pack: "nope".parse().unwrap(),
            version: "2.0.0".parse().unwrap(),
            seq: None,
            input: ReleaseInput::Folder {
                dir: v2.clone(),
                budget: None,
                rescan: false,
            },
        },
        StageEnv {
            clock: &clock,
            minter: &mut minter,
        },
    )
    .unwrap_err();
    assert!(matches!(e, CatalogError::NotFound(_)), "{e:?}");
}

#[test]
fn regroup_with_unchanged_rules_changes_nothing() {
    let env = Env::new();
    env.add_fixture(7);
    let clock = FixedClock("2026-02-02T00:00:00Z".into());
    let mut minter = IdMinter::seeded(8);
    let staged = stage::stage_regroup(
        &env.cfg,
        &PACK.parse().unwrap(),
        false,
        StageEnv {
            clock: &clock,
            minter: &mut minter,
        },
    )
    .unwrap();
    let r = &staged.report;
    assert_eq!(r.kind, ReportKind::Regroup);
    assert_eq!(r.from, r.to);
    let f = &r.files;
    assert_eq!(
        (
            f.moved_same_key,
            f.moved_blob_only,
            f.changed,
            f.new,
            f.removed
        ),
        (0, 0, 0, 0, 0)
    );
    assert_eq!(f.unchanged, env.manifest(PACK, "1.0.0").entries.len());
    let a = &r.assets;
    assert_eq!(
        (a.moved, a.changed, a.new, a.tombstoned, a.revived),
        (0, 0, 0, 0, 0)
    );
    assert_eq!(a.unchanged, env.ledger(PACK).ledger.header.assets);
    assert!(r.reclassify.is_empty());
    assert_eq!(
        fs::read(staged.dir.join(STAGED_MANIFEST)).unwrap(),
        fs::read(env.pack_dir(PACK).join("releases/1.0.0.manifest.ndjson")).unwrap()
    );
    let before = env.ledger(PACK);
    let mut req = apply_req(&staged.dir, &[]);
    req.kind = ReportKind::Regroup;
    // WP-33 D6: nothing changed, so there is nothing to apply and nothing is written.
    let r = apply::apply(&env.cfg, &req).unwrap();
    assert!(!r.applied);
    let after = env.ledger(PACK);
    assert_eq!(after.hash, before.hash, "the ledger file is untouched");
}

#[test]
fn diff_any_pair_and_assets_only_for_current() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = v2_of(&env, &v1);
    let s2 = env.stage_folder("2.0.0", &v2, 7);
    apply::apply(&env.cfg, &apply_req(&s2.dir, &[])).unwrap();
    let v3 = env.dir("src/v3");
    common::copy_tree(&v2, &v3);
    fs::write(v3.join("Alpha Pack 1.0/gltf/alpha_02.bin"), "BIN-edited").unwrap();
    fs::write(v3.join("Extra.txt"), "extra\n").unwrap();
    let s3 = env.stage_folder("3.0.0", &v3, 7);
    apply::apply(&env.cfg, &apply_req(&s3.dir, &[])).unwrap();

    let pack: PackId = PACK.parse().unwrap();
    let rel = |s: &str| s.parse().unwrap();
    // 1 -> 3 at file level.
    let d13 = report::diff(&env.cfg, &pack, &rel("1.0.0"), &rel("3.0.0"), false).unwrap();
    assert_eq!(d13.diff, 1);
    assert_eq!(
        (d13.files.changed, d13.files.new, d13.files.removed),
        (2, 1, 0)
    );
    assert!(d13.assets.is_none());
    // --assets only for current-1 -> current.
    let e = report::diff(&env.cfg, &pack, &rel("1.0.0"), &rel("3.0.0"), true).unwrap_err();
    assert!(matches!(e, CatalogError::Invalid(_)), "{e:?}");
    let d23 = report::diff(&env.cfg, &pack, &rel("2.0.0"), &rel("3.0.0"), true).unwrap();
    let a = d23.assets.unwrap();
    assert_eq!((a.new, a.changed, a.tombstoned), (1, 1, 0));
    assert_eq!(
        a.carried + a.new + a.changed,
        env.ledger(PACK).ledger.header.active
    );
    // Unknown releases are NotFound.
    let e = report::diff(&env.cfg, &pack, &rel("1.0.0"), &rel("9.9.9"), false).unwrap_err();
    assert!(matches!(e, CatalogError::NotFound(_)), "{e:?}");
}

#[test]
fn impact_in_a_staged_report() {
    use asset_catalog::update::impact;
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let snap = env.ledger(PACK);
    let id_of = |key: &str| {
        snap.ledger
            .entries
            .iter()
            .find(|e| e.key.contains(key))
            .unwrap()
            .id
            .to_string()
    };
    let (changed_id, kept_id) = (id_of("alpha_00"), id_of("alpha_01"));
    let proj = env.dir("proj/game");
    common::write_project(
        &proj,
        PACK,
        "1.0.0",
        &[(&changed_id, "gltf"), (&kept_id, "gltf")],
    );
    impact::add(&env.cfg, &proj).unwrap();
    // A registered project that has vanished.
    let gone = env.dir("proj/gone");
    common::write_project(&gone, PACK, "1.0.0", &[]);
    impact::add(&env.cfg, &gone).unwrap();
    fs::remove_dir_all(&gone).unwrap();

    let v2 = env.dir("src/v2");
    common::copy_tree(&v1, &v2);
    fs::write(
        v2.join("Alpha Pack 1.0/gltf/alpha_00.bin"),
        "BIN-alpha_00-edited",
    )
    .unwrap();
    let staged = env.stage_folder("2.0.0", &v2, 7);
    let imp = &staged.report.impact;
    assert_eq!(imp.len(), 1, "{imp:?}");
    assert_eq!(imp[0].asset, changed_id);
    assert_eq!(imp[0].format, "gltf");
    assert!(imp[0].project.ends_with("game"));
    assert!(staged
        .report
        .attention
        .iter()
        .any(|a| a.code == AttentionCode::ProjectUnreadable && !a.blocking));
    // The project's own files were only read.
    assert!(proj.join("assets.lock").exists());
}

#[test]
fn real_tombstones_block_until_accepted() {
    let env = Env::new();
    let v1 = env.add_fixture(7);
    let v2 = env.dir("src/v2");
    common::copy_tree(&v1, &v2);
    // Half of Beta's assets go.
    fs::remove_file(v2.join("Beta Pack 1.0/obj/table.obj")).unwrap();
    let staged = env.stage_folder("2.0.0", &v2, 7);
    assert_eq!(staged.report.assets.tombstoned, 1);
    let slugs: Vec<String> = staged
        .report
        .blocking_subpacks()
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert_eq!(slugs.len(), 1, "{:?}", staged.report.attention);
    let err = apply::apply(&env.cfg, &apply_req(&staged.dir, &[])).unwrap_err();
    assert!(matches!(
        guard_of(&err),
        GuardError::TombstonesNotAccepted(s) if *s == slugs
    ));
    let accept: Vec<&str> = slugs.iter().map(String::as_str).collect();
    apply::apply(&env.cfg, &apply_req(&staged.dir, &accept)).unwrap();
    assert_eq!(env.ledger(PACK).ledger.header.tombstoned, 1);
}
