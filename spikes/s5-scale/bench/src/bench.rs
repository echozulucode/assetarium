//! build / query / page / open / project subcommands.
use std::collections::{BTreeMap, HashSet};
use std::time::Instant;

use crate::catalog::*;
use crate::fts::*;
use crate::util::*;

pub struct Q {
    pub class: String,
    pub query: String,
    pub ff: Filters,
    pub uf: Filters,
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\\' && it.peek() == Some(&'u') {
            it.next();
            let hex: String = (0..4).filter_map(|_| it.next()).collect();
            if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                out.push(ch);
                continue;
            }
        }
        out.push(c);
    }
    out
}

pub fn load_queries(path: &str) -> Vec<Q> {
    let mut v = Vec::new();
    for line in std::fs::read_to_string(path).unwrap().lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let f: Vec<&str> = line.split('\t').collect();
        let ff = Filters::parse(f.get(2).unwrap_or(&""));
        let uf = match f.get(3) {
            Some(x) => Filters::parse(x),
            None => ff.clone(),
        };
        v.push(Q { class: f[0].to_string(), query: unescape(f.get(1).unwrap_or(&"")), ff, uf });
    }
    v
}

fn mb(p: &str) -> f64 {
    ((std::fs::metadata(p).map(|m| m.len()).unwrap_or(0) as f64 / 1e6) * 10.0).round() / 10.0
}
fn r1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}
fn r3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

pub fn build(a: &Args) {
    let data = a.get("data", "data");
    let out = a.get("out", "out");
    let level = a.get("level", "files");
    std::fs::create_dir_all(&out).unwrap();
    let recs = load_recs(&format!("{data}/{level}.tsv"));
    let base = format!("{data}/{level}.base.db");
    let mut res = serde_json::Map::new();
    res.insert("level".into(), level.clone().into());
    res.insert("rows".into(), recs.len().into());
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let ver: String = conn.query_row("select sqlite_version()", [], |r| r.get(0)).unwrap();
    res.insert("sqlite_version".into(), ver.into());
    let base_ms = build_base(&base, &recs).unwrap();
    res.insert("base_insert_ms".into(), r1(base_ms).into());
    res.insert("base_db_mb".into(), mb(&base).into());
    for (name, v) in [("b1", Variant::B1), ("b2", Variant::B2)] {
        let out_db = format!("{data}/{level}.{name}.db");
        let t = Instant::now();
        let bt = build_fts(&base, &out_db, v, &recs).unwrap();
        res.insert(format!("{name}_build_total_ms_incl_base_insert"), r1(base_ms + ms(t.elapsed())).into());
        res.insert(format!("{name}_index_ms"), r1(bt.index_ms).into());
        res.insert(format!("{name}_fts_ms"), r1(bt.fts_ms).into());
        res.insert(format!("{name}_db_mb"), mb(&out_db).into());
    }
    // engine A "build" = load catalog from SQLite + path order
    let t = Instant::now();
    let cat = CatalogA::load(&base).unwrap();
    let load = ms(t.elapsed());
    let t = Instant::now();
    cat.prepare();
    let ord = ms(t.elapsed());
    res.insert("a_load_ms".into(), r1(load).into());
    res.insert("a_order_ms".into(), r1(ord).into());
    res.insert("a_build_total_ms".into(), r1(load + ord).into());
    res.insert("a_db_mb".into(), mb(&base).into());
    let s = serde_json::to_string_pretty(&res).unwrap();
    std::fs::write(format!("{out}/build.{level}.json"), &s).unwrap();
    println!("{s}");
}

