//! WP-76C1 (contract v5 §19.26.11, issue 34): analysis claims. A pack's signature moves only for
//! analysis rows its own analysis jobs claimed, so `analyze pb` reloads pb and no other pack that
//! shares a blob with it. The read and job hooks are process-wide, so these tests run one at a time.

#[path = "fixtures/wp43/env.rs"]
mod env;
#[path = "fixtures/wp43/synth.rs"]
mod synth;

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use asset_catalog::analysis::{
    self, analyze, analyze_finish, analyze_plan, analyze_step, AnalyzeReport, AnalyzeRequest,
};
use asset_catalog::ingest::{self, PackAddRequest};
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use asset_core::index::{build, schema};
use env::Env;

static LOCK: Mutex<()> = Mutex::new(());

/// QA-9 O-2: the number of never-analyzed PNGs of pack pa.
const PA_PNGS: u32 = 3000;

/// Add the folder `<tmp>/src/<pack>` with `files` as a catalog pack; `seed` keeps IDs of
/// different packs apart.
fn add(e: &Env, pack: &str, files: &[(String, Vec<u8>)], seed: u64) {
    for (rel, bytes) in files {
        e.write(pack, rel, bytes);
    }
    ingest::pack_add_with(
        &e.cfg,
        &PackAddRequest {
            pack: pack.parse().unwrap(),
            from: e.pack_dir(pack),
            version: "1.0.0".parse().unwrap(),
            title: None,
            publisher: None,
            license: Some("CC0-1.0".into()),
            rules: None,
            sha256: false,
            ignore: vec![],
        },
        &FixedClock("2026-01-01T00:00:00Z".into()),
        &mut IdMinter::seeded(seed),
    )
    .unwrap();
}

/// A 4 x 4 flat PNG of its own for every `n` below 65536 (`synth::swatch` repeats after 256).
fn distinct_png(n: u32) -> Vec<u8> {
    let c = [(n % 256) as u8, (n / 256 % 256) as u8, 77, 255];
    synth::png(4, 4, move |_, _| c)
}

fn pngs(prefix: &str, count: u32, first: u32) -> Vec<(String, Vec<u8>)> {
    (0..count)
        .map(|i| (format!("{prefix}/img_{i:04}.png"), distinct_png(first + i)))
        .collect()
}

fn req(packs: &[&str], force: bool) -> AnalyzeRequest {
    AnalyzeRequest {
        packs: packs.iter().map(|s| (*s).to_owned()).collect(),
        budget: None,
        threads: 4,
        force,
        limits: Default::default(),
    }
}

fn run(e: &Env, packs: &[&str], force: bool) -> AnalyzeReport {
    let rep = analyze(&e.cfg, &req(packs, force), &|_| {}).unwrap();
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    rep
}

/// `slug -> (packs.id, catalog_sig)` of the index. A pack the sync reloads is deleted and
/// inserted again, so its row id changes unless it is the last pack.
fn packs(e: &Env) -> BTreeMap<String, (i64, String)> {
    let c = schema::open_reader(&e.cfg.index).unwrap();
    let mut st = c
        .prepare("SELECT slug, id, catalog_sig FROM packs")
        .unwrap();
    let rows = st
        .query_map((), |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))
        .unwrap();
    rows.map(Result::unwrap).collect()
}

fn generation(e: &Env) -> i64 {
    let c = schema::open_reader(&e.cfg.index).unwrap();
    schema::read_meta(&c).unwrap().unwrap().generation
}

fn sync(e: &Env) -> asset_core::index::sync::SyncReport {
    asset_core::index::sync::sync(e.cfg.catalog().unwrap(), &e.cfg.index).unwrap()
}

fn claims(e: &Env, slug: &str) -> i64 {
    e.cache_count(
        "SELECT count(*) FROM analysis_claims WHERE slug = ?1",
        Some(slug),
    )
}

fn flag(e: &Env) -> Option<String> {
    e.cache_strings("SELECT value FROM cache_flags WHERE name = 'claims'")
        .pop()
}

/// Fact facets of the asset of pack `slug` named `name`.
fn fact_facets(e: &Env, slug: &str, name: &str) -> Vec<String> {
    let c = schema::open_reader(&e.cfg.index).unwrap();
    let mut st = c
        .prepare(
            "SELECT f.name || '=' || f.value FROM facets f JOIN assets a ON a.id = f.asset_id \
             JOIN packs p ON p.id = a.pack_id WHERE p.slug = ?1 AND a.name = ?2 AND f.source = 'fact' \
             ORDER BY 1",
        )
        .unwrap();
    let rows = st
        .query_map([slug.to_owned(), name.to_owned()], |r| r.get(0))
        .unwrap();
    rows.map(Result::unwrap).collect()
}

