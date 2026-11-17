//! Scan, rescan, persist and hash benchmarks; also the cross-platform read-only `walk`.
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use crate::util::*;

pub type Ent = (String, u64, i64);

fn mtime_ns(md: &std::fs::Metadata) -> i64 {
    md.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_nanos() as i64).unwrap_or(0)
}

fn rel_of(root: &Path, p: &Path) -> String {
    p.strip_prefix(root).unwrap().to_string_lossy().replace('\\', "/")
}

pub fn walk_readdir(root: &str) -> Vec<Ent> {
    let root = Path::new(root);
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(d) = stack.pop() {
        let rd = match std::fs::read_dir(&d) {
            Ok(r) => r,
            Err(e) => {
                eprintln!("skip {d:?}: {e}");
                continue;
            }
        };
        for e in rd.flatten() {
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_dir() {
                stack.push(e.path());
            } else if ft.is_file() {
                if let Ok(md) = e.metadata() {
                    out.push((rel_of(root, &e.path()), md.len(), mtime_ns(&md)));
                }
            }
        }
    }
    out
}

pub fn walk_jwalk(root: &str, threads: usize) -> Vec<Ent> {
    let rootp = Path::new(root);
    let mut out = Vec::new();
    for e in jwalk::WalkDir::new(root).parallelism(jwalk::Parallelism::RayonNewPool(threads)).skip_hidden(false).into_iter().flatten() {
        if e.file_type().is_file() {
            if let Ok(md) = e.metadata() {
                out.push((rel_of(rootp, &e.path()), md.len(), mtime_ns(&md)));
            }
        }
    }
    out
}

fn write_manifest(path: &str, v: &[Ent]) -> usize {
    let mut w = std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(path).unwrap());
    for (p, s, m) in v {
        writeln!(w, "{{\"p\":{},\"s\":{},\"m\":{}}}", serde_json::to_string(p).unwrap(), s, m).unwrap();
    }
    w.flush().unwrap();
    std::fs::metadata(path).unwrap().len() as usize
}

fn read_manifest(path: &str) -> Vec<Ent> {
    BufReader::new(std::fs::File::open(path).unwrap())
        .lines()
        .map(|l| {
            let v: serde_json::Value = serde_json::from_str(&l.unwrap()).unwrap();
            (v["p"].as_str().unwrap().to_string(), v["s"].as_u64().unwrap(), v["m"].as_i64().unwrap())
        })
        .collect()
}

/// Sorted-merge diff of two path-sorted lists: (added, removed, changed).
fn diff(old: &[Ent], new: &[Ent]) -> (usize, usize, usize) {
    let (mut i, mut j, mut add, mut rem, mut chg) = (0, 0, 0, 0, 0);
    while i < old.len() || j < new.len() {
        match (old.get(i), new.get(j)) {
            (Some(o), Some(n)) => match o.0.cmp(&n.0) {
                std::cmp::Ordering::Equal => {
                    if o.1 != n.1 || o.2 != n.2 {
                        chg += 1;
                    }
                    i += 1;
                    j += 1;
                }
                std::cmp::Ordering::Less => {
                    rem += 1;
                    i += 1;
                }
                std::cmp::Ordering::Greater => {
                    add += 1;
                    j += 1;
                }
            },
            (Some(_), None) => {
                rem += 1;
                i += 1;
            }
            (None, Some(_)) => {
                add += 1;
                j += 1;
            }
            _ => unreachable!(),
        }
    }
    (add, rem, chg)
}

fn sqlite_insert(db: &str, v: &[Ent]) -> (f64, u64) {
    let _ = std::fs::remove_file(db);
    let _ = std::fs::remove_file(format!("{db}-wal"));
    let t = Instant::now();
    let mut conn = rusqlite::Connection::open(db).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
         CREATE TABLE files(pack_id INTEGER NOT NULL, rel_path TEXT NOT NULL, size INTEGER NOT NULL, mtime_ns INTEGER NOT NULL,
                            blob BLOB, kind TEXT, unit_id INTEGER);
         CREATE UNIQUE INDEX files_path ON files(pack_id, rel_path);",
    )
    .unwrap();
    let mut packs: BTreeMap<String, i64> = BTreeMap::new();
    let tx = conn.transaction().unwrap();
    {
        let mut st = tx.prepare("INSERT INTO files(pack_id,rel_path,size,mtime_ns,blob,kind,unit_id) VALUES (?,?,?,?,NULL,?,NULL)").unwrap();
        for (p, s, m) in v {
            let (c, rest) = p.split_once('/').unwrap_or(("", p));
            let n = packs.len() as i64;
            let pid = *packs.entry(c.to_string()).or_insert(n);
            let ext = rest.rsplit_once('.').map(|x| x.1).unwrap_or("");
            st.execute(rusqlite::params![pid, rest, *s as i64, m, ext]).unwrap();
        }
    }
    tx.commit().unwrap();
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;").unwrap();
    (ms(t.elapsed()), std::fs::metadata(db).unwrap().len())
}