fn open_engine(name: &str, data: &str, level: &str) -> Box<dyn Engine> {
    match name {
        "a" => {
            let c = CatalogA::load(&format!("{data}/{level}.base.db")).unwrap();
            c.prepare();
            Box::new(c)
        }
        "a2" => {
            let c = CatalogA::load(&format!("{data}/{level}.base.db")).unwrap();
            c.prepare();
            Box::new(APlus(c))
        }
        "b1" => Box::new(EngineB::open(&format!("{data}/{level}.b1.db"), Variant::B1).unwrap()),
        "b2" => Box::new(EngineB::open(&format!("{data}/{level}.b2.db"), Variant::B2).unwrap()),
        _ => panic!("engine {name}"),
    }
}

fn pct(v: &[f64], p: f64) -> f64 {
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let i = ((s.len() as f64 - 1.0) * p).ceil() as usize; // conservative nearest-rank on 20 samples
    s[i.min(s.len() - 1)]
}

fn digest(ids: &[(u32, i64)]) -> String {
    let mut h = 0xcbf29ce484222325u64;
    for (id, s) in ids {
        for b in id.to_le_bytes().iter().chain(s.to_le_bytes().iter()) {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
    }
    format!("{h:016x}")
}

pub fn query(a: &Args) {
    let data = a.get("data", "data");
    let out = a.get("out", "out");
    let level = a.get("level", "files");
    let tag = a.get("tag", "run1");
    let qs = load_queries(&a.get("queries", "queries.txt"));
    let engines: Vec<String> = a.get("engines", "a,b1,b2").split(',').map(String::from).collect();
    let warm = a.num("warm", 3);
    let runs = a.num("runs", 20);
    let timed = !a.has("no-timing");
    let eng: Vec<(String, Box<dyn Engine>)> = engines.iter().map(|n| (n.clone(), open_engine(n, &data, &level))).collect();
    let mut rows: Vec<serde_json::Value> = Vec::new();
    let mut digests: BTreeMap<String, String> = BTreeMap::new();
    let mut parity: Vec<serde_json::Value> = Vec::new();
    // pooled samples per (class, engine)
    let mut pool: BTreeMap<(String, String), Vec<f64>> = BTreeMap::new();
    let mut worst: BTreeMap<(String, String), f64> = BTreeMap::new();
    let mut class_order: Vec<String> = Vec::new();
    for q in &qs {
        if !class_order.contains(&q.class) {
            class_order.push(q.class.clone());
        }
        let f = if level == "units" { &q.uf } else { &q.ff };
        let mut full: Vec<(String, Vec<u32>, usize)> = Vec::new();
        for (name, e) in &eng {
            let r0 = e.search(&q.query, f, 50, None);
            let (total, plan, dg) = match &r0 {
                Ok(p) => (p.total as i64, if name.starts_with('a') { "scan" } else { plan_for(name, &q.query) }, digest(&p.hits)),
                Err(er) => (-1, "error", format!("{er:?}")),
            };
            digests.insert(format!("{}|{}|{}|{:?}", name, q.class, q.query, f), format!("{total}:{dg}"));
            let (mut p50, mut p95, mut mx) = (f64::NAN, f64::NAN, f64::NAN);
            if timed && r0.is_ok() {
                for _ in 0..warm {
                    let _ = e.search(&q.query, f, 50, None);
                }
                let mut s = Vec::new();
                for _ in 0..runs {
                    let t = Instant::now();
                    let r = e.search(&q.query, f, 50, None).unwrap();
                    std::hint::black_box(&r);
                    s.push(ms(t.elapsed()));
                }
                p50 = pct(&s, 0.5);
                p95 = pct(&s, 0.95);
                mx = s.iter().cloned().fold(0.0, f64::max);
                pool.entry((q.class.clone(), name.clone())).or_default().extend(s);
                let w = worst.entry((q.class.clone(), name.clone())).or_insert(0.0);
                *w = w.max(p95);
            }
            rows.push(serde_json::json!({"class": q.class, "query": q.query, "filters": format!("{:?}", f), "engine": name, "plan": plan,
                "total": total, "p50_ms": r3(p50), "p95_ms": r3(p95), "max_ms": r3(mx), "digest": dg}));
            if let Ok(_) = r0 {
                let all = e.search(&q.query, f, usize::MAX, None).unwrap();
                full.push((name.clone(), all.hits.iter().map(|h| h.0).collect(), all.total));
            }
        }
        // parity vs A
        if let Some((_, aids, atot)) = full.iter().find(|x| x.0 == "a") {
            let aset: HashSet<u32> = aids.iter().copied().collect();
            let a_eng = &eng.iter().find(|x| x.0 == "a").unwrap().1;
            for (name, ids, tot) in full.iter().filter(|x| x.0 != "a") {
                let bset: HashSet<u32> = ids.iter().copied().collect();
                let only_a: Vec<u32> = aids.iter().filter(|i| !bset.contains(i)).copied().collect();
                let only_b: Vec<u32> = ids.iter().filter(|i| !aset.contains(i)).copied().collect();
                let k = 20.min(aids.len());
                let ov = if k == 0 { 1.0 } else { aids[..k].iter().filter(|i| ids[..k.min(ids.len())].contains(i)).count() as f64 / k as f64 };
                let ordered = aids[..k] == ids[..k.min(ids.len())];
                parity.push(serde_json::json!({"class": q.class, "query": q.query, "engine": name, "total_a": atot, "total_b": tot, "equal_total": atot == tot,
                    "only_in_a": only_a.len(), "only_in_b": only_b.len(), "top20_overlap": r3(ov), "top20_ordered_equal": ordered,
                    "sample_only_in_a": only_a.iter().take(3).map(|i| a_eng.path_of(*i)).collect::<Vec<_>>(),
                    "sample_only_in_b": only_b.iter().take(3).map(|i| a_eng.path_of(*i)).collect::<Vec<_>>()}));
            }
        }
    }
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(format!("{out}/digests.{level}.{tag}.json"), serde_json::to_string_pretty(&digests).unwrap()).unwrap();
    if timed {
        std::fs::write(format!("{out}/latency.{level}.json"), serde_json::to_string_pretty(&rows).unwrap()).unwrap();
        std::fs::write(format!("{out}/parity.{level}.json"), serde_json::to_string_pretty(&parity).unwrap()).unwrap();
        let mut csv = String::from("level,class,engine,n_queries,p50_ms,p95_ms,max_ms,worst_query_p95_ms\n");
        for c in &class_order {
            for (name, _) in &eng {
                if let Some(s) = pool.get(&(c.clone(), name.clone())) {
                    let nq = qs.iter().filter(|q| &q.class == c).count();
                    csv.push_str(&format!("{level},{c},{name},{nq},{:.3},{:.3},{:.3},{:.3}\n", pct(s, 0.5), pct(s, 0.95), s.iter().cloned().fold(0.0, f64::max), worst[&(c.clone(), name.clone())]));
                }
            }
        }
        std::fs::write(format!("{out}/latency-summary.{level}.csv"), &csv).unwrap();
        println!("{csv}");
    }
    println!("rss_peak_mb {:.1}", rss_peak_mb());
}

fn plan_for(name: &str, q: &str) -> &'static str {
    plan_kind(if name == "b1" { Variant::B1 } else { Variant::B2 }, q)
}

