//! `gen`: corpus.tsv.gz + S4 unit ndjson -> data/files.tsv, data/units.tsv (+ optional sparse tree).
//! Pads with seeded synthetic records under `zz-synthetic/` (recombined real directories and names).
use std::collections::{BTreeMap, HashSet};
use std::io::{BufRead, BufReader, Write};

use crate::util::*;

struct Row {
    coll: String,
    pack: String,
    rel: String,
    size: u64,
    format: String,
    category: String,
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545F4914F6CDD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

const FORMAT_DIRS: [&str; 4] = ["fbx", "fbx(unity)", "gltf", "obj"];

/// Port of S1 `reconcile.py::logical`: lowercase, drop format dirs, drop extension.
fn logical(rel: &str) -> String {
    let lc = rel.to_lowercase();
    let segs: Vec<&str> = lc.split('/').collect();
    let (last, dirs) = segs.split_last().unwrap();
    let stem = match last.rfind('.') {
        Some(i) if i > 0 => &last[..i],
        _ => last,
    };
    let mut v: Vec<&str> = dirs.iter().copied().filter(|s| !FORMAT_DIRS.contains(s)).collect();
    v.push(stem);
    v.join("/")
}

fn write_tsv(path: &str, recs: &[Rec]) {
    let mut w = std::io::BufWriter::new(std::fs::File::create(path).unwrap());
    for r in recs {
        writeln!(w, "{}\t{}\t{}\t{}\t{}\t{}", r.path, r.pack, r.category, r.kind, r.tags, r.size).unwrap();
    }
}

fn sort_recs(v: &mut Vec<Rec>) {
    v.sort_by_cached_key(|r| {
        let (k, p) = path_key(&r.path);
        (k, p.to_string())
    });
}

fn subsample<T>(v: Vec<T>, keep: usize) -> Vec<T> {
    if keep >= v.len() {
        return v;
    }
    let n = v.len();
    let mut idx: Vec<usize> = (0..keep).map(|i| i * n / keep).collect();
    idx.dedup();
    let mut out = Vec::with_capacity(idx.len());
    let mut it = idx.into_iter().peekable();
    for (i, x) in v.into_iter().enumerate() {
        if it.peek() == Some(&i) {
            out.push(x);
            it.next();
        }
    }
    out
}

pub fn run(a: &Args) {
    let corpus = a.get("corpus", "");
    let units_dir = a.get("s4-units", "");
    let data = a.get("data", "data");
    let n = a.num("n", 250_000);
    let tree = a.get("make-tree", "");
    std::fs::create_dir_all(&data).unwrap();

    // 1. real rows
    let gz = flate2::read::GzDecoder::new(std::fs::File::open(&corpus).unwrap());
    let mut real: Vec<Row> = Vec::new();
    for (i, line) in BufReader::new(gz).lines().enumerate() {
        if i == 0 {
            continue;
        }
        let line = line.unwrap();
        let f: Vec<&str> = line.split('\t').collect();
        real.push(Row { coll: f[0].into(), pack: f[1].into(), rel: f[2].into(), size: f[3].parse().unwrap(), format: f[4].into(), category: f[5].into() });
    }
    assert_eq!(real.len(), 243_885, "STOP: corpus is not 243,885 rows");
    let mut files: Vec<Rec> = real
        .iter()
        .map(|r| Rec { path: format!("{}/{}", r.coll, r.rel), pack: r.pack.clone(), category: r.category.clone(), kind: r.format.clone(), tags: String::new(), size: r.size })
        .collect();

    // 2. synthetic padding to 250,000
    let pad = 250_000 - real.len();
    let mut rng = Rng(0x5EED_0005_u64);
    let mut seen: HashSet<String> = files.iter().map(|r| r.path.clone()).collect();
    let mut synth: Vec<Rec> = Vec::with_capacity(pad);
    while synth.len() < pad {
        let (a_, b_) = (&real[rng.below(real.len())], &real[rng.below(real.len())]);
        let dir = a_.rel.rsplit_once('/').map(|x| x.0).unwrap_or("");
        let name = b_.rel.rsplit('/').next().unwrap();
        let mut p = if dir.is_empty() { format!("zz-synthetic/{name}") } else { format!("zz-synthetic/{dir}/{name}") };
        let mut k = 1;
        while seen.contains(&p) {
            let (stem, ext) = match name.rfind('.') {
                Some(i) if i > 0 => (&name[..i], &name[i..]),
                _ => (name, ""),
            };
            p = if dir.is_empty() { format!("zz-synthetic/{stem}_{k}{ext}") } else { format!("zz-synthetic/{dir}/{stem}_{k}{ext}") };
            k += 1;
        }
        seen.insert(p.clone());
        synth.push(Rec { path: p, pack: format!("{} (synthetic)", a_.pack), category: b_.category.clone(), kind: b_.format.clone(), tags: String::new(), size: b_.size });
    }
    files.extend(synth);
    assert_eq!(files.len(), 250_000);

    // 3. units
    let mut units: Vec<Rec> = Vec::new();
    for (name, coll, strip) in [("kaykit", "kaykit-complete-v5", ""), ("kenney", "kenney-all-in-one-3.5.0", "kenney:"), ("limezu", "modern-exteriors-win", "limezu:")] {
        let f = std::fs::File::open(format!("{units_dir}/{name}.units.ndjson")).unwrap();
        for line in BufReader::new(f).lines() {
            let v: serde_json::Value = serde_json::from_str(&line.unwrap()).unwrap();
            let key = v["unit_key"].as_str().unwrap();
            let key = key.strip_prefix(strip).unwrap_or(key);
            let mut tags: Vec<String> = v["tokens"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
            if let Some(m) = v["facets"].as_object() {
                for (k, x) in m {
                    match x {
                        serde_json::Value::String(s) => tags.push(s.to_lowercase()),
                        serde_json::Value::Number(nn) => tags.push(nn.to_string()),
                        serde_json::Value::Bool(true) => tags.push(k.clone()),
                        _ => {}
                    }
                }
            }
            units.push(Rec {
                path: format!("{coll}/{key}"),
                pack: v["pack"].as_str().unwrap_or("").to_string(),
                category: v["category"].as_str().unwrap_or("").to_string(),
                kind: v["kind"].as_str().unwrap_or("").to_string(),
                tags: tags.join(" "),
                size: 0,
            });
        }
    }
    // Modern Interiors (both copies) and synthetic: S1 crude collapse (logical key), first row supplies pack/category.
    let mut groups: BTreeMap<String, Rec> = BTreeMap::new();
    let crude = |colls: &dyn Fn(&str) -> bool, groups: &mut BTreeMap<String, Rec>, rows: Vec<(&str, &str, &str, &str)>| {
        for (path, pack, cat, _fmt) in rows {
            let top = path.split('/').next().unwrap();
            if !colls(top) {
                continue;
            }
            let (c, rel) = path.split_once('/').unwrap();
            let key = format!("{c}/{}", logical(rel));
            groups.entry(key.clone()).or_insert_with(|| Rec {
                path: key,
                pack: pack.to_string(),
                category: String::new(),
                kind: if cat == "image_pixel" { "sprite".to_string() } else { cat.to_string() },
                tags: String::new(),
                size: 0,
            });
        }
    };
    let rows: Vec<(&str, &str, &str, &str)> = files.iter().map(|r| (r.path.as_str(), r.pack.as_str(), r.category.as_str(), r.kind.as_str())).collect();
    crude(&|c| c.starts_with("modern-interiors") || c.starts_with("moderninteriors") || c == "zz-synthetic", &mut groups, rows);
    units.extend(groups.into_values());

    // 4. stats (full set, before subsampling)
    let coll_of = |p: &str| p.split('/').next().unwrap().to_string();
    let mut fc: BTreeMap<String, (usize, u64)> = BTreeMap::new();
    for r in &files {
        let e = fc.entry(coll_of(&r.path)).or_default();
        e.0 += 1;
        e.1 += r.size;
    }
    let mut uc: BTreeMap<String, usize> = BTreeMap::new();
    for r in &units {
        *uc.entry(coll_of(&r.path)).or_default() += 1;
    }
    let total_bytes: u64 = files.iter().map(|r| r.size).sum();
    let stats = serde_json::json!({
        "files_total": files.len(), "units_total": units.len(), "bytes_total": total_bytes,
        "real_files": 243885, "synthetic_files": pad,
        "per_collection": fc.iter().map(|(k, v)| (k.clone(), serde_json::json!({"files": v.0, "bytes": v.1, "units": uc.get(k).copied().unwrap_or(0)}))).collect::<serde_json::Map<_, _>>(),
    });
    println!("{}", serde_json::to_string_pretty(&stats).unwrap());
    if a.has("stats-out") {
        std::fs::write(a.get("stats-out", ""), serde_json::to_string_pretty(&stats).unwrap()).unwrap();
    }

    // 5. subsample, order, write
    if n < files.len() {
        let ku = units.len() * n / files.len();
        sort_recs(&mut files);
        sort_recs(&mut units);
        files = subsample(files, n);
        units = subsample(units, ku);
    }
    sort_recs(&mut files);
    sort_recs(&mut units);
    write_tsv(&format!("{data}/files.tsv"), &files);
    write_tsv(&format!("{data}/units.tsv"), &units);
    println!("wrote {} files, {} units to {data}", files.len(), units.len());

    // 6. sparse tree
    if !tree.is_empty() {
        let t = std::time::Instant::now();
        let mut made: HashSet<String> = HashSet::new();
        let mut cnt = 0usize;
        for r in &files {
            let full = std::path::Path::new(&tree).join(&r.path);
            let parent = full.parent().unwrap().to_string_lossy().to_string();
            if !made.contains(&parent) {
                std::fs::create_dir_all(&parent).unwrap();
                made.insert(parent);
            }
            let f = std::fs::File::create(&full).unwrap_or_else(|e| panic!("create {:?}: {e}", full));
            f.set_len(r.size).unwrap();
            cnt += 1;
        }
        println!("tree: {cnt} sparse files, {} dirs, {:.1}s under {tree}", made.len(), t.elapsed().as_secs_f64());
    }
}
