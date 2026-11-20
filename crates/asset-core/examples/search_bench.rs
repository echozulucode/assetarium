//! 250k-file index and search bench (WP-17, implementation-plan §7 performance bars). Not in `ci`.
//!
//! ```text
//! cargo run --release -p asset-core --example search_bench -- [rows|facets] [--files 250000] [--dir DIR]
//! ```
//!
//! `rows` / `facets` (WP-44) run only the gallery classes: `ranked_rows` per query class,
//! `facet_counts`, `hits_for_rows(200)` (bars: contract v5 §19.5.4).
//!
//! ```text
//! ```
//! Generates a synthetic catalog (made-up names, five packs, no asset files) in a temp folder,
//! builds the index, then reports build time, cold open (a fresh process: open, load, first page),
//! peak RSS of that process and p50/p95/max per query class at both levels.
#[path = "../tests/fixtures/wp17/common.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use asset_core::index::build;
use asset_core::index::sync::sync;
use asset_core::search::catalog::{Catalog, Filters, Level, Levels, SearchRequest};
use common::{write_pack, Group, PackSpec};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const NOUNS: &[&str] = &[
    "wall", "door", "tree", "rock", "crate", "barrel", "table", "chair", "bed", "lamp", "torch",
    "chest", "sword", "shield", "axe", "bow", "arrow", "potion", "key", "coin", "gem", "tile",
    "grass", "water", "sand", "dirt", "stone", "brick", "fence", "gate", "bridge", "tower",
    "house", "roof", "window", "floor", "stairs", "ladder", "banner", "flag", "bush", "flower",
    "mushroom", "log", "stump", "cart", "wheel", "anvil", "forge", "bench", "shelf", "book",
    "scroll", "skull", "bone", "cloud", "sun", "moon", "star", "heart", "button", "panel", "icon",
    "arrow2", "cursor", "slot", "bar", "frame", "pump", "pipe", "valve", "tank", "computer",
    "monitor", "console", "keyboard", "cabinet", "sofa", "kitchen", "sink", "stove", "fridge",
    "bathtub", "toilet", "mirror", "rug", "curtain", "plant", "vase", "clock",
];
const ADJ: &[&str] = &[
    "wood",
    "iron",
    "gold",
    "small",
    "big",
    "broken",
    "old",
    "new",
    "red",
    "blue",
    "green",
    "dark",
    "light",
    "stone",
    "round",
    "square",
    "tall",
    "short",
    "open",
    "closed",
    "caf\u{e9}",
    "ma\u{f1}ana",
    "rusty",
    "fancy",
];
const FOLDERS: &[&str] = &[
    "Models", "Sprites", "Tiles", "UI", "Props", "Terrain", "Interior", "Exterior",
];

fn arg(args: &[String], k: &str) -> Option<String> {
    args.iter()
        .position(|a| a == k)
        .and_then(|i| args.get(i + 1))
        .cloned()
}

fn rss_kb(field: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with(field))
                .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse().ok()))
        })
        .unwrap_or(0)
}

fn gen_catalog(root: &Path, total_files: usize, packs: usize) -> usize {
    let per_pack = total_files / packs;
    let mut rng = Rng(0x5EED_0017);
    let mut files_written = 0;
    for p in 0..packs {
        let slug = format!("synthetic-pack-{p}");
        let mut spec = PackSpec::new(&slug, &format!("Synthetic Pack {p}"));
        for s in 0..4 {
            spec = spec.subpack(
                &format!("Sub Pack {s}"),
                &format!("sub-pack-{s}"),
                &format!("sub{s}"),
                None,
            );
        }
        let mut n_files = 0usize;
        let mut i = 0usize;
        while n_files < per_pack {
            let folder = format!("Sub Pack {}", rng.below(4));
            let noun = NOUNS[rng.below(NOUNS.len())];
            let adj = ADJ[rng.below(ADJ.len())];
            let name = format!("{adj}_{noun}_{i:05}");
            i += 1;
            if rng.below(100) < 20 {
                spec = spec.group(Group::model(&folder, &name));
                n_files += 4;
            } else {
                let dir = FOLDERS[rng.below(FOLDERS.len())];
                spec = spec.group(Group::image(&folder, dir, &name));
                n_files += 1;
            }
        }
        let w = write_pack(root, &spec);
        files_written += w.files;
    }
    files_written
}

