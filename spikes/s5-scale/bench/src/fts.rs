//! Engine B: SQLite content table + FTS5 as a candidate prefilter, Iconarium's scorer on candidates.
//! B1 = unicode61 word index over a pre-split `words` column (prefix 2,3); B2 = trigram index.
//! Rowid = path order (rank), so ties break by rowid exactly as engine A breaks them by rank.
use std::collections::HashMap;

use rusqlite::{params_from_iter, Connection, OpenFlags};

use crate::catalog::*;
use crate::query::{parse, ParsedQuery, Term, TermKind};
use crate::ranking::CompiledQuery;
use crate::util::{split_words, Rec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Variant {
    B1,
    B2,
}

pub struct BuildTimes {
    pub rows_ms: f64,
    pub index_ms: f64,
    pub fts_ms: f64,
}

pub fn build_base(db: &str, recs: &[Rec]) -> rusqlite::Result<f64> {
    let t = std::time::Instant::now();
    let _ = std::fs::remove_file(db);
    let mut conn = Connection::open(db)?;
    conn.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;
         CREATE TABLE meta(generation INTEGER NOT NULL, schema_version INTEGER NOT NULL);
         INSERT INTO meta VALUES (1, 1);
         CREATE TABLE dict(kind TEXT NOT NULL, id INTEGER NOT NULL, val TEXT NOT NULL, PRIMARY KEY(kind,id));
         CREATE TABLE files(id INTEGER PRIMARY KEY, path TEXT NOT NULL, pack_id INTEGER NOT NULL, cat_id INTEGER NOT NULL,
                            kind_id INTEGER NOT NULL, tags TEXT NOT NULL, size INTEGER NOT NULL, mtime_ns INTEGER NOT NULL DEFAULT 0);",
    )?;
    let mut d = Dict::default();
    let tx = conn.transaction()?;
    {
        let mut st = tx.prepare("INSERT INTO files(id,path,pack_id,cat_id,kind_id,tags,size) VALUES (?,?,?,?,?,?,?)")?;
        for (i, r) in recs.iter().enumerate() {
            let (p, c, k) = (d.packs.intern(&r.pack), d.cats.intern(&r.category), d.kinds.intern(&r.kind));
            st.execute(rusqlite::params![(i + 1) as i64, r.path, p, c, k, r.tags, r.size as i64])?;
        }
        let mut sd = tx.prepare("INSERT INTO dict VALUES (?,?,?)")?;
        for (k, int) in [("pack", &d.packs), ("cat", &d.cats), ("kind", &d.kinds)] {
            for (i, v) in int.vals.iter().enumerate() {
                sd.execute(rusqlite::params![k, i as i64, v])?;
            }
        }
    }
    tx.commit()?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;")?;
    Ok(crate::util::ms(t.elapsed()))
}

pub fn build_fts(base: &str, out: &str, v: Variant, recs: &[Rec]) -> rusqlite::Result<BuildTimes> {
    let _ = std::fs::remove_file(out);
    std::fs::copy(base, out).unwrap();
    let mut conn = Connection::open(out)?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    let t = std::time::Instant::now();
    conn.execute_batch(
        "CREATE INDEX idx_pack ON files(pack_id); CREATE INDEX idx_cat ON files(cat_id); CREATE INDEX idx_kind ON files(kind_id);",
    )?;
    let index_ms = crate::util::ms(t.elapsed());
    let t = std::time::Instant::now();
    match v {
        Variant::B1 => conn.execute_batch(
            "CREATE VIRTUAL TABLE fts USING fts5(words, content='', columnsize=0, tokenize='unicode61 remove_diacritics 2', prefix='2 3');",
        )?,
        Variant::B2 => conn.execute_batch("CREATE VIRTUAL TABLE fts USING fts5(path, extra, content='', columnsize=0, tokenize='trigram');")?,
    }
    let tx = conn.transaction()?;
    {
        match v {
            Variant::B1 => {
                let mut st = tx.prepare("INSERT INTO fts(rowid, words) VALUES (?,?)")?;
                for (i, r) in recs.iter().enumerate() {
                    let all = format!("{} {} {} {}", r.path, r.pack, r.category, r.tags);
                    st.execute(rusqlite::params![(i + 1) as i64, split_words(&all).join(" ")])?;
                }
            }
            Variant::B2 => {
                let mut st = tx.prepare("INSERT INTO fts(rowid, path, extra) VALUES (?,?,?)")?;
                for (i, r) in recs.iter().enumerate() {
                    st.execute(rusqlite::params![(i + 1) as i64, r.path, format!("{} {} {}", r.pack, r.category, r.tags)])?;
                }
            }
        }
    }
    tx.commit()?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA journal_mode=DELETE;")?;
    let fts_ms = crate::util::ms(t.elapsed());
    Ok(BuildTimes { rows_ms: 0.0, index_ms, fts_ms })
}