/// Wait until the clock second changes, so a rewritten row has a newer `created_at`.
fn next_second() {
    let s = schema::unix_now();
    while schema::unix_now() == s {
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// pa = `PA_PNGS` PNGs, pb = 2 PNGs, one a byte copy of a pa file (QA-9 O-2).
fn o2(e: &Env) -> Vec<(String, Vec<u8>)> {
    let pa = pngs("A", PA_PNGS, 10_000);
    add(e, "pa", &pa, 7);
    let pb = vec![
        ("B/copy.png".to_owned(), pa[17].1.clone()),
        ("B/own.png".to_owned(), synth::swatch(90_000)),
    ];
    add(e, "pb", &pb, 8);
    pa
}

/// §19.26.11 proof (QA-9 O-2), then `analyze pa` moves pa's signature.
#[test]
fn claims_o2_repro() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    o2(&e);
    sync(&e);
    assert_eq!(flag(&e).as_deref(), Some("v1"), "the first sync switches");
    let before = packs(&e);
    let g0 = generation(&e);

    let rep = run(&e, &["pb"], false);
    assert_eq!(rep.packs[0].analyzed, 2);
    let after = packs(&e);
    assert_eq!(
        after["pa"], before["pa"],
        "pa: catalog_sig byte-identical, not reloaded"
    );
    assert_ne!(after["pb"].1, before["pb"].1, "pb's signature changed");
    assert!(after["pb"].1.contains("+a2."), "{}", after["pb"].1);
    assert_eq!(generation(&e), g0 + 1, "one sync applied");
    assert_eq!(claims(&e, "pb"), 2);
    assert_eq!(claims(&e, "pa"), 0);
    // The row pb wrote for the shared blob is there for pa too, but pa has not claimed it.
    assert!(!sync(&e).applied);

    // `analyze pa`: 2999 new rows, one found current (claimed too); pa reloads.
    let rep = run(&e, &["pa"], false);
    assert_eq!(rep.packs[0].analyzed, u64::from(PA_PNGS) - 1);
    assert_eq!(rep.packs[0].cached, 1);
    let last = packs(&e);
    assert_ne!(last["pa"].1, after["pa"].1, "analyze pa moves pa");
    assert!(
        last["pa"].1.contains(&format!("+a{PA_PNGS}.")),
        "{}",
        last["pa"].1
    );
    assert_eq!(last["pb"], after["pb"], "and not pb");
    assert_eq!(claims(&e, "pa"), i64::from(PA_PNGS));
}

/// The facts of a blob that another pack analyzed reach a pack once it is analyzed itself: its
/// row is found current and claimed, so the pack reloads even though no row was written.
#[test]
fn claims_shared_facts() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    let glb = synth::model_glb("shared", 2);
    add(&e, "pa", &[("A/robot.glb".to_owned(), glb.clone())], 7);
    add(
        &e,
        "pb",
        &[
            ("B/robot.glb".to_owned(), glb),
            ("B/own.png".to_owned(), synth::swatch(5)),
        ],
        8,
    );
    sync(&e);
    let before = packs(&e);

    run(&e, &["pb"], false);
    let after = packs(&e);
    assert_eq!(after["pa"], before["pa"]);
    assert_eq!(
        fact_facets(&e, "pb", "robot"),
        ["animated=false", "rigged=true"]
    );
    assert!(
        fact_facets(&e, "pa", "robot").is_empty(),
        "pa did not reload"
    );

    let rep = run(&e, &["pa"], false);
    assert_eq!((rep.packs[0].analyzed, rep.packs[0].cached), (0, 1));
    let last = packs(&e);
    assert_ne!(last["pa"].1, after["pa"].1, "the claim moves pa");
    assert_eq!(last["pb"], after["pb"]);
    assert_eq!(
        fact_facets(&e, "pa", "robot"),
        ["animated=false", "rigged=true"]
    );

    // Nothing new to claim: no sync, nothing moves.
    let g = generation(&e);
    run(&e, &["pa", "pb"], false);
    assert_eq!(generation(&e), g);
    assert_eq!(packs(&e), last);
}