pub fn page(a: &Args) {
    let data = a.get("data", "data");
    let out = a.get("out", "out");
    let level = a.get("level", "files");
    let q = a.get("query", "tile");
    let mut res = Vec::new();
    for name in ["a", "b1", "b2"] {
        // work on copies so the real DBs keep generation 1
        let src = if name == "a" { format!("{data}/{level}.base.db") } else { format!("{data}/{level}.{name}.db") };
        let cp = format!("{src}.page");
        std::fs::copy(&src, &cp).unwrap();
        let open = |p: &str| -> Box<dyn Engine> {
            match name {
                "a" => {
                    let c = CatalogA::load(p).unwrap();
                    c.prepare();
                    Box::new(c)
                }
                "b1" => Box::new(EngineB::open(p, Variant::B1).unwrap()),
                _ => Box::new(EngineB::open(p, Variant::B2).unwrap()),
            }
        };
        let e = open(&cp);
        let f = Filters::default();
        let full: Vec<u32> = e.search(&q, &f, usize::MAX, None).unwrap().hits.iter().map(|h| h.0).collect();
        let mut cat: Vec<u32> = Vec::new();
        let mut cur: Option<String> = None;
        let mut pages = 0;
        let mut first_cursor: Option<String> = None;
        loop {
            let p = e.search(&q, &f, 50, cur.as_deref()).unwrap();
            pages += 1;
            cat.extend(p.hits.iter().map(|h| h.0));
            if first_cursor.is_none() {
                first_cursor = p.next_cursor.clone();
            }
            match p.next_cursor {
                Some(c) => cur = Some(c),
                None => break,
            }
        }
        let uniq: HashSet<u32> = cat.iter().copied().collect();
        // 1% update + generation bump, then use the old cursor
        let bumped = bump_generation(&cp).unwrap();
        let e2 = open(&cp); // A reloads; B just reads the new meta
        let stale_new = e2.search(&q, &f, 50, first_cursor.as_deref());
        let stale_same_conn = if name != "a" { Some(matches!(e.search(&q, &f, 50, first_cursor.as_deref()), Err(SErr::StaleCursor))) } else { None };
        let fresh = e2.search(&q, &f, 50, None).is_ok();
        res.push(serde_json::json!({"engine": name, "query": q, "total": full.len(), "pages": pages, "concat_len": cat.len(), "concat_equals_full": cat == full,
            "duplicates": cat.len() - uniq.len(), "rows_updated": bumped, "old_cursor_after_update_is_StaleCursor": matches!(stale_new, Err(SErr::StaleCursor)),
            "same_connection_stale": stale_same_conn, "fresh_first_page_ok_after_update": fresh}));
        let _ = std::fs::remove_file(&cp);
    }
    let s = serde_json::to_string_pretty(&res).unwrap();
    std::fs::write(format!("{out}/page.{level}.json"), &s).unwrap();
    println!("{s}");
}

