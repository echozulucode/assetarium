//! Small shared helpers: TSV record loading, path ordering, word splitting, RSS, args.
use std::collections::HashMap;
use std::io::{BufRead, BufReader};

#[derive(Debug, Clone, Default)]
pub struct Rec {
    pub path: String,
    pub pack: String,
    pub category: String,
    pub kind: String,
    pub tags: String,
    pub size: u64,
}

pub fn load_recs(path: &str) -> Vec<Rec> {
    let f = std::fs::File::open(path).unwrap_or_else(|e| panic!("open {path}: {e}"));
    let mut out = Vec::new();
    for line in BufReader::with_capacity(1 << 20, f).lines() {
        let line = line.unwrap();
        let mut it = line.split('\t');
        let mut next = || it.next().unwrap_or("").to_string();
        let path = next();
        let pack = next();
        let category = next();
        let kind = next();
        let tags = next();
        let size = next().parse().unwrap_or(0);
        out.push(Rec { path, pack, category, kind, tags, size });
    }
    out
}

/// Path order key (Iconarium catalog.rs `path_key`): case-insensitive, '/' sorts first.
pub fn path_key(path: &str) -> (Vec<u8>, &str) {
    let lc = path.to_lowercase();
    let key = lc.bytes().map(|c| if c == b'/' { 0 } else { c }).collect();
    (key, path)
}

/// Split into lowercase word tokens on non-alphanumerics, camelCase and letter/digit boundaries.
pub fn split_words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut prev: Option<char> = None;
    for c in s.chars() {
        if !c.is_alphanumeric() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            prev = None;
            continue;
        }
        if let Some(p) = prev {
            let boundary = (p.is_lowercase() && c.is_uppercase())
                || (p.is_alphabetic() && c.is_numeric())
                || (p.is_numeric() && c.is_alphabetic());
            if boundary && !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        }
        cur.extend(c.to_lowercase());
        prev = Some(c);
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

pub fn rss_peak_mb() -> f64 {
    status_kb("VmHWM:") / 1024.0
}
pub fn rss_now_mb() -> f64 {
    status_kb("VmRSS:") / 1024.0
}
fn status_kb(key: &str) -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with(key))
                .and_then(|l| l.split_whitespace().nth(1).and_then(|v| v.parse::<f64>().ok()))
        })
        .unwrap_or(f64::NAN)
}

pub struct Args(pub HashMap<String, String>, pub Vec<String>);
impl Args {
    pub fn parse(v: &[String]) -> Args {
        let mut m = HashMap::new();
        let mut pos = Vec::new();
        let mut i = 0;
        while i < v.len() {
            if let Some(k) = v[i].strip_prefix("--") {
                if i + 1 < v.len() && !v[i + 1].starts_with("--") {
                    m.insert(k.to_string(), v[i + 1].clone());
                    i += 2;
                } else {
                    m.insert(k.to_string(), "true".into());
                    i += 1;
                }
            } else {
                pos.push(v[i].clone());
                i += 1;
            }
        }
        Args(m, pos)
    }
    pub fn get(&self, k: &str, d: &str) -> String {
        self.0.get(k).cloned().unwrap_or_else(|| d.to_string())
    }
    pub fn has(&self, k: &str) -> bool {
        self.0.contains_key(k)
    }
    pub fn num(&self, k: &str, d: usize) -> usize {
        self.0.get(k).and_then(|v| v.parse().ok()).unwrap_or(d)
    }
}

pub fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}