fn sorted(mut v: Vec<Ent>) -> Vec<Ent> {
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

pub fn scan(a: &Args) {
    let root = a.get("root", "tree");
    let data = a.get("data", "data");
    let out = a.get("out", "out");
    std::fs::create_dir_all(&out).unwrap();
    let mut res = serde_json::Map::new();
    let j = |x: f64| serde_json::json!((x * 10.0).round() / 10.0);

    let mut ents = Vec::new();
    let mut rd = Vec::new();
    for _ in 0..3 {
        let t = Instant::now();
        ents = walk_readdir(&root);
        rd.push(ms(t.elapsed()));
    }
    let n = ents.len();
    res.insert("files".into(), n.into());
    res.insert("bytes".into(), ents.iter().map(|e| e.1).sum::<u64>().into());
    res.insert("readdir_ms_runs".into(), rd.iter().map(|x| j(*x)).collect::<Vec<_>>().into());
    res.insert("readdir_files_per_s".into(), ((n as f64) / (rd.iter().cloned().fold(f64::MAX, f64::min) / 1000.0)).round().into());
    let mut jw = Vec::new();
    let mut jn = 0;
    for _ in 0..3 {
        let t = Instant::now();
        jn = walk_jwalk(&root, 2).len();
        jw.push(ms(t.elapsed()));
    }
    res.insert("jwalk2_files".into(), jn.into());
    res.insert("jwalk2_ms_runs".into(), jw.iter().map(|x| j(*x)).collect::<Vec<_>>().into());
    res.insert("jwalk2_files_per_s".into(), ((jn as f64) / (jw.iter().cloned().fold(f64::MAX, f64::min) / 1000.0)).round().into());

    let t = Instant::now();
    let ents = sorted(ents);
    res.insert("sort_ms".into(), j(ms(t.elapsed())));
    let mpath = format!("{data}/manifest.ndjson");
    let t = Instant::now();
    let mb = write_manifest(&mpath, &ents);
    res.insert("manifest_write_ms".into(), j(ms(t.elapsed())));
    res.insert("manifest_mb".into(), j(mb as f64 / 1e6));
    let (sq_ms, sq_b) = sqlite_insert(&format!("{data}/scan.db"), &ents);
    res.insert("sqlite_insert_ms".into(), j(sq_ms));
    res.insert("sqlite_insert_rows_per_s".into(), ((n as f64) / (sq_ms / 1000.0)).round().into());
    res.insert("sqlite_db_mb".into(), j(sq_b as f64 / 1e6));

    // rescan, no change: walk + load manifest + diff
    let mut rs = Vec::new();
    let mut d0 = (0, 0, 0);
    for _ in 0..3 {
        let t = Instant::now();
        let new = sorted(walk_readdir(&root));
        let old = read_manifest(&mpath);
        d0 = diff(&old, &new);
        rs.push(ms(t.elapsed()));
    }
    res.insert("rescan_nochange_ms_runs".into(), rs.iter().map(|x| j(*x)).collect::<Vec<_>>().into());
    res.insert("rescan_nochange_detected".into(), serde_json::json!({"added": d0.0, "removed": d0.1, "changed": d0.2}));

    // mutate 1% (2,500 of 250k): half size change, half mtime-only
    let k = n / 100;
    let mut rng = 0x1234_5678_9ABC_DEF1u64;
    let mut chosen = std::collections::BTreeSet::new();
    while chosen.len() < k {
        rng ^= rng >> 12;
        rng ^= rng << 25;
        rng ^= rng >> 27;
        chosen.insert((rng.wrapping_mul(0x2545F4914F6CDD1D) % n as u64) as usize);
    }
    for (c, &i) in chosen.iter().enumerate() {
        let p = Path::new(&root).join(&ents[i].0);
        let f = std::fs::OpenOptions::new().write(true).open(&p).unwrap();
        if c % 2 == 0 {
            f.set_len(ents[i].1 + 1).unwrap();
        } else {
            f.set_modified(SystemTime::now() + std::time::Duration::from_secs(100 + c as u64)).unwrap();
        }
    }
    let mut rs = Vec::new();
    let mut d1 = (0, 0, 0);
    for _ in 0..3 {
        let t = Instant::now();
        let new = sorted(walk_readdir(&root));
        let old = read_manifest(&mpath);
        d1 = diff(&old, &new);
        rs.push(ms(t.elapsed()));
    }
    res.insert("rescan_1pct_ms_runs".into(), rs.iter().map(|x| j(*x)).collect::<Vec<_>>().into());
    res.insert("rescan_1pct_expected".into(), k.into());
    res.insert("rescan_1pct_detected".into(), serde_json::json!({"added": d1.0, "removed": d1.1, "changed": d1.2}));
    let s = serde_json::to_string_pretty(&res).unwrap();
    std::fs::write(format!("{out}/scan.json"), &s).unwrap();
    println!("{s}");
}

fn fill(buf: &mut [u8]) {
    let mut x = 0x9E3779B97F4A7C15u64;
    for c in buf.chunks_mut(8) {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        let v = x.wrapping_mul(0x2545F4914F6CDD1D).to_le_bytes();
        c.copy_from_slice(&v[..c.len()]);
    }
}

pub fn hash(a: &Args) {
    let data = a.get("data", "data");
    let out = a.get("out", "out");
    let recs = load_recs(&format!("{data}/files.tsv"));
    let sizes: Vec<usize> = recs.iter().map(|r| r.size as usize).collect();
    let total: u64 = sizes.iter().map(|s| *s as u64).sum();
    let max = *sizes.iter().max().unwrap();
    let mut buf = vec![0u8; max];
    fill(&mut buf);
    let mut res = serde_json::Map::new();
    res.insert("files".into(), sizes.len().into());
    res.insert("bytes".into(), total.into());
    for threads in [1usize, 2] {
        let mut best = f64::MAX;
        let mut runs = Vec::new();
        let mut acc_out = 0u8;
        for _ in 0..3 {
            let next = AtomicUsize::new(0);
            let t = Instant::now();
            let acc: u8 = std::thread::scope(|s| {
                let hs: Vec<_> = (0..threads)
                    .map(|_| {
                        s.spawn(|| {
                            let mut acc = 0u8;
                            loop {
                                let i = next.fetch_add(1, Ordering::Relaxed);
                                if i >= sizes.len() {
                                    break;
                                }
                                acc ^= blake3::hash(&buf[..sizes[i]]).as_bytes()[0];
                            }
                            acc
                        })
                    })
                    .collect();
                hs.into_iter().map(|h| h.join().unwrap()).fold(0, |a, b| a ^ b)
            });
            acc_out ^= acc;
            let e = t.elapsed().as_secs_f64();
            runs.push((e * 100.0).round() / 100.0);
            best = best.min(e);
        }
        let _ = acc_out;
        res.insert(format!("t{threads}_s_runs"), runs.into());
        res.insert(format!("t{threads}_gb_per_s"), serde_json::json!(((total as f64) / best / 1e9 * 100.0).round() / 100.0));
        res.insert(format!("t{threads}_best_s"), serde_json::json!((best * 100.0).round() / 100.0));
    }
    res.insert("note".into(), "in-RAM BLAKE3 of a reused random buffer of each record's real size; small files are cache-warm; no disk, no open, no Defender".into());
    let s = serde_json::to_string_pretty(&res).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(format!("{out}/hash.json"), &s).unwrap();
    println!("{s}");
}

/// Cross-platform, read-only: `walk <root> [--hash] [--jwalk] [--threads N]`.
pub fn walk(a: &Args) {
    let root = a.1.first().cloned().unwrap_or_else(|| ".".into());
    let t = Instant::now();
    let ents = if a.has("jwalk") { walk_jwalk(&root, a.num("threads", 2)) } else { walk_readdir(&root) };
    let walk_s = t.elapsed().as_secs_f64();
    let bytes: u64 = ents.iter().map(|e| e.1).sum();
    let mut hash_s = None;
    if a.has("hash") {
        let t = Instant::now();
        let next = AtomicUsize::new(0);
        let threads = a.num("threads", 2);
        let rootp = Path::new(&root);
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    if i >= ents.len() {
                        break;
                    }
                    if let Ok(b) = std::fs::read(rootp.join(&ents[i].0)) {
                        let _ = blake3::hash(&b);
                    }
                });
            }
        });
        hash_s = Some(t.elapsed().as_secs_f64());
    }
    println!(
        "{}",
        serde_json::json!({"root_files": ents.len(), "bytes": bytes, "walk_s": walk_s, "files_per_s": ents.len() as f64 / walk_s,
                           "hash_s": hash_s, "hash_gb_per_s": hash_s.map(|h| bytes as f64 / h / 1e9)})
    );
}