pub fn open_cmd(a: &Args) {
    let t0 = Instant::now();
    let data = a.get("data", "data");
    let level = a.get("level", "files");
    let name = a.get("engine", "a");
    let q = a.get("query", "pump");
    let f = Filters::default();
    let (open_ms, order_ms, first_ms, total, hits);
    if name == "a" {
        let c = CatalogA::load(&format!("{data}/{level}.base.db")).unwrap();
        open_ms = ms(t0.elapsed());
        let t = Instant::now();
        c.prepare();
        order_ms = ms(t.elapsed());
        let t = Instant::now();
        let p = c.search(&q, &f, 50, None).unwrap();
        first_ms = ms(t.elapsed());
        total = p.total;
        hits = p.hits.len();
    } else {
        let v = if name == "b1" { Variant::B1 } else { Variant::B2 };
        let e = EngineB::open(&format!("{data}/{level}.{name}.db"), v).unwrap();
        open_ms = ms(t0.elapsed());
        order_ms = 0.0;
        let t = Instant::now();
        let p = e.search(&q, &f, 50, None).unwrap();
        first_ms = ms(t.elapsed());
        total = p.total;
        hits = p.hits.len();
    }
    println!(
        "{}",
        serde_json::json!({"engine": name, "level": level, "open_ms": r1(open_ms), "order_ms": r1(order_ms), "first_page_ms": r1(first_ms),
            "total_ms": r1(ms(t0.elapsed())), "rss_peak_mb": r1(rss_peak_mb()), "hits": hits, "total": total})
    );
}

