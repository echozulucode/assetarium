//! Engine A: in-memory catalog, a scan-and-sort adaptation of Iconarium 0f051f3
//! `svg-core/src/search/catalog.rs` (Eric's own code). Also hosts the pieces shared with
//! engine B: `Entry` (per-asset lowercase field string + penalty), filters, paging, cursor.
//!
//! Adaptation: `AssetRecord`/`SearchText` become a flat record (path, interned pack/category/kind,
//! tags). Fields: path, stem_norm, pack(title slot), tags(text slot), category(desc slot).
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::query::{normalize_text, parse};
use crate::ranking::{separator_normalize, CompiledQuery, CoreError, Fields};

const F_PATH: usize = 0;
const F_STEM_NORM: usize = 1;
const F_TITLE: usize = 2; // pack
const F_TEXT: usize = 3; // tags
const F_DESC: usize = 4; // category
const F_IDS: usize = 5; // unused
const NFIELDS: usize = 6;

#[derive(Default, Debug)]
pub struct Interner {
    pub vals: Vec<String>,
    map: HashMap<String, u16>,
}
impl Interner {
    pub fn intern(&mut self, s: &str) -> u16 {
        if let Some(&i) = self.map.get(s) {
            return i;
        }
        let i = self.vals.len() as u16;
        self.vals.push(s.to_string());
        self.map.insert(s.to_string(), i);
        i
    }
    pub fn get(&self, s: &str) -> Option<u16> {
        self.map.get(s).copied()
    }
}

#[derive(Default, Debug)]
pub struct Dict {
    pub packs: Interner,
    pub cats: Interner,
    pub kinds: Interner,
}