/// The pre-WP-76 marker of every pack, computed here from the index and the cache: every
/// analysis row (not `refs`) of the distinct `b3:` blobs of the pack's analyzed files.
fn old_markers(e: &Env) -> BTreeMap<String, String> {
    let index = schema::open_reader(&e.cfg.index).unwrap();
    let cache = schema::open_cache(&e.cfg.cache).unwrap();
    let mut out = BTreeMap::new();
    for slug in packs(e).keys() {
        let mut st = index
            .prepare(
                "SELECT DISTINCT f.hash FROM files f JOIN packs p ON p.id = f.pack_id \
                 WHERE p.slug = ?1 AND f.hash LIKE 'b3:%' AND f.ext IN ('glb','png')",
            )
            .unwrap();
        let hashes: Vec<String> = st
            .query_map([slug.clone()], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        let (mut n, mut versions, mut newest) = (0i64, 0i64, 0i64);
        for h in hashes {
            let mut st = cache
                .prepare("SELECT version, created_at FROM analysis WHERE blob = ?1 AND analyzer <> 'refs'")
                .unwrap();
            for r in st
                .query_map([h], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))
                .unwrap()
            {
                let (v, c) = r.unwrap();
                n += 1;
                versions += v;
                newest = newest.max(c);
            }
        }
        let m = if n == 0 {
            String::new()
        } else {
            format!("+a{n}.{}", (versions << 40) | (newest & ((1i64 << 40) - 1)))
        };
        out.insert(slug.clone(), m);
    }
    out
}

/// Test helper: the state an index and cache have before WP-76. The claims tables are dropped
/// and the index is rebuilt in backfill mode (the pre-WP-76 marker), then the tables that rebuild
/// recorded are dropped again.
fn downgrade(e: &Env) {
    let drop = || {
        let c = schema::open_cache(&e.cfg.cache).unwrap();
        c.execute_batch("DROP TABLE analysis_claims; DROP TABLE cache_flags;")
            .unwrap();
    };
    drop();
    build::rebuild(e.cfg.catalog().unwrap(), &e.cfg.index).unwrap();
    drop();
}

/// The first sync of this build over an analyzed pre-WP-76 catalog changes no signature.
#[test]
fn claims_upgrade_noop() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    let glb = synth::model_glb("shared", 0);
    let mut pa = pngs("A", 40, 100);
    pa.push(("A/cube.glb".to_owned(), glb.clone()));
    add(&e, "pa", &pa, 7);
    let pb = vec![
        ("B/copy.png".to_owned(), pa[3].1.clone()),
        ("B/cube.glb".to_owned(), glb),
        ("B/own.png".to_owned(), synth::swatch(7_000)),
    ];
    add(&e, "pb", &pb, 8);
    add(&e, "pc", &pngs("C", 5, 8_000), 9); // never analyzed
    run(&e, &["pa"], false);
    next_second();
    run(&e, &["pb"], false);

    downgrade(&e);
    let c = schema::open_cache(&e.cfg.cache).unwrap();
    // The tables are back (empty) after any open, and nothing says claimed mode.
    assert_eq!(schema::claims_mode(&c), schema::ClaimsMode::Backfill);
    drop(c);
    let old = packs(&e);
    let markers = old_markers(&e);
    for (slug, (_, sig)) in &old {
        let m = &markers[slug];
        assert!(sig.ends_with(m.as_str()), "{slug}: {sig} vs {m}");
    }
    assert_eq!(markers["pc"], "");
    assert!(!markers["pa"].is_empty() && !markers["pb"].is_empty());
    let g0 = generation(&e);

    // Opened with this build: the first sync.
    let rep = sync(&e);
    assert!(rep.packs_updated.is_empty(), "{:?}", rep.packs_updated);
    assert!(!rep.applied);
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);
    assert_eq!(packs(&e), old, "every catalog_sig byte-identical");
    assert_eq!(generation(&e), g0);
    assert_eq!(flag(&e).as_deref(), Some("v1"));
    // One claim per (pack, blob, analyzer) row: pa 41 blobs, pb 3 (two shared with pa), pc none.
    let rows = |slug: &str| -> i64 {
        let mut n = 0;
        let index = schema::open_reader(&e.cfg.index).unwrap();
        let mut st = index
            .prepare(
                "SELECT DISTINCT f.hash FROM files f JOIN packs p ON p.id = f.pack_id \
                 WHERE p.slug = ?1 AND f.ext IN ('glb','png')",
            )
            .unwrap();
        let hashes: Vec<String> = st
            .query_map([slug.to_owned()], |r| r.get(0))
            .unwrap()
            .map(Result::unwrap)
            .collect();
        for h in hashes {
            n += e.cache_count(
                "SELECT count(*) FROM analysis WHERE blob = ?1 AND analyzer <> 'refs'",
                Some(&h),
            );
        }
        n
    };
    assert_eq!((claims(&e, "pa"), rows("pa")), (41, 41));
    assert_eq!((claims(&e, "pb"), rows("pb")), (3, 3));
    assert_eq!(claims(&e, "pc"), 0);
    assert_eq!(
        e.cache_count("SELECT count(*) FROM analysis_claims", None),
        44
    );
    // The cache format is unchanged.
    assert_eq!(e.cache_count("PRAGMA user_version", None), 2);

    // Claimed mode from now on: still nothing to do, and analyze pb moves pb only.
    assert!(!sync(&e).applied);
    next_second();
    run(&e, &["pb"], true);
    let now = packs(&e);
    assert_eq!(now["pa"], old["pa"]);
    assert_eq!(now["pc"], old["pc"]);
    assert_ne!(now["pb"].1, old["pb"].1);
}