fn first_query_and_report(db: &Path, mode: &str) {
    let t0 = Instant::now();
    let (levels, level) = match mode {
        "assets" => (Levels::only(Level::Assets), Level::Assets),
        "files" => (Levels::only(Level::Files), Level::Files),
        _ => (Levels::BOTH, Level::Files),
    };
    let cat = Catalog::open_levels(db, levels).unwrap();
    let load = t0.elapsed();
    let t1 = Instant::now();
    let r = SearchRequest {
        query: "wall".into(),
        level,
        ..SearchRequest::default()
    };
    let page = cat.search(&r).unwrap();
    let first = t1.elapsed();
    println!(
        "COLD {mode} load_ms={:.1} first_page_ms={:.1} total_hits={} assets={} files={} vm_hwm_mb={:.1} vm_rss_mb={:.1}",
        load.as_secs_f64() * 1e3,
        first.as_secs_f64() * 1e3,
        page.total,
        cat.asset_count(),
        cat.file_count(),
        rss_kb("VmHWM:") as f64 / 1024.0,
        rss_kb("VmRSS:") as f64 / 1024.0,
    );
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(String::as_str) == Some("__open") {
        first_query_and_report(
            Path::new(&args[2]),
            args.get(3).map_or("both", String::as_str),
        );
        return;
    }
    let total: usize = arg(&args, "--files").map_or(250_000, |v| v.parse().unwrap());
    let keep: Option<PathBuf> = arg(&args, "--dir").map(PathBuf::from);
    let tmp = tempfile::tempdir().unwrap();
    let root = keep.clone().unwrap_or_else(|| tmp.path().to_path_buf());
    let cat = root.join("catalog");
    let db = root.join("data").join("index.sqlite3");
    std::fs::create_dir_all(&cat).unwrap();

    let t = Instant::now();
    let packs: usize = arg(&args, "--packs").map_or(5, |v| v.parse().unwrap());
    let nfiles = gen_catalog(&cat, total, packs);
    println!(
        "generated catalog: {nfiles} files in {:.1}s (synthetic names, no asset files)",
        t.elapsed().as_secs_f64()
    );

    let t = Instant::now();
    let rep = sync(&cat, &db).unwrap();
    println!(
        "first build (sync -> rebuild): {:.2}s, {} errors, generation {}",
        t.elapsed().as_secs_f64(),
        rep.errors.len(),
        rep.generation
    );
    let t = Instant::now();
    let rb = build::rebuild(&cat, &db).unwrap();
    println!(
        "full rebuild: {:.2}s ({} packs, {} files, {} assets)",
        t.elapsed().as_secs_f64(),
        rb.packs,
        rb.files,
        rb.assets
    );
    let t = Instant::now();
    let none = sync(&cat, &db).unwrap();
    println!(
        "no-change sync: {:.0} ms (applied={})",
        t.elapsed().as_secs_f64() * 1e3,
        none.applied
    );
    let size = std::fs::metadata(&db).map_or(0, |m| m.len());
    println!("index.sqlite3: {:.1} MB", size as f64 / 1e6);

    if args.iter().any(|a| a == "lists") {
        lists_section(&db);
        return;
    }
    let only_gallery = args.iter().any(|a| a == "rows" || a == "facets");
    // cold open in fresh processes
    let exe = std::env::current_exe().unwrap();
    for mode in ["files", "assets", "both"] {
        if only_gallery {
            break;
        }
        for i in 0..3 {
            let t = Instant::now();
            let out = Command::new(&exe)
                .arg("__open")
                .arg(&db)
                .arg(mode)
                .output()
                .unwrap();
            let wall = t.elapsed().as_secs_f64() * 1e3;
            let line = String::from_utf8_lossy(&out.stdout);
            println!(
                "cold open {mode} run {i}: process wall {wall:.0} ms; {}",
                line.trim()
            );
        }
    }

    // latency
    let t = Instant::now();
    let c = Catalog::open(&db).unwrap();
    println!(
        "in-process open+load: {:.0} ms",
        t.elapsed().as_secs_f64() * 1e3
    );
    let classes: Vec<(&str, Vec<(&str, Filters)>)> = vec![
        (
            "word",
            vec![
                ("wall", F),
                ("door", F),
                ("tree", F),
                ("sword", F),
                ("table", F),
            ],
        ),
        (
            "two-word",
            vec![
                ("stone wall", F),
                ("wood door", F),
                ("iron sword", F),
                ("old chest", F),
            ],
        ),
        (
            "phrase",
            vec![
                ("\"stone_wall\"", F),
                ("\"wood_door\"", F),
                ("\"red_table\"", F),
            ],
        ),
        (
            "exclusion",
            vec![
                ("door -wood", F),
                ("wall -stone", F),
                ("tile -red", F),
                ("tree -old", F),
            ],
        ),
        (
            "name glob",
            vec![
                ("tile_*", F),
                ("*_00001", F),
                ("wall_??", F),
                ("*_wall_0*", F),
            ],
        ),
        (
            "path glob",
            vec![
                ("Tiles/*.png", F),
                ("gltf/*_0001*.gltf", F),
                ("UI/*button*", F),
                ("Sub Pack 1/Sprites/*", F),
            ],
        ),
        (
            "re:",
            vec![
                ("re:^(wall|door)_", F),
                ("re:stone.*wall", F),
                ("re:_\\d{3}0\\.png$", F),
                ("re:(sword|axe)_0+1", F),
            ],
        ),
        ("short/prefix", vec![("ch", F), ("pu", F), ("ba", F)]),
        (
            "unicode",
            vec![("caf\u{e9}", F), ("cafe\u{301}", F), ("ma\u{f1}ana", F)],
        ),
        ("no-hit", vec![("zzzzqqq", F), ("qxqx wall", F)]),
        (
            "facet-only",
            vec![
                ("", pack_filter("synthetic-pack-1")),
                ("", kind_filter("model")),
                ("", sub_filter("sub1")),
            ],
        ),
        (
            "query + facet",
            vec![
                ("wall", pack_filter("synthetic-pack-2")),
                ("door", kind_filter("model")),
                ("tile", sub_filter("sub2")),
            ],
        ),
    ];
    let classes: Vec<(&str, Vec<(&str, Filters)>)> = classes;
    if !only_gallery {
        println!("\nlatency (ms), 3 warm-up + 20 timed runs per query, pooled per class\n");
        println!("| class | level | n | p50 | p95 | max | bar p95 |");
        println!("|---|---|---|---|---|---|---|");
        let mut worst: Vec<(String, f64, f64)> = Vec::new();
        for level in [Level::Files, Level::Assets] {
            for (class, qs) in &classes {
                let mut samples: Vec<f64> = Vec::new();
                for (q, f) in qs {
                    let r = SearchRequest {
                        query: (*q).to_owned(),
                        filters: f.clone(),
                        level,
                        limit: 50,
                        cursor: None,
                    };
                    for _ in 0..3 {
                        c.search(&r).unwrap();
                    }
                    for _ in 0..20 {
                        let t = Instant::now();
                        let p = c.search(&r).unwrap();
                        std::hint::black_box(&p);
                        samples.push(t.elapsed().as_secs_f64() * 1e3);
                    }
                }
                samples.sort_by(f64::total_cmp);
                let pct = |p: f64| {
                    samples[((samples.len() as f64 * p).ceil() as usize)
                        .saturating_sub(1)
                        .min(samples.len() - 1)]
                };
                let bar = if *class == "re:" { 200.0 } else { 50.0 };
                let lvl = if level == Level::Files {
                    "files"
                } else {
                    "assets"
                };
                println!(
                    "| {class} | {lvl} | {} | {:.1} | {:.1} | {:.1} | {bar} |",
                    samples.len(),
                    pct(0.5),
                    pct(0.95),
                    samples[samples.len() - 1]
                );
                worst.push((format!("{class}/{lvl}"), pct(0.95), bar));
            }
        }
        let fails: Vec<_> = worst.iter().filter(|(_, p, b)| p > b).collect();
        println!(
            "\nclasses over their p95 bar: {}",
            if fails.is_empty() {
                "none".to_owned()
            } else {
                format!("{fails:?}")
            }
        );
    }
    gallery(&c, &classes);
    println!(
        "this process peak RSS (includes the generator): {:.0} MB",
        rss_kb("VmHWM:") as f64 / 1024.0
    );
}