#[derive(Default, Clone, Debug)]
pub struct Filters {
    pub pack: Option<String>,
    pub category: Option<String>,
    pub kind: Option<String>,
}
impl Filters {
    pub fn parse(s: &str) -> Filters {
        let mut f = Filters::default();
        for kv in s.split(',').filter(|x| !x.is_empty()) {
            if let Some((k, v)) = kv.split_once('=') {
                match k {
                    "pack" => f.pack = Some(v.to_string()),
                    "category" => f.category = Some(v.to_string()),
                    "kind" => f.kind = Some(v.to_string()),
                    _ => {}
                }
            }
        }
        f
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Resolved {
    pub pack: Option<u16>,
    pub cat: Option<u16>,
    pub kind: Option<u16>,
}
impl Resolved {
    #[inline]
    pub fn matches(&self, e: &Entry) -> bool {
        self.pack.is_none_or(|p| p == e.pack)
            && self.cat.is_none_or(|c| c == e.cat)
            && self.kind.is_none_or(|k| k == e.kind)
    }
}
/// `None` = a filter value that does not exist, so nothing can match.
pub fn resolve(d: &Dict, f: &Filters) -> Option<Resolved> {
    let mut r = Resolved::default();
    if let Some(v) = &f.pack {
        r.pack = Some(d.packs.get(v)?);
    }
    if let Some(v) = &f.category {
        r.cat = Some(d.cats.get(v)?);
    }
    if let Some(v) = &f.kind {
        r.kind = Some(d.kinds.get(v)?);
    }
    Some(r)
}

#[derive(Debug)]
pub struct Entry {
    pub id: u32,
    pub path: Box<str>,
    pub size: u64,
    pub pack: u16,
    pub cat: u16,
    pub kind: u16,
    lc: Box<str>,
    ranges: [(u32, u32); NFIELDS],
    name_start: u32,
    pub penalty: u16,
}

impl Entry {
    #[allow(clippy::too_many_arguments)]
    pub fn build(id: u32, path: &str, pack_s: &str, cat_s: &str, tags_s: &str, pack: u16, cat: u16, kind: u16, size: u64) -> Self {
        let mut path_lc = path.to_lowercase();
        if path_lc.contains('\n') {
            path_lc = path_lc.replace('\n', " ");
        }
        let name_start = path_lc.rfind('/').map(|i| i + 1).unwrap_or(0);
        let name = &path_lc[name_start..];
        let stem = match name.rfind('.') {
            Some(i) if i > 0 => &name[..i],
            _ => name,
        };
        let stem_norm = separator_normalize(stem);
        let (title, text, desc) = (normalize_text(pack_s), normalize_text(tags_s), normalize_text(cat_s));
        let mut lc = String::with_capacity(path_lc.len() + stem_norm.len() + title.len() + text.len() + desc.len() + 8);
        let mut ranges = [(0u32, 0u32); NFIELDS];
        let mut push = |lc: &mut String, slot: usize, s: &str| {
            if slot > 0 {
                lc.push('\n');
            }
            let start = lc.len() as u32;
            lc.push_str(s);
            ranges[slot] = (start, lc.len() as u32);
        };
        push(&mut lc, F_PATH, &path_lc);
        push(&mut lc, F_STEM_NORM, &stem_norm);
        push(&mut lc, F_TITLE, &title);
        push(&mut lc, F_TEXT, &text);
        push(&mut lc, F_DESC, &desc);
        push(&mut lc, F_IDS, "");
        let depth = path.matches('/').count() as i64;
        let len = path.chars().count() as i64;
        let penalty = (depth * 3 + len.min(200) / 8).min(99) as u16;
        Entry {
            id,
            path: path.into(),
            size,
            pack,
            cat,
            kind,
            lc: lc.into_boxed_str(),
            ranges,
            name_start: name_start as u32,
            penalty,
        }
    }
    #[inline]
    fn slot(&self, i: usize) -> &str {
        let (s, e) = self.ranges[i];
        &self.lc[s as usize..e as usize]
    }
    #[inline]
    pub fn fields(&self) -> Fields<'_> {
        let path = self.slot(F_PATH);
        Fields {
            all: &self.lc,
            name: &path[self.name_start as usize..],
            stem_norm: self.slot(F_STEM_NORM),
            path,
            title: self.slot(F_TITLE),
            text: self.slot(F_TEXT),
            desc: self.slot(F_DESC),
            ids: self.slot(F_IDS),
        }
    }
}

pub struct Page {
    pub total: usize,
    pub hits: Vec<(u32, i64)>,
    pub next_cursor: Option<String>,
}

#[derive(Debug)]
pub enum SErr {
    StaleCursor,
    Query(String),
    Other(String),
}
impl From<CoreError> for SErr {
    fn from(e: CoreError) -> Self {
        match e {
            CoreError::Query(s) => SErr::Query(s),
        }
    }
}

pub trait Engine {
    fn search(&self, q: &str, f: &Filters, limit: usize, cursor: Option<&str>) -> Result<Page, SErr>;
    fn generation(&self) -> i64;
    fn path_of(&self, id: u32) -> String;
}

pub fn parse_cursor(cursor: Option<&str>, gen: i64) -> Result<usize, SErr> {
    let Some(c) = cursor else { return Ok(0) };
    let c = c.strip_prefix('g').ok_or(SErr::StaleCursor)?;
    let (g, off) = c.split_once(':').ok_or(SErr::StaleCursor)?;
    if g.parse::<i64>().ok() != Some(gen) {
        return Err(SErr::StaleCursor);
    }
    off.parse().map_err(|_| SErr::StaleCursor)
}

/// `hits` = (score, rank); order: score desc, rank asc. Returns total and the requested window.
pub fn window(mut hits: Vec<(i64, u32)>, off: usize, limit: usize) -> (usize, Vec<(i64, u32)>) {
    let total = hits.len();
    let cmp = |a: &(i64, u32), b: &(i64, u32)| b.0.cmp(&a.0).then(a.1.cmp(&b.1));
    let k = off.saturating_add(limit);
    if k < hits.len() {
        hits.select_nth_unstable_by(k, cmp);
        hits.truncate(k);
    }
    hits.sort_unstable_by(cmp);
    let w: Vec<_> = hits.into_iter().skip(off).take(limit).collect();
    (total, w)
}

pub fn next_cursor(gen: i64, off: usize, got: usize, total: usize) -> Option<String> {
    (off + got < total).then(|| format!("g{}:{}", gen, off + got))
}

fn path_key_entry(e: &Entry) -> (Vec<u8>, &str, u32) {
    let key: Vec<u8> = e.slot(F_PATH).bytes().map(|c| if c == b'/' { 0 } else { c }).collect();
    (key, &e.path, e.id)
}

#[derive(Debug)]
struct PathOrder {
    sorted: Vec<u32>,
    rank: Vec<u32>,
}

#[derive(Default)]
pub struct CatalogA {
    pub entries: Vec<Entry>,
    pub dict: Dict,
    pub gen: i64,
    order: OnceLock<PathOrder>,
}

impl CatalogA {
    /// Load from the base SQLite DB (`files`, `dict`, `meta`). Returns itemised timings (ms):
    /// (sqlite_read, entry_build) are mixed in one loop; order is computed lazily by `order()`.
    pub fn load(db: &str) -> rusqlite::Result<CatalogA> {
        let conn = rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let gen: i64 = conn.query_row("SELECT generation FROM meta", [], |r| r.get(0))?;
        let dict = load_dict(&conn)?;
        let mut cat = CatalogA { gen, dict, ..Default::default() };
        let n: i64 = conn.query_row("SELECT count(*) FROM files", [], |r| r.get(0))?;
        cat.entries.reserve(n as usize);
        let mut st = conn.prepare("SELECT id, path, pack_id, cat_id, kind_id, tags, size FROM files ORDER BY id")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let id: u32 = r.get(0)?;
            let path = r.get_ref(1)?.as_str()?;
            let (pk, ct, kd): (u16, u16, u16) = (r.get(2)?, r.get(3)?, r.get(4)?);
            let tags = r.get_ref(5)?.as_str()?;
            let size: i64 = r.get(6)?;
            let e = Entry::build(id, path, &cat.dict.packs.vals[pk as usize], &cat.dict.cats.vals[ct as usize], tags, pk, ct, kd, size as u64);
            cat.entries.push(e);
        }
        Ok(cat)
    }
    fn order(&self) -> &PathOrder {
        self.order.get_or_init(|| {
            let mut sorted: Vec<u32> = (0..self.entries.len() as u32).collect();
            sorted.sort_by_cached_key(|&s| path_key_entry(&self.entries[s as usize]));
            let mut rank = vec![0u32; sorted.len()];
            for (pos, &slot) in sorted.iter().enumerate() {
                rank[slot as usize] = pos as u32;
            }
            PathOrder { sorted, rank }
        })
    }
    pub fn prepare(&self) {
        let _ = self.order();
    }
}