/// `analyze pb --force` rewrites the shared rows; pa does not move.
#[test]
fn claims_force() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    let pa = pngs("A", 20, 300);
    add(&e, "pa", &pa, 7);
    add(
        &e,
        "pb",
        &[
            ("B/copy.png".to_owned(), pa[2].1.clone()),
            ("B/own.png".to_owned(), synth::swatch(9_000)),
        ],
        8,
    );
    run(&e, &["pa", "pb"], false);
    let before = packs(&e);
    assert!(before["pa"].1.contains("+a20."));
    assert!(before["pb"].1.contains("+a2."));
    let g0 = generation(&e);

    next_second();
    let rep = run(&e, &["pb"], true);
    assert_eq!(rep.packs[0].analyzed, 2);
    let after = packs(&e);
    assert_eq!(after["pa"], before["pa"], "pa byte-identical, not reloaded");
    assert_ne!(after["pb"].1, before["pb"].1);
    assert_eq!(generation(&e), g0 + 1);
    assert!(!sync(&e).applied, "and pa does not reload later either");
}

/// A canceled job claims its finished items only.
#[test]
fn claims_cancel() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    let pa = pngs("A", 60, 500);
    add(&e, "pa", &pa, 7);
    // Two rows exist before the job: found current, so finished at plan time.
    add(
        &e,
        "pb",
        &[
            ("B/x.png".to_owned(), pa[0].1.clone()),
            ("B/y.png".to_owned(), pa[1].1.clone()),
        ],
        8,
    );
    run(&e, &["pb"], false);
    assert_eq!(claims(&e, "pa"), 0);

    analysis::set_read_hook(Some(Arc::new(|_: &std::path::Path| {
        std::thread::sleep(Duration::from_millis(5))
    })));
    let mut job = analyze_plan(
        &e.cfg,
        &AnalyzeRequest {
            threads: 1,
            ..req(&["pa"], false)
        },
    )
    .unwrap();
    assert_eq!(job.total(), 58);
    analyze_step(&e.cfg, &mut job, Some(Duration::from_millis(40)), &|_| {}).unwrap();
    analysis::set_read_hook(None);
    let done = job.done();
    assert!(done > 0 && done < job.total(), "a partial job: {done}");
    let rep = analyze_finish(&e.cfg, job); // the cancel path
    assert!(!rep.complete);
    let written = rep.packs[0].analyzed;
    assert_eq!(written, done);
    assert_eq!(rep.packs[0].cached, 2);
    // Written items plus the two found current; nothing for the items never run.
    assert_eq!(claims(&e, "pa"), i64::try_from(written).unwrap() + 2);
    assert_eq!(
        e.cache_count(
            "SELECT count(*) FROM analysis_claims c LEFT JOIN analysis a \
             ON a.blob = c.blob AND a.analyzer = c.analyzer WHERE a.blob IS NULL",
            None
        ),
        0,
        "every claim has its row"
    );
    let sig = &packs(&e)["pa"].1;
    assert!(sig.contains(&format!("+a{}.", written + 2)), "{sig}");
}

/// The claims of a pack the sync removes are deleted.
#[test]
fn claims_removed_pack() {
    let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let e = Env::new();
    add(&e, "pa", &pngs("A", 3, 600), 7);
    add(&e, "pb", &pngs("B", 4, 700), 8);
    run(&e, &["pa", "pb"], false);
    assert_eq!((claims(&e, "pa"), claims(&e, "pb")), (3, 4));

    std::fs::remove_dir_all(build::packs_dir(e.cfg.catalog().unwrap()).join("pb")).unwrap();
    let rep = sync(&e);
    assert_eq!(rep.packs_removed, ["pb"]);
    assert_eq!((claims(&e, "pa"), claims(&e, "pb")), (3, 0));
    assert_eq!(
        e.cache_count(
            "SELECT count(*) FROM analysis WHERE analyzer = 'image'",
            None
        ),
        7,
        "rows stay"
    );
}