pub struct EngineB {
    pub conn: Connection,
    pub v: Variant,
    pub dict: Dict,
}

impl EngineB {
    pub fn open(db: &str, v: Variant) -> rusqlite::Result<EngineB> {
        let conn = Connection::open_with_flags(db, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let dict = load_dict(&conn)?;
        Ok(EngineB { conn, v, dict })
    }
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn longest_literal(pat: &str) -> String {
    crate::ranking::glob_literal(pat)
}

fn term_expr(v: Variant, t: &Term) -> Option<String> {
    match (v, &t.kind) {
        (Variant::B1, TermKind::Plain) => {
            let toks = split_words(&t.text);
            if toks.is_empty() || (toks.len() == 1 && toks[0].chars().count() < 2) {
                return None;
            }
            if t.negated && !(toks.len() == 1 && toks[0] == t.text) {
                return None; // only exclude by single exact-token terms (token-prefix is then a subset of substring)
            }
            Some(format!("{} *", quote(&toks.join(" "))))
        }
        (Variant::B2, TermKind::Plain) => (t.text.chars().count() >= 3).then(|| quote(&t.text)),
        (Variant::B2, _) if !t.negated => {
            let lit = longest_literal(&t.text);
            (lit.chars().count() >= 3).then(|| quote(&lit))
        }
        _ => None,
    }
}

/// FTS5 MATCH expression, or `None` = no usable index term, full scan.
pub fn fts_expr(v: Variant, terms: &[Term]) -> Option<String> {
    let mut inc = Vec::new();
    let mut exc = Vec::new();
    for t in terms {
        if let Some(e) = term_expr(v, t) {
            if t.negated {
                exc.push(e)
            } else {
                inc.push(e)
            }
        }
    }
    if inc.is_empty() {
        return None;
    }
    let mut s = if exc.is_empty() { inc.join(" AND ") } else { format!("({})", inc.join(" AND ")) };
    for e in exc {
        s.push_str(" NOT ");
        s.push_str(&e);
    }
    Some(s)
}

impl Engine for EngineB {
    fn generation(&self) -> i64 {
        self.conn.query_row("SELECT generation FROM meta", [], |r| r.get(0)).unwrap_or(-1)
    }
    fn path_of(&self, id: u32) -> String {
        self.conn.query_row("SELECT path FROM files WHERE id=?", [id], |r| r.get(0)).unwrap_or_default()
    }
    fn search(&self, q: &str, f: &Filters, limit: usize, cursor: Option<&str>) -> Result<Page, SErr> {
        let gen = self.generation();
        let off = parse_cursor(cursor, gen)?;
        let parsed = parse(q);
        let compiled = CompiledQuery::compile(&parsed)?;
        let Some(r) = resolve(&self.dict, f) else {
            return Ok(Page { total: 0, hits: vec![], next_cursor: None });
        };
        let oe = |e: rusqlite::Error| SErr::Other(e.to_string());
        let mut conds = String::new();
        let mut args: Vec<i64> = Vec::new();
        for (col, val) in [("pack_id", r.pack), ("cat_id", r.cat), ("kind_id", r.kind)] {
            if let Some(v) = val {
                conds.push_str(&format!(" AND f.{col} = ?"));
                args.push(v as i64);
            }
        }
        // Empty query: facets only, path order, straight SQL.
        let Some(cq) = compiled else {
            let total: i64 = self
                .conn
                .prepare_cached(&format!("SELECT count(*) FROM files f WHERE 1=1{conds}"))
                .map_err(oe)?
                .query_row(params_from_iter(args.iter()), |r| r.get(0))
                .map_err(oe)?;
            let mut a2 = args.clone();
            a2.push(limit.min(i64::MAX as usize) as i64);
            a2.push(off as i64);
            let mut st = self.conn.prepare_cached(&format!("SELECT f.id FROM files f WHERE 1=1{conds} ORDER BY f.id LIMIT ? OFFSET ?")).map_err(oe)?;
            let hits: Vec<(u32, i64)> = st
                .query_map(params_from_iter(a2.iter()), |r| Ok((r.get::<_, u32>(0)?, 0i64)))
                .map_err(oe)?
                .collect::<Result<_, _>>()
                .map_err(oe)?;
            let nc = next_cursor(gen, off, hits.len(), total as usize);
            return Ok(Page { total: total as usize, hits, next_cursor: nc });
        };
        let expr = match &parsed {
            ParsedQuery::Terms(t) => fts_expr(self.v, t),
            _ => None,
        };
        let cols = "f.id, f.path, f.pack_id, f.cat_id, f.kind_id, f.tags, f.size";
        let mut hits: Vec<(i64, u32)> = Vec::new();
        let mut score_rows = |st: &mut rusqlite::Statement, params: Vec<rusqlite::types::Value>| -> Result<(), SErr> {
            let mut rows = st.query(params_from_iter(params.iter())).map_err(oe)?;
            while let Some(row) = rows.next().map_err(oe)? {
                let id: u32 = row.get(0).map_err(oe)?;
                let path = row.get_ref(1).map_err(oe)?.as_str().map_err(|e| SErr::Other(e.to_string()))?;
                let (pk, ct, kd): (u16, u16, u16) = (row.get(2).map_err(oe)?, row.get(3).map_err(oe)?, row.get(4).map_err(oe)?);
                let tags = row.get_ref(5).map_err(oe)?.as_str().map_err(|e| SErr::Other(e.to_string()))?;
                let e = Entry::build(id, path, &self.dict.packs.vals[pk as usize], &self.dict.cats.vals[ct as usize], tags, pk, ct, kd, 0);
                if let Some(s) = cq.score(&e.fields(), e.penalty as i64) {
                    hits.push((s, id));
                }
            }
            Ok(())
        };
        let mut params: Vec<rusqlite::types::Value> = Vec::new();
        let sql = if let Some(x) = &expr {
            params.push(rusqlite::types::Value::Text(x.clone()));
            format!("SELECT {cols} FROM fts JOIN files f ON f.id = fts.rowid WHERE fts MATCH ?{conds}")
        } else {
            format!("SELECT {cols} FROM files f WHERE 1=1{conds}")
        };
        params.extend(args.iter().map(|a| rusqlite::types::Value::Integer(*a)));
        let mut st = self.conn.prepare_cached(&sql).map_err(oe)?;
        score_rows(&mut st, params).map_err(|e| match e {
            SErr::Other(m) if m.contains("fts5") => SErr::Other(format!("{m} [expr: {}]", expr.clone().unwrap_or_default())),
            e => e,
        })?;
        let (total, win) = window(hits, off, limit);
        let out: Vec<(u32, i64)> = win.into_iter().map(|(s, id)| (id, s)).collect();
        let nc = next_cursor(gen, off, out.len(), total);
        Ok(Page { total, hits: out, next_cursor: nc })
    }
}

#[allow(dead_code)]
pub fn plan_kind(v: Variant, q: &str) -> &'static str {
    match parse(q) {
        ParsedQuery::Empty => "facet-sql",
        ParsedQuery::Regex(_) => "full-scan",
        ParsedQuery::Terms(t) => {
            if fts_expr(v, &t).is_some() {
                "fts"
            } else {
                "full-scan"
            }
        }
    }
}

#[allow(dead_code)]
pub fn bump_generation(db: &str) -> rusqlite::Result<usize> {
    let conn = Connection::open(db)?;
    let n = conn.execute("UPDATE files SET size = size + 1 WHERE id % 100 = 0", [])?;
    conn.execute("UPDATE meta SET generation = generation + 1", [])?;
    Ok(n)
}

#[allow(dead_code)]
pub type _Unused = HashMap<u8, u8>;