const F: Filters = Filters {
    packs: Vec::new(),
    subpacks: Vec::new(),
    kinds: Vec::new(),
    categories: Vec::new(),
    tags: Vec::new(),
    formats: Vec::new(),
    rigged: None,
    animated: None,
    folder: None,
    licenses: Vec::new(),
    tile_size: None,
    facets: Vec::new(),
    status: asset_core::search::catalog::StatusFilter::Active,
    exclude_formats: Vec::new(),
};

fn pack_filter(p: &str) -> Filters {
    Filters {
        packs: vec![p.into()],
        ..F
    }
}
fn kind_filter(k: &str) -> Filters {
    Filters {
        kinds: vec![k.into()],
        ..F
    }
}
fn sub_filter(s: &str) -> Filters {
    Filters {
        subpacks: vec![s.into()],
        ..F
    }
}

fn p95(samples: &mut [f64]) -> (f64, f64, f64) {
    samples.sort_by(f64::total_cmp);
    let pct = |p: f64| {
        samples[((samples.len() as f64 * p).ceil() as usize)
            .saturating_sub(1)
            .min(samples.len() - 1)]
    };
    (pct(0.5), pct(0.95), samples[samples.len() - 1])
}

/// WP-44 bars (contract v5 §19.5.4): `ranked_rows` p95 <= the class bar + 10 ms, `facet_counts`
/// p95 <= 150 ms, `hits_for_rows(200)` <= 10 ms.
fn gallery(c: &Catalog, classes: &[(&str, Vec<(&str, Filters)>)]) {
    println!("\ngallery primitives (ms), 3 warm-up + 10 timed runs per query, pooled per class\n");
    println!("| primitive | class | n | p50 | p95 | max | bar p95 |");
    println!("|---|---|---|---|---|---|---|");
    let mut over: Vec<String> = Vec::new();
    for (class, qs) in classes {
        let bar = if *class == "re:" { 210.0 } else { 60.0 };
        let mut rows_s: Vec<f64> = Vec::new();
        let mut facet_s: Vec<f64> = Vec::new();
        for (q, f) in qs {
            for _ in 0..3 {
                c.ranked_rows(q, f).unwrap();
            }
            for _ in 0..10 {
                let t = Instant::now();
                let r = c.ranked_rows(q, f).unwrap();
                std::hint::black_box(&r);
                rows_s.push(t.elapsed().as_secs_f64() * 1e3);
            }
            for _ in 0..3 {
                let t = Instant::now();
                let r = c.facet_counts(q, f, 50).unwrap();
                std::hint::black_box(&r);
                facet_s.push(t.elapsed().as_secs_f64() * 1e3);
            }
        }
        let (a, b, m) = p95(&mut rows_s);
        println!(
            "| ranked_rows | {class} | {} | {a:.1} | {b:.1} | {m:.1} | {bar} |",
            rows_s.len()
        );
        if b > bar {
            over.push(format!("ranked_rows/{class} {b:.1}"));
        }
        let (a, b, m) = p95(&mut facet_s);
        println!(
            "| facet_counts | {class} | {} | {a:.1} | {b:.1} | {m:.1} | 150 |",
            facet_s.len()
        );
        if b > 150.0 {
            over.push(format!("facet_counts/{class} {b:.1}"));
        }
    }
    // hits_for_rows(200): a window in the middle of a broad result
    let rr = c.ranked_rows("", &Filters::default()).unwrap();
    let mut hs: Vec<f64> = Vec::new();
    for k in 0..40usize {
        let start = (k * 997) % rr.rows.len().saturating_sub(200).max(1);
        let window = &rr.rows[start..(start + 200).min(rr.rows.len())];
        let t = Instant::now();
        let h = c.hits_for_rows(window, Some("wall"));
        std::hint::black_box(&h);
        hs.push(t.elapsed().as_secs_f64() * 1e3);
    }
    let (a, b, m) = p95(&mut hs);
    println!(
        "| hits_for_rows(200) | window | {} | {a:.2} | {b:.2} | {m:.2} | 10 |",
        hs.len()
    );
    if b > 10.0 {
        over.push(format!("hits_for_rows {b:.2}"));
    }
    let t = Instant::now();
    let _ = c.row_of("ast_zzzzzzzz");
    println!(
        "\nrow_of (miss, full scan): {:.2} ms",
        t.elapsed().as_secs_f64() * 1e3
    );
    println!(
        "gallery classes over their bar: {}",
        if over.is_empty() {
            "none".to_owned()
        } else {
            format!("{over:?}")
        }
    );
}