pub fn load_dict(conn: &rusqlite::Connection) -> rusqlite::Result<Dict> {
    let mut d = Dict::default();
    let mut st = conn.prepare("SELECT kind, id, val FROM dict ORDER BY kind, id")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let kind: String = r.get(0)?;
        let val: String = r.get(2)?;
        match kind.as_str() {
            "pack" => d.packs.intern(&val),
            "cat" => d.cats.intern(&val),
            _ => d.kinds.intern(&val),
        };
    }
    Ok(d)
}

impl Engine for CatalogA {
    fn generation(&self) -> i64 {
        self.gen
    }
    fn path_of(&self, id: u32) -> String {
        self.entries[id as usize - 1].path.to_string()
    }
    fn search(&self, q: &str, f: &Filters, limit: usize, cursor: Option<&str>) -> Result<Page, SErr> {
        let off = parse_cursor(cursor, self.gen)?;
        let compiled = CompiledQuery::compile(&parse(q))?;
        let order = self.order();
        let mut hits: Vec<(i64, u32)> = Vec::new();
        if let Some(r) = resolve(&self.dict, f) {
            for (slot, e) in self.entries.iter().enumerate() {
                if !r.matches(e) {
                    continue;
                }
                match &compiled {
                    Some(cq) => {
                        if let Some(s) = cq.score(&e.fields(), e.penalty as i64) {
                            hits.push((s, order.rank[slot]));
                        }
                    }
                    None => hits.push((0, order.rank[slot])),
                }
            }
        }
        let (total, win) = window(hits, off, limit);
        let out: Vec<(u32, i64)> = win.into_iter().map(|(s, rk)| (self.entries[order.sorted[rk as usize] as usize].id, s)).collect();
        let nc = next_cursor(self.gen, off, out.len(), total);
        Ok(Page { total, hits: out, next_cursor: nc })
    }
}

/// Engine "a2": engine A plus the glob literal prefilter (ranking.rs ASSETARIUM ADDITION).
pub struct APlus(pub CatalogA);
impl Engine for APlus {
    fn generation(&self) -> i64 {
        self.0.generation()
    }
    fn path_of(&self, id: u32) -> String {
        self.0.path_of(id)
    }
    fn search(&self, q: &str, f: &Filters, limit: usize, cursor: Option<&str>) -> Result<Page, SErr> {
        use std::sync::atomic::Ordering::Relaxed;
        crate::ranking::GLOB_PREFILTER.store(true, Relaxed);
        let r = self.0.search(q, f, limit, cursor);
        crate::ranking::GLOB_PREFILTER.store(false, Relaxed);
        r
    }
}