/// Windows projection from measured Linux numbers; every assumption is printed.
pub fn project(a: &Args) {
    let out = a.get("out", "out");
    let rd = |f: &str| -> serde_json::Value { serde_json::from_str(&std::fs::read_to_string(format!("{out}/{f}")).unwrap()).unwrap() };
    let sc = rd("scan.json");
    let h = rd("hash.json");
    let n = sc["files"].as_f64().unwrap();
    let bytes = sc["bytes"].as_f64().unwrap();
    let minv = |k: &str| sc[k].as_array().unwrap().iter().map(|x| x.as_f64().unwrap()).fold(f64::MAX, f64::min) / 1000.0;
    let walk = minv("readdir_ms_runs");
    let manifest = sc["manifest_write_ms"].as_f64().unwrap() / 1000.0;
    let insert = sc["sqlite_insert_ms"].as_f64().unwrap() / 1000.0;
    let resc = minv("rescan_nochange_ms_runs");
    let h1 = h["t1_gb_per_s"].as_f64().unwrap() * 1e9;
    let h2 = h["t2_gb_per_s"].as_f64().unwrap() * 1e9;
    let eff = (h2 / (2.0 * h1)).min(1.0);
    let threads = 8.0;
    let hash_rate = h1 * threads * eff; // assumption: 2-thread efficiency holds to 8 threads
    let mut md = String::new();
    md.push_str("Inputs (measured in the Linux container unless marked ASSUMED):\n\n");
    md.push_str(&format!("- N = {n:.0} files, B = {:.3} GB\n- walk+stat (warm, Linux read_dir) = {walk:.2} s -- Windows NTFS walk NOT measured; used as the walk term\n", bytes / 1e9));
    md.push_str(&format!("- manifest write = {manifest:.2} s, SQLite insert = {insert:.2} s, no-change rescan (walk+manifest load+diff) = {resc:.2} s\n"));
    md.push_str(&format!("- BLAKE3 in RAM: {:.2} GB/s/thread (1T), 2T efficiency {:.2}; ASSUMED the same efficiency at 8 threads -> {:.2} GB/s total\n", h1 / 1e9, eff, hash_rate / 1e9));
    md.push_str("- ASSUMED: open_cost per file in {0.05, 0.3, 1.0} ms (0.3-1.0 = Defender-like), read_rate in {0.5, 2} GB/s, 8 threads, opens serial (WP formula) or spread over 8 threads (parallel column)\n\n");
    md.push_str("First scan: T = walk + N*open_cost + B/read_rate + B/hash_rate + manifest + insert\n\n");
    md.push_str("| open_cost ms | read_rate GB/s | T serial opens (s) | T opens/8 threads (s) |\n|---|---|---|---|\n");
    for oc in [0.05, 0.3, 1.0] {
        for rr in [0.5, 2.0] {
            let base = walk + bytes / (rr * 1e9) + bytes / hash_rate + manifest + insert;
            md.push_str(&format!("| {oc} | {rr} | {:.0} | {:.0} |\n", base + n * oc / 1000.0, base + n * oc / 1000.0 / threads));
        }
    }
    md.push_str("\nRescan with 1% changed: T = no-change rescan + 1% x (open + read + hash) + 1% insert\n\n| open_cost ms | read_rate GB/s | T serial (s) | T /8 threads (s) |\n|---|---|---|---|\n");
    for oc in [0.05, 0.3, 1.0] {
        for rr in [0.5, 2.0] {
            let ch = n * 0.01;
            let cb = bytes * 0.01;
            let var = cb / (rr * 1e9) + cb / hash_rate + insert * 0.01;
            md.push_str(&format!("| {oc} | {rr} | {:.1} | {:.1} |\n", resc + ch * oc / 1000.0 + var, resc + ch * oc / 1000.0 / threads + var));
        }
    }
    md.push_str("\nNo-change rescan (stat only, no opens): ");
    md.push_str(&format!("{resc:.1} s Linux-measured; Windows walk term is a lower bound.\n"));
    std::fs::write(format!("{out}/projection.md"), &md).unwrap();
    println!("{md}");
}