/// WP-67: `list_folders` and `list_taxonomy` through the same entry points the server uses (a
/// fresh read-only connection per call). The first call of each builds the per-generation cache.
fn lists_section(db: &Path) {
    use asset_core::index::schema::open_reader;
    use asset_core::search::lists::{list_folders, list_taxonomy, Taxonomy};
    fn stats(name: &str, mut v: Vec<f64>) {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let n = v.len();
        println!(
            "{name}: p50 {:.2} ms, p95 {:.2} ms, max {:.2} ms ({n} calls)",
            v[n / 2],
            v[(n * 95 / 100).min(n - 1)],
            v[n - 1]
        );
    }
    let tax = Taxonomy::v1();
    let packs: Vec<String> = {
        let c = open_reader(db).unwrap();
        asset_core::index::read::list_packs(&c, |_| true)
            .unwrap()
            .into_iter()
            .map(|p| p.slug)
            .collect()
    };
    let pack = packs[0].clone();
    let folders = ["", "Sub Pack 0", "Sub Pack 1", "Sub Pack 3"];
    // first (cold) call
    let t = Instant::now();
    let c = open_reader(db).unwrap();
    let l = list_taxonomy(&c, &tax, None).unwrap();
    println!(
        "taxonomy first call: {:.1} ms ({} kinds)",
        t.elapsed().as_secs_f64() * 1e3,
        l.kinds.len()
    );
    let t = Instant::now();
    let c = open_reader(db).unwrap();
    let l = list_folders(&c, &pack, None, 50).unwrap();
    println!(
        "folders first call (root of {pack}): {:.1} ms ({} subfolders)",
        t.elapsed().as_secs_f64() * 1e3,
        l.subfolders_total
    );
    let mut tx = Vec::new();
    let mut fx = Vec::new();
    for i in 0..30 {
        let t = Instant::now();
        let c = open_reader(db).unwrap();
        let _ = list_taxonomy(&c, &tax, if i % 3 == 2 { Some("theme") } else { None }).unwrap();
        tx.push(t.elapsed().as_secs_f64() * 1e3);
        for f in folders {
            let t = Instant::now();
            let c = open_reader(db).unwrap();
            let r = list_folders(&c, &pack, Some(f), 50);
            fx.push(t.elapsed().as_secs_f64() * 1e3);
            r.unwrap();
        }
    }
    stats("list_taxonomy (warm, incl. connection open)", tx);
    stats("list_folders  (warm, incl. connection open)", fx);
}
