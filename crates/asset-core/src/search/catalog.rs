//! In-memory catalog snapshot and search API. Owner: WP-17. Contract: implementation-plan §7.
//!
//! [`Catalog`] is an immutable snapshot loaded from `index.sqlite3` in one read transaction: an
//! asset level (one entry per asset) and a file level (one entry per file of the committed current
//! releases). Search is a scan-and-sort over precomputed lower-case field strings (Iconarium
//! `catalog.rs` as ported in S5, engine `a2`). A [`CatalogCell`] holds the current snapshot and
//! swaps it only forward (a higher generation, across epochs too).

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::{Arc, RwLock};

use rusqlite::Connection;
use unicode_normalization::UnicodeNormalization;

use crate::error::CoreError;
use crate::index::schema;
use crate::types::Status;

use super::query::{normalize_query, normalize_text, parse};
use super::ranking::{separator_normalize, CompiledQuery, Fields, MatchField, SNIPPET_MAX_CHARS};

/// Asset-level (default) or file-level results.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Level {
    #[default]
    Assets,
    Files,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StatusFilter {
    #[default]
    Active,
    Tombstoned,
    Any,
}

/// OR within one field, AND across fields.
#[derive(Clone, Debug, Default)]
pub struct Filters {
    pub packs: Vec<String>,
    pub subpacks: Vec<String>,
    pub kinds: Vec<String>,
    pub categories: Vec<String>,
    /// All must match.
    pub tags: Vec<String>,
    pub formats: Vec<String>,
    pub rigged: Option<bool>,
    pub animated: Option<bool>,
    /// RelPath prefix; matches any representation.
    pub folder: Option<String>,
    pub licenses: Vec<String>,
    pub tile_size: Option<u32>,
    pub facets: Vec<(String, String)>,
    pub status: StatusFilter,
    /// Hidden formats (contract v5 §19.25.6): an asset is excluded when every representation
    /// format ID is in this set. Callers pass the effective set (hidden minus `formats`).
    /// Fully hidden rows still count in the `format` facet group and in `hidden_excluded`.
    pub exclude_formats: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct SearchRequest {
    pub query: String,
    pub filters: Filters,
    pub level: Level,
    /// 1..=100, default 20.
    pub limit: usize,
    pub cursor: Option<String>,
}

impl Default for SearchRequest {
    fn default() -> Self {
        Self {
            query: String::new(),
            filters: Filters::default(),
            level: Level::Assets,
            limit: DEFAULT_LIMIT,
            cursor: None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SearchPage<H> {
    pub total: usize,
    pub hits: Vec<H>,
    pub next_cursor: Option<String>,
    /// Asset level: matching assets left out because every representation format is in
    /// `Filters::exclude_formats` (contract v5 §19.25.6); not counted in `total`.
    pub hidden_excluded: usize,
}

pub const DEFAULT_LIMIT: usize = 20;
pub const MAX_LIMIT: usize = 100;

// ---------------------------------------------------------------- hits

/// Which field matched and a short excerpt of it. No absolute paths, ever (§7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MatchInfo {
    pub field: MatchField,
    pub snippet: String,
}

/// Asset-level hit (§7 "Hits").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetHit {
    pub id: String,
    pub handle: String,
    pub name: String,
    pub kind: String,
    pub media: String,
    pub pack: String,
    /// Sub-pack slug.
    pub subpack: Option<String>,
    pub category: Option<String>,
    pub tags: Vec<String>,
    /// Representation formats, sorted.
    pub formats: Vec<String>,
    pub status: Status,
    /// `None` for a query with no positive term (path order listing).
    pub matched: Option<MatchInfo>,
}

/// File-level hit (§7 "Hits"): `path` is pack-relative.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub pack: String,
    pub path: String,
    pub hash: String,
    pub size: u64,
    pub media: String,
    /// Bit set: 1 representation, 2 companion, 4 standalone.
    pub roles: u8,
    /// Present only when the file is a representation or standalone file of that asset.
    pub asset_id: Option<String>,
    pub matched: Option<MatchInfo>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hit {
    Asset(AssetHit),
    File(FileHit),
}

// ---------------------------------------------------------------- stale cursors

/// Message of the `CoreError::Query` that means "the catalog changed since this cursor was
/// issued". The catalog crate maps it to `CatalogError::StaleCursor` with [`is_stale_cursor`].
pub const STALE_CURSOR: &str = "stale cursor: the catalog changed since this page was issued";

pub fn is_stale_cursor(e: &CoreError) -> bool {
    matches!(e, CoreError::Query(m) if m == STALE_CURSOR)
}

// ---------------------------------------------------------------- dictionaries

const NONE: u32 = u32::MAX;

#[derive(Default, Debug)]
struct Interner {
    vals: Vec<String>,
    map: HashMap<String, u32>,
}

impl Interner {
    fn intern(&mut self, s: &str) -> u32 {
        if let Some(&i) = self.map.get(s) {
            return i;
        }
        let i = self.vals.len() as u32;
        self.vals.push(s.to_owned());
        self.map.insert(s.to_owned(), i);
        i
    }
    fn get(&self, s: &str) -> Option<u32> {
        self.map.get(s).copied()
    }
    fn val(&self, i: u32) -> &str {
        &self.vals[i as usize]
    }
}

/// Kind hierarchy (`taxonomy.yaml` `kinds.*.parent`): a `kinds` filter on `image` also matches
/// `sprite`, `tile`, ... (§7).
#[derive(Clone, Debug, Default)]
pub struct KindTree {
    parent: BTreeMap<String, String>,
}

impl KindTree {
    /// The v1 taxonomy's hierarchy (§12.1).
    pub fn taxonomy_v1() -> Self {
        let mut parent = BTreeMap::new();
        for k in ["sprite", "tile", "sheet", "texture", "ui", "icon"] {
            parent.insert(k.to_owned(), "image".to_owned());
        }
        let mut t = Self { parent };
        t.add_builtins();
        t
    }

    /// The built-in Tier-0 kinds of the display formats (contract v5 §19.25.1): `vector` and
    /// `drawing` under `image`, unless the taxonomy places them itself.
    fn add_builtins(&mut self) {
        for (name, _, parent) in crate::formats::BUILTIN_KINDS {
            if let Some(p) = parent {
                self.parent
                    .entry(name.to_owned())
                    .or_insert_with(|| p.to_owned());
            }
        }
    }

    /// Read the `kinds` map of a `taxonomy.yaml`; `taxonomy_v1()` when it cannot be read.
    pub fn load(taxonomy_yaml: &Path) -> Self {
        let Ok(v) = crate::yamlio::load_yaml::<serde_json::Value>(taxonomy_yaml) else {
            return Self::taxonomy_v1();
        };
        let mut parent = BTreeMap::new();
        if let Some(kinds) = v.get("kinds").and_then(|k| k.as_object()) {
            for (k, d) in kinds {
                if let Some(p) = d.get("parent").and_then(|p| p.as_str()) {
                    parent.insert(k.to_lowercase(), p.to_lowercase());
                }
            }
        }
        let mut t = Self { parent };
        t.add_builtins();
        t
    }

    /// `kind` and every kind below it.
    pub fn self_and_descendants(&self, kind: &str) -> Vec<String> {
        let mut out = vec![kind.to_owned()];
        let mut i = 0;
        while i < out.len() {
            let cur = out[i].clone();
            for (k, p) in &self.parent {
                if *p == cur && !out.contains(k) {
                    out.push(k.clone());
                }
            }
            i += 1;
        }
        out
    }
}

// ---------------------------------------------------------------- entries

const S_PATH: usize = 0;
const S_NAME: usize = 1;
const S_STEM: usize = 2;
const S_TITLE: usize = 3;
const S_TEXT: usize = 4;
const S_DESC: usize = 5;
const S_IDS: usize = 6;
const S_EXTS: usize = 7;
const NSLOT: usize = 8;

/// Precomputed lower-case search text of one asset or file.
#[derive(Debug)]
struct Entry {
    lc: Box<str>,
    ranges: [(u32, u32); NSLOT],
    /// Offset of the file name inside the path slot (files level); `NONE` = own slot.
    name_in_path: u32,
    penalty: u16,
}

struct Parts<'a> {
    /// Lower-case path(s), one per line.
    path: &'a str,
    /// Lower-case name; `None`: the file name part of `path` (a single path).
    name: Option<&'a str>,
    stem_norm: &'a str,
    title: &'a str,
    text: &'a str,
    desc: &'a str,
    ids: &'a str,
    exts: &'a str,
    penalty: u16,
}

impl Entry {
    fn build(p: &Parts<'_>) -> Entry {
        let mut lc = String::with_capacity(
            p.path.len()
                + p.name.map_or(0, str::len)
                + p.stem_norm.len()
                + p.title.len()
                + p.text.len()
                + p.desc.len()
                + p.ids.len()
                + p.exts.len()
                + NSLOT,
        );
        let mut ranges = [(0u32, 0u32); NSLOT];
        let mut first = true;
        let mut push = |lc: &mut String, slot: usize, s: &str| {
            if !first {
                lc.push('\n');
            }
            first = false;
            let start = lc.len() as u32;
            lc.push_str(s);
            ranges[slot] = (start, lc.len() as u32);
        };
        push(&mut lc, S_PATH, p.path);
        let name_in_path = match p.name {
            Some(n) => {
                push(&mut lc, S_NAME, n);
                NONE
            }
            None => p.path.rfind('/').map_or(0, |i| i as u32 + 1),
        };
        push(&mut lc, S_STEM, p.stem_norm);
        push(&mut lc, S_TITLE, p.title);
        push(&mut lc, S_TEXT, p.text);
        push(&mut lc, S_DESC, p.desc);
        push(&mut lc, S_IDS, p.ids);
        push(&mut lc, S_EXTS, p.exts);
        Entry {
            lc: lc.into_boxed_str(),
            ranges,
            name_in_path,
            penalty: p.penalty,
        }
    }

    #[inline]
    fn slot(&self, i: usize) -> &str {
        let (s, e) = self.ranges[i];
        &self.lc[s as usize..e as usize]
    }

    #[inline]
    fn fields(&self) -> Fields<'_> {
        let path = self.slot(S_PATH);
        let name = if self.name_in_path == NONE {
            self.slot(S_NAME)
        } else {
            &path[self.name_in_path as usize..]
        };
        Fields {
            all: &self.lc,
            name,
            stem_norm: self.slot(S_STEM),
            path,
            title: self.slot(S_TITLE),
            text: self.slot(S_TEXT),
            desc: self.slot(S_DESC),
            ids: self.slot(S_IDS),
            exts: self.slot(S_EXTS),
        }
    }
}

/// NFC + `to_lowercase()`, the `RelPath::key()` form (ASCII fast path: no normalization needed).
fn key_of(s: &str) -> String {
    if s.is_ascii() {
        s.to_ascii_lowercase()
    } else {
        s.nfc().collect::<String>().to_lowercase()
    }
}

fn nfc(s: &str) -> Cow<'_, str> {
    if s.is_ascii() {
        Cow::Borrowed(s)
    } else {
        Cow::Owned(s.nfc().collect())
    }
}

fn path_penalty(path: &str) -> u16 {
    let depth = path.matches('/').count() as i64;
    let len = path.chars().count() as i64;
    (depth * 3 + len.min(200) / 8).min(99) as u16
}

/// Extension of a path as written (compared case-insensitively by the caller's lower-casing).
fn ext_of_lc(path: &str) -> Option<&str> {
    let n = path.rsplit('/').next().unwrap_or(path);
    match n.rfind('.') {
        Some(i) if i > 0 => Some(&n[i + 1..]),
        _ => None,
    }
}

fn stem_lc(path_lc: &str) -> &str {
    let n = path_lc.rsplit('/').next().unwrap_or(path_lc);
    match n.rfind('.') {
        Some(i) if i > 0 => &n[..i],
        _ => n,
    }
}

// ---------------------------------------------------------------- metadata

#[derive(Debug)]
struct PackMeta {
    slug: String,
    title: String,
    license: Option<String>,
}

#[derive(Debug)]
struct SubpackMeta {
    pack: u32,
    slug: String,
    alias: String,
}

#[derive(Debug)]
struct AssetMeta {
    id: Box<str>,
    handle: Box<str>,
    name: Box<str>,
    pack: u32,
    subpack: u32,
    media: u32,
    kind: u32,
    category: u32,
    active: bool,
    tags: Box<[u32]>,
    formats: Box<[u32]>,
    rigged: bool,
    animated: bool,
    facets: Box<[(u32, u32)]>,
    tile: u32,
    /// Original-case representation paths, one per line (snippets only).
    paths: Box<str>,
    /// (format ID, file index) of each representation, in format order (FE-7 M4: a card's
    /// thumbnail version without an index read).
    reps: Box<[(u32, u32)]>,
}

/// An asset's representations in a snapshot ([`Catalog::asset_reps`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetReps<'a> {
    pub id: &'a str,
    pub media: &'a str,
    pub active: bool,
    pub reps: Vec<RepFile<'a>>,
}

/// One representation file of [`AssetReps`]: the index's `files` row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RepFile<'a> {
    pub format: &'a str,
    /// Pack-relative path as stored.
    pub path: &'a str,
    pub size: u64,
    /// `b3:...` as stored.
    pub hash: &'a str,
}

#[derive(Debug)]
struct FileMeta {
    path: Box<str>,
    size: u64,
    hash: Box<str>,
    media: u32,
    roles: u8,
    pack: u32,
    subpack: u32,
    ext: u32,
    /// Representation format of this file for its owner, or `NONE`.
    format: u32,
    /// Owning asset (representation or standalone), or for a companion-only file the first asset
    /// that lists it; `NONE` when no asset knows the file.
    owner: u32,
    /// `files.asset_id` was set (`assetId` in the hit).
    owns: bool,
}

#[derive(Default, Debug)]
struct Dict {
    media: Interner,
    kinds: Interner,
    cats: Interner,
    tags: Interner,
    formats: Interner,
    exts: Interner,
    facet_names: Interner,
    facet_values: Interner,
}

/// An immutable snapshot of one index generation.
#[derive(Debug)]
pub struct Catalog {
    epoch: String,
    generation: i64,
    levels: Levels,
    packs: Vec<PackMeta>,
    subpacks: Vec<SubpackMeta>,
    dict: Dict,
    assets: Vec<AssetMeta>,
    asset_entries: Vec<Entry>,
    files: Vec<FileMeta>,
    file_entries: Vec<Entry>,
    kind_tree: KindTree,
}

/// The text slots an asset contributes to its own entry and to the entries of its files.
struct Slots {
    title: String,
    text: String,
    desc: String,
    ids: String,
}

impl Slots {
    fn of(b: &AssetBuild, dict: &Dict, title: String) -> Slots {
        let text = normalize_text(&nfc(&b.tags.join(" ")));
        let mut desc_src = dict.kinds.val(b.kind).to_owned();
        if b.category != NONE {
            desc_src.push(' ');
            desc_src.push_str(dict.cats.val(b.category));
        }
        for (_, v) in &b.facets {
            desc_src.push(' ');
            desc_src.push_str(v);
        }
        Slots {
            title,
            text,
            desc: normalize_text(&nfc(&desc_src)),
            // IDs and handles are lower-case ASCII by construction.
            ids: format!("{} {}", b.id, b.handle),
        }
    }
}

/// Raw side data of an asset while loading.
struct AssetBuild {
    id: String,
    pack: u32,
    subpack: u32,
    handle: String,
    name: String,
    media: u32,
    kind: u32,
    category: u32,
    active: bool,
    rig: bool,
    path_rank: i64,
    /// (format ID, index into the file list), in format order.
    reps: Vec<(u32, u32)>,
    tags: Vec<String>,
    facets: Vec<(String, String)>,
    tile: u32,
}

/// Which levels a snapshot holds. Loading one level is cheaper (a one-shot CLI search needs only
/// its own); the long-lived MCP reader loads both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Levels {
    pub assets: bool,
    pub files: bool,
}

impl Levels {
    pub const BOTH: Levels = Levels {
        assets: true,
        files: true,
    };
    pub fn only(l: Level) -> Levels {
        Levels {
            assets: l == Level::Assets,
            files: l == Level::Files,
        }
    }
}

fn conv(e: rusqlite::types::FromSqlError) -> CoreError {
    CoreError::other(e.to_string())
}

impl Catalog {
    /// Load both levels from an open index (any connection; read inside one transaction so the
    /// snapshot is consistent even while a sync commits).
    pub fn load(conn: &Connection) -> Result<Catalog, CoreError> {
        Self::load_levels(conn, KindTree::taxonomy_v1(), Levels::BOTH)
    }

    /// Open `db` read-only and load both levels.
    pub fn open(db: &Path) -> Result<Catalog, CoreError> {
        Self::open_levels(db, Levels::BOTH)
    }

    /// Open `db` read-only and load the given levels only.
    pub fn open_levels(db: &Path, levels: Levels) -> Result<Catalog, CoreError> {
        // Declared first, dropped last: the shared lock outlives the connection (rebuild renames
        // over `db` under the exclusive lock, which fails while a reader has the file open).
        let _read_lock = crate::index::build::lock_for_read(db)?;
        let conn = schema::open_reader(db)?;
        Self::load_levels(&conn, KindTree::taxonomy_v1(), levels)
    }

    pub fn load_with(conn: &Connection, kind_tree: KindTree) -> Result<Catalog, CoreError> {
        Self::load_levels(conn, kind_tree, Levels::BOTH)
    }

    pub fn levels(&self) -> Levels {
        self.levels
    }

    pub fn load_levels(
        conn: &Connection,
        kind_tree: KindTree,
        levels: Levels,
    ) -> Result<Catalog, CoreError> {
        let t0 = std::time::Instant::now();
        let tx = conn.unchecked_transaction()?;
        let meta = schema::read_meta(&tx)?
            .ok_or_else(|| CoreError::Invalid("index has no meta row".into()))?;
        let mut cat = Catalog {
            epoch: meta.epoch,
            generation: meta.generation,
            levels,
            packs: Vec::new(),
            subpacks: Vec::new(),
            dict: Dict::default(),
            assets: Vec::new(),
            asset_entries: Vec::new(),
            files: Vec::new(),
            file_entries: Vec::new(),
            kind_tree,
        };

        // Packs and sub-packs, ordered by slug (global path order is (pack slug, path)).
        let mut pack_ix: HashMap<i64, u32> = HashMap::new();
        {
            let mut st =
                tx.prepare("SELECT id, slug, title, license_id FROM packs ORDER BY slug")?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                pack_ix.insert(r.get(0)?, cat.packs.len() as u32);
                cat.packs.push(PackMeta {
                    slug: r.get(1)?,
                    title: r.get(2)?,
                    license: r.get::<_, Option<String>>(3)?.map(|l| l.to_lowercase()),
                });
            }
        }
        let mut sub_ix: HashMap<i64, u32> = HashMap::new();
        let mut sub_title: Vec<Option<String>> = Vec::new();
        {
            let mut st = tx.prepare(
                "SELECT s.id, s.pack_id, s.slug, s.alias, s.title FROM subpacks s JOIN packs p ON p.id = s.pack_id ORDER BY p.slug, s.slug",
            )?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let pid: i64 = r.get(1)?;
                sub_ix.insert(r.get(0)?, cat.subpacks.len() as u32);
                cat.subpacks.push(SubpackMeta {
                    pack: *pack_ix.get(&pid).unwrap_or(&NONE),
                    slug: r.get(2)?,
                    alias: r.get(3)?,
                });
                sub_title.push(r.get(4)?);
            }
        }

        // Files first: per pack in slug order, path order within a pack. The Vec index is the rank.
        // Owners are filled in once the assets are known.
        let mut file_ids: Vec<i64> = Vec::new();
        {
            let mut pack_order: Vec<(i64, u32)> = pack_ix.iter().map(|(k, v)| (*k, *v)).collect();
            pack_order.sort_by_key(|x| x.1);
            let mut st = tx.prepare(
                "SELECT id, rel_path, size, hash, media, ext, asset_id IS NOT NULL, roles, subpack_id
                 FROM files WHERE pack_id = ?1 ORDER BY rel_path",
            )?;
            for (pid, pix) in pack_order {
                let mut rows = st.query([pid])?;
                while let Some(r) = rows.next()? {
                    let ext = r.get_ref(5)?.as_str_or_null().map_err(conv)?;
                    let sid: Option<i64> = r.get(8)?;
                    file_ids.push(r.get(0)?);
                    cat.files.push(FileMeta {
                        path: Box::from(r.get_ref(1)?.as_str().map_err(conv)?),
                        size: u64::try_from(r.get::<_, i64>(2)?).unwrap_or(0),
                        hash: Box::from(r.get_ref(3)?.as_str().map_err(conv)?),
                        media: cat.dict.media.intern(r.get_ref(4)?.as_str().map_err(conv)?),
                        roles: u8::try_from(r.get::<_, i64>(7)?).unwrap_or(0),
                        pack: pix,
                        subpack: sid.and_then(|s| sub_ix.get(&s).copied()).unwrap_or(NONE),
                        ext: ext.map_or(NONE, |e| cat.dict.exts.intern(e)),
                        format: NONE,
                        owner: NONE,
                        owns: r.get::<_, i64>(6)? != 0,
                    });
                }
            }
        }
        // file row ID -> position in the list
        let mut by_row_id: Vec<(i64, u32)> = file_ids
            .iter()
            .enumerate()
            .map(|(i, id)| (*id, i as u32))
            .collect();
        by_row_id.sort_unstable();
        drop(file_ids);
        let file_of = |row_id: i64| -> Option<usize> {
            by_row_id
                .binary_search_by_key(&row_id, |x| x.0)
                .ok()
                .map(|i| by_row_id[i].1 as usize)
        };
        tracing::trace!(ms = t0.elapsed().as_millis() as u64, "files read");

        // Assets, by ID; side tables are merged or searched by ID.
        let mut builds: Vec<AssetBuild> = Vec::new();
        {
            let mut st = tx.prepare(
                "SELECT id, pack_id, subpack_id, handle, name, media, kind, category, status, rig, path_rank FROM assets ORDER BY id",
            )?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let pid: i64 = r.get(1)?;
                let sid: Option<i64> = r.get(2)?;
                let category = r.get_ref(7)?.as_str_or_null().map_err(conv)?;
                builds.push(AssetBuild {
                    id: r.get(0)?,
                    pack: *pack_ix.get(&pid).unwrap_or(&NONE),
                    subpack: sid.and_then(|s| sub_ix.get(&s).copied()).unwrap_or(NONE),
                    handle: r.get(3)?,
                    name: r.get(4)?,
                    media: cat.dict.media.intern(r.get_ref(5)?.as_str().map_err(conv)?),
                    kind: cat.dict.kinds.intern(r.get_ref(6)?.as_str().map_err(conv)?),
                    category: category.map_or(NONE, |c| cat.dict.cats.intern(c)),
                    active: r.get_ref(8)?.as_str().map_err(conv)? == "active",
                    rig: r
                        .get_ref(9)?
                        .as_str_or_null()
                        .map_err(conv)?
                        .is_some_and(|s| !s.is_empty()),
                    path_rank: r.get(10)?,
                    reps: Vec::new(),
                    tags: Vec::new(),
                    facets: Vec::new(),
                    tile: NONE,
                });
            }
        }
        tracing::trace!(ms = t0.elapsed().as_millis() as u64, "assets read");
        let find = |builds: &[AssetBuild], id: &str| -> Option<usize> {
            builds.binary_search_by(|b| b.id.as_str().cmp(id)).ok()
        };
        // Representations: sorted by (asset_id, format), merged against `builds` (sorted by ID).
        // `files.asset_id` is the first asset (by ID) that lists the file as a representation, so
        // the first row per file names its owner.
        let mut owner_build: Vec<u32> = vec![NONE; cat.files.len()];
        {
            let mut st = tx.prepare(
                "SELECT asset_id, format, file_id FROM representations ORDER BY asset_id, format",
            )?;
            let mut rows = st.query([])?;
            let mut bi = 0usize;
            while let Some(r) = rows.next()? {
                let id = r.get_ref(0)?.as_str().map_err(conv)?;
                while bi < builds.len() && builds[bi].id.as_str() < id {
                    bi += 1;
                }
                if bi >= builds.len() || builds[bi].id != id {
                    continue;
                }
                let Some(fi) = file_of(r.get(2)?) else {
                    continue;
                };
                let fmt = cat
                    .dict
                    .formats
                    .intern(r.get_ref(1)?.as_str().map_err(conv)?);
                builds[bi].reps.push((fmt, fi as u32));
                if owner_build[fi] == NONE {
                    owner_build[fi] = bi as u32;
                    cat.files[fi].format = fmt;
                }
            }
        }
        // Companion-only files take the first asset (by ID) that lists them.
        {
            let mut st =
                tx.prepare("SELECT file_id, MIN(asset_id) FROM companions GROUP BY file_id")?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let Some(fi) = file_of(r.get(0)?) else {
                    continue;
                };
                if owner_build[fi] != NONE {
                    continue;
                }
                let id = r.get_ref(1)?.as_str().map_err(conv)?;
                if let Some(bi) = find(&builds, id) {
                    owner_build[fi] = bi as u32;
                }
            }
        }
        for (table, col) in [("tags", 1usize), ("facets", 2), ("regions", 3)] {
            let sql = match table {
                "tags" => "SELECT asset_id, tag FROM tags",
                "facets" => "SELECT asset_id, name, value FROM facets",
                _ => "SELECT asset_id, tile_w, tile_h FROM regions",
            };
            let mut st = tx.prepare(sql)?;
            let mut rows = st.query([])?;
            while let Some(r) = rows.next()? {
                let id = r.get_ref(0)?.as_str().map_err(conv)?;
                let Some(i) = find(&builds, id) else { continue };
                match col {
                    1 => builds[i].tags.push(r.get(1)?),
                    2 => builds[i].facets.push((r.get(1)?, r.get(2)?)),
                    _ => {
                        let (w, h): (Option<i64>, Option<i64>) = (r.get(1)?, r.get(2)?);
                        if let (Some(w), Some(h)) = (w, h) {
                            if w == h {
                                builds[i].tile = u32::try_from(w).unwrap_or(NONE);
                            }
                        }
                    }
                }
            }
        }
        drop(tx);
        tracing::trace!(ms = t0.elapsed().as_millis() as u64, "side tables read");

        // Global path order of assets: (pack slug, pack-local path rank). The Vec index is the rank.
        let mut order: Vec<usize> = (0..builds.len()).collect();
        order.sort_by(|&x, &y| {
            let (a, b) = (&builds[x], &builds[y]);
            a.pack
                .cmp(&b.pack)
                .then(a.path_rank.cmp(&b.path_rank))
                .then_with(|| a.id.cmp(&b.id))
        });
        let mut rank_of: Vec<u32> = vec![0; builds.len()];
        for (rank, &bi) in order.iter().enumerate() {
            rank_of[bi] = rank as u32;
        }
        // Title slots depend only on (pack, sub-pack).
        let mut titles: HashMap<(u32, u32), String> = HashMap::new();
        for b in &builds {
            titles
                .entry((b.pack, b.subpack))
                .or_insert_with(|| cat.title_of(b.pack, b.subpack, &sub_title));
        }
        // Sequential: metadata and dictionary IDs (cheap). Parallel: the text slots and entries.
        cat.assets.reserve(builds.len());
        for &bi in &order {
            let b = &mut builds[bi];
            b.tags.sort();
            b.tags.dedup();
            let meta = cat.make_meta(b);
            cat.assets.push(meta);
        }
        let built: Vec<(Option<Slots>, Option<Entry>)> = {
            use rayon::prelude::*;
            let (dict, files, builds_ref, titles_ref) = (&cat.dict, &cat.files, &builds, &titles);
            order
                .par_iter()
                .map(|&bi| {
                    let b = &builds_ref[bi];
                    let sl = Slots::of(b, dict, titles_ref[&(b.pack, b.subpack)].clone());
                    let entry = levels.assets.then(|| Self::asset_entry(b, &sl, files));
                    ((levels.files && !levels.assets).then_some(sl), entry)
                })
                .collect()
        };
        drop(builds);
        let mut slots: Vec<Option<Slots>> = Vec::new();
        slots.resize_with(cat.assets.len(), || None);
        if levels.assets {
            cat.asset_entries.reserve(cat.assets.len());
        }
        for (rank, (sl, entry)) in built.into_iter().enumerate() {
            slots[rank] = sl;
            if let Some(e) = entry {
                cat.asset_entries.push(e);
            }
        }
        tracing::trace!(ms = t0.elapsed().as_millis() as u64, "asset entries built");

        for (fi, ob) in owner_build.iter().enumerate() {
            if *ob != NONE {
                cat.files[fi].owner = rank_of[*ob as usize];
            }
        }
        if levels.files {
            use rayon::prelude::*;
            let (files, dict, slots_ref, aentries) =
                (&cat.files, &cat.dict, &slots, &cat.asset_entries);
            let entries: Vec<Entry> = files
                .par_iter()
                .map(|f| {
                    let ext = if f.ext == NONE {
                        ""
                    } else {
                        dict.exts.val(f.ext)
                    };
                    let o = f.owner as usize;
                    let sl = if f.owner == NONE {
                        None
                    } else if levels.assets {
                        // both levels: copy the slots out of the asset's own entry
                        let e = &aentries[o];
                        Some((
                            e.slot(S_TITLE),
                            e.slot(S_TEXT),
                            e.slot(S_DESC),
                            e.slot(S_IDS),
                        ))
                    } else {
                        slots_ref[o].as_ref().map(|s| {
                            (
                                s.title.as_str(),
                                s.text.as_str(),
                                s.desc.as_str(),
                                s.ids.as_str(),
                            )
                        })
                    };
                    Self::make_file_entry(&f.path, ext, sl)
                })
                .collect();
            cat.file_entries = entries;
        }
        tracing::debug!(
            assets = cat.assets.len(),
            files = cat.files.len(),
            ms = t0.elapsed().as_millis() as u64,
            "search catalog loaded"
        );
        Ok(cat)
    }

    /// Title slot text: pack title, sub-pack alias and title.
    fn title_of(&self, pack: u32, subpack: u32, sub_title: &[Option<String>]) -> String {
        let pack = &self.packs[pack as usize];
        let (alias, stitle) = if subpack == NONE {
            (String::new(), String::new())
        } else {
            let sp = &self.subpacks[subpack as usize];
            (
                sp.alias.clone(),
                sub_title
                    .get(subpack as usize)
                    .cloned()
                    .flatten()
                    .unwrap_or_default(),
            )
        };
        normalize_text(&nfc(&format!("{} {} {}", pack.title, alias, stitle)))
    }

    /// Metadata of an asset; interns its tags and facets.
    fn make_meta(&mut self, b: &AssetBuild) -> AssetMeta {
        let mut paths = String::new();
        for (i, (_, fi)) in b.reps.iter().enumerate() {
            if i > 0 {
                paths.push('\n');
            }
            paths.push_str(&self.files[*fi as usize].path);
        }
        let mut formats: Vec<u32> = b.reps.iter().map(|(f, _)| *f).collect();
        formats.sort_unstable();
        formats.dedup();
        let tags: Vec<u32> = b.tags.iter().map(|t| self.dict.tags.intern(t)).collect();
        let facets: Vec<(u32, u32)> = b
            .facets
            .iter()
            .map(|(n, v)| {
                (
                    self.dict.facet_names.intern(&n.to_lowercase()),
                    self.dict.facet_values.intern(&v.to_lowercase()),
                )
            })
            .collect();
        let tile = if b.tile != NONE {
            b.tile
        } else {
            b.facets
                .iter()
                .find(|(n, _)| n.eq_ignore_ascii_case("tile_size"))
                .and_then(|(_, v)| v.parse::<u32>().ok())
                .unwrap_or(NONE)
        };
        AssetMeta {
            id: Box::from(b.id.as_str()),
            handle: Box::from(b.handle.as_str()),
            name: Box::from(b.name.as_str()),
            pack: b.pack,
            subpack: b.subpack,
            media: b.media,
            kind: b.kind,
            category: b.category,
            active: b.active,
            tags: tags.into_boxed_slice(),
            formats: formats.into_boxed_slice(),
            rigged: b.rig,
            animated: self.dict.kinds.val(b.kind) == "animation",
            facets: facets.into_boxed_slice(),
            tile,
            paths: paths.into_boxed_str(),
            reps: b.reps.clone().into_boxed_slice(),
        }
    }

    /// The search entry of an asset (own name, all representation paths, shared text slots).
    fn asset_entry(b: &AssetBuild, sl: &Slots, files: &[FileMeta]) -> Entry {
        let mut path_lc = String::new();
        let mut exts = String::new();
        for (i, (_, fi)) in b.reps.iter().enumerate() {
            let p: &str = &files[*fi as usize].path;
            if i > 0 {
                path_lc.push('\n');
            }
            path_lc.push_str(&key_of(p));
            if let Some(e) = ext_of_lc(p) {
                let e = e.to_lowercase();
                if !exts.split(' ').any(|x| x == e) {
                    if !exts.is_empty() {
                        exts.push(' ');
                    }
                    exts.push_str(&e);
                }
            }
        }
        let name_lc = normalize_text(&nfc(&b.name));
        let stem = separator_normalize(&name_lc);
        let penalty = b.reps.first().map_or_else(
            || path_penalty(&b.name),
            |(_, fi)| path_penalty(&files[*fi as usize].path),
        );
        Entry::build(&Parts {
            path: &path_lc,
            name: Some(&name_lc),
            stem_norm: &stem,
            title: &sl.title,
            text: &sl.text,
            desc: &sl.desc,
            ids: &sl.ids,
            exts: &exts,
            penalty,
        })
    }

    /// A file entry: its own name and path, the other slots copied from the owning asset.
    fn make_file_entry(path: &str, ext: &str, owner: Option<(&str, &str, &str, &str)>) -> Entry {
        let path_lc = key_of(path);
        let stem = separator_normalize(stem_lc(&path_lc));
        let penalty = path_penalty(path);
        let (title, text, desc, ids) = owner.unwrap_or_default();
        Entry::build(&Parts {
            path: &path_lc,
            name: None,
            stem_norm: &stem,
            title,
            text,
            desc,
            ids,
            exts: ext,
            penalty,
        })
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }
    pub fn generation(&self) -> i64 {
        self.generation
    }
    /// The asset ID at `row`.
    pub fn asset_id(&self, row: u32) -> Option<&str> {
        self.assets.get(row as usize).map(|a| &*a.id)
    }

    /// The representations of the asset at `row` as the index holds them (format order):
    /// what a thumbnail's render key is made of for a single-file source (FE-7 M4). `None` for
    /// a row out of range.
    pub fn asset_reps(&self, row: u32) -> Option<AssetReps<'_>> {
        let a = self.assets.get(row as usize)?;
        Some(AssetReps {
            id: &a.id,
            media: self.dict.media.val(a.media),
            active: a.active,
            reps: a
                .reps
                .iter()
                .filter_map(|(f, fi)| {
                    let file = self.files.get(*fi as usize)?;
                    Some(RepFile {
                        format: self.dict.formats.val(*f),
                        path: &file.path,
                        size: file.size,
                        hash: &file.hash,
                    })
                })
                .collect(),
        })
    }

    pub fn asset_count(&self) -> usize {
        self.assets.len()
    }
    pub fn file_count(&self) -> usize {
        self.files.len()
    }
    pub fn pack_slugs(&self) -> Vec<&str> {
        self.packs.iter().map(|p| p.slug.as_str()).collect()
    }

    // ------------------------------------------------------------ filters

    fn resolve(&self, f: &Filters) -> Resolved {
        let mut r = Resolved {
            status: f.status,
            rigged: f.rigged,
            animated: f.animated,
            tile: f.tile_size,
            ..Resolved::default()
        };
        let lower = |v: &[String]| -> Vec<String> {
            v.iter()
                .map(|s| s.trim().to_lowercase())
                .filter(|s| !s.is_empty())
                .collect()
        };
        let set = |ids: Vec<u32>, nothing: &mut bool| -> Option<Vec<u32>> {
            if ids.is_empty() {
                *nothing = true;
            }
            Some(ids)
        };
        let mut nothing = false;
        let packs = lower(&f.packs);
        if !packs.is_empty() {
            let ids = (0..self.packs.len() as u32)
                .filter(|&i| packs.contains(&self.packs[i as usize].slug.to_lowercase()))
                .collect();
            r.packs = set(ids, &mut nothing);
        }
        let subs = lower(&f.subpacks);
        if !subs.is_empty() {
            let ids = (0..self.subpacks.len() as u32)
                .filter(|&i| {
                    let s = &self.subpacks[i as usize];
                    let pack = &self.packs[s.pack as usize].slug;
                    subs.contains(&s.slug.to_lowercase())
                        || subs.contains(&s.alias.to_lowercase())
                        || subs.contains(&format!("{pack}/{}", s.alias).to_lowercase())
                })
                .collect();
            r.subpacks = set(ids, &mut nothing);
        }
        let kinds = lower(&f.kinds);
        if !kinds.is_empty() {
            let mut ids = Vec::new();
            for k in &kinds {
                for d in self.kind_tree.self_and_descendants(k) {
                    if let Some(i) = self.dict.kinds.get(&d) {
                        ids.push(i);
                    }
                }
            }
            r.kinds = set(ids, &mut nothing);
        }
        let cats = lower(&f.categories);
        if !cats.is_empty() {
            let ids = cats.iter().filter_map(|c| self.dict.cats.get(c)).collect();
            r.cats = set(ids, &mut nothing);
        }
        for t in lower(&f.tags) {
            match self.dict.tags.get(&t) {
                Some(i) => r.tags.push(i),
                None => nothing = true,
            }
        }
        let formats = lower(&f.formats);
        if !formats.is_empty() {
            let fm: Vec<u32> = formats
                .iter()
                .filter_map(|c| self.dict.formats.get(c))
                .collect();
            let ex: Vec<u32> = formats
                .iter()
                .filter_map(|c| self.dict.exts.get(c))
                .collect();
            if fm.is_empty() && ex.is_empty() {
                nothing = true;
            }
            r.formats = Some(fm);
            r.format_exts = Some(ex);
        }
        // Hidden formats (contract v5 §19.25.6): the effective set is the exclusion minus the
        // formats asked for by name. Unknown formats exclude nothing.
        let shown = lower(&f.formats);
        r.excluded = lower(&f.exclude_formats)
            .iter()
            .filter(|x| !shown.contains(x))
            .filter_map(|x| self.dict.formats.get(x))
            .collect();
        r.excluded.sort_unstable();
        r.excluded.dedup();
        if let Some(folder) = &f.folder {
            let n = key_of(folder.replace('\\', "/").trim_matches('/'));
            if !n.is_empty() {
                r.folder = Some(n);
            }
        }
        let lic = lower(&f.licenses);
        if !lic.is_empty() {
            let ids = (0..self.packs.len() as u32)
                .filter(|&i| {
                    self.packs[i as usize]
                        .license
                        .as_ref()
                        .is_some_and(|l| lic.contains(l))
                })
                .collect();
            r.lic_packs = set(ids, &mut nothing);
        }
        let mut by_name: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        let mut unknown_facet = false;
        for (n, v) in &f.facets {
            let (n, v) = (n.trim().to_lowercase(), v.trim().to_lowercase());
            match (
                self.dict.facet_names.get(&n),
                self.dict.facet_values.get(&v),
            ) {
                (Some(ni), Some(vi)) => by_name.entry(ni).or_default().push(vi),
                (Some(ni), None) => {
                    by_name.entry(ni).or_default();
                }
                (None, _) => unknown_facet = true,
            }
        }
        if unknown_facet || by_name.values().any(Vec::is_empty) {
            nothing = true;
        }
        r.facets = by_name.into_iter().collect();
        r.nothing = nothing;
        r
    }

    fn asset_ok(&self, r: &Resolved, a: &AssetMeta, e: &Entry) -> bool {
        match r.status {
            StatusFilter::Active if !a.active => return false,
            StatusFilter::Tombstoned if a.active => return false,
            _ => {}
        }
        if let Some(p) = &r.packs {
            if !p.contains(&a.pack) {
                return false;
            }
        }
        if let Some(p) = &r.lic_packs {
            if !p.contains(&a.pack) {
                return false;
            }
        }
        if let Some(s) = &r.subpacks {
            if !s.contains(&a.subpack) {
                return false;
            }
        }
        if let Some(f) = &r.folder {
            if !e.slot(S_PATH).split('\n').any(|l| under_folder(l, f)) {
                return false;
            }
        }
        if let Some(f) = &r.formats {
            if !a.formats.iter().any(|x| f.contains(x)) {
                return false;
            }
        }
        self.asset_props_ok(r, a)
    }

    /// Every representation format of `a` is excluded (contract v5 §19.25.6). An asset without
    /// formats is never hidden.
    fn hidden(r: &Resolved, a: &AssetMeta) -> bool {
        !r.excluded.is_empty()
            && !a.formats.is_empty()
            && a.formats.iter().all(|f| r.excluded.contains(f))
    }

    fn asset_props_ok(&self, r: &Resolved, a: &AssetMeta) -> bool {
        if let Some(k) = &r.kinds {
            if !k.contains(&a.kind) {
                return false;
            }
        }
        if let Some(c) = &r.cats {
            if !c.contains(&a.category) {
                return false;
            }
        }
        if !r.tags.iter().all(|t| a.tags.contains(t)) {
            return false;
        }
        // Rigging and animation are facts of models: `false` matches unrigged / unanimated
        // models only, never images or sounds, as the facet counts do (WP-34, FE-4 L5).
        let model = self.dict.media.get("model") == Some(a.media);
        if let Some(v) = r.rigged {
            if v != a.rigged || (!v && !model) {
                return false;
            }
        }
        if let Some(v) = r.animated {
            if v != a.animated || (!v && !model) {
                return false;
            }
        }
        if r.tile.is_some_and(|t| a.tile != t) {
            return false;
        }
        r.facets.iter().all(|(n, vals)| {
            a.facets
                .iter()
                .any(|(fn_, fv)| fn_ == n && vals.contains(fv))
        })
    }

    fn file_ok(&self, r: &Resolved, f: &FileMeta, e: &Entry) -> bool {
        // Files exist only for active assets (and unowned files); a tombstoned-only filter has none.
        if r.status == StatusFilter::Tombstoned {
            return false;
        }
        if let Some(p) = &r.packs {
            if !p.contains(&f.pack) {
                return false;
            }
        }
        if let Some(p) = &r.lic_packs {
            if !p.contains(&f.pack) {
                return false;
            }
        }
        if let Some(s) = &r.subpacks {
            if !s.contains(&f.subpack) {
                return false;
            }
        }
        if let Some(folder) = &r.folder {
            if !under_folder(e.slot(S_PATH), folder) {
                return false;
            }
        }
        if let (Some(fm), Some(ex)) = (&r.formats, &r.format_exts) {
            if !(fm.contains(&f.format) || ex.contains(&f.ext)) {
                return false;
            }
        }
        if r.has_asset_props() {
            if f.owner == NONE {
                return false;
            }
            return self.asset_props_ok(r, &self.assets[f.owner as usize]);
        }
        true
    }

    // ------------------------------------------------------------ search

    /// Search one level. Errors are `CoreError::Query` (bad glob or regex, bad cursor; a stale
    /// cursor is the message [`STALE_CURSOR`], see [`is_stale_cursor`]) or `Invalid`.
    pub fn search(&self, req: &SearchRequest) -> Result<SearchPage<Hit>, CoreError> {
        let limit = req.limit.clamp(1, MAX_LIMIT);
        let loaded = match req.level {
            Level::Assets => self.levels.assets,
            Level::Files => self.levels.files,
        };
        if !loaded {
            return Err(CoreError::Invalid(format!(
                "the {:?} level is not loaded in this snapshot",
                req.level
            )));
        }
        let q = normalize_query(&req.query);
        let qh = query_hash(&q, &req.filters, req.level);
        let off = self.parse_cursor(req.cursor.as_deref(), &qh)?;
        let parsed = parse(&q);
        let compiled = CompiledQuery::compile(&parsed)?;
        let resolved = self.resolve(&req.filters);

        let mut hits: Vec<(i64, u32)> = Vec::new();
        let mut hidden_excluded = 0usize;
        if !resolved.nothing {
            match req.level {
                Level::Assets => {
                    for (i, (a, e)) in self.assets.iter().zip(&self.asset_entries).enumerate() {
                        if !self.asset_ok(&resolved, a, e) {
                            continue;
                        }
                        let Some(sc) = score_of(&compiled, e) else {
                            continue;
                        };
                        if Self::hidden(&resolved, a) {
                            hidden_excluded += 1;
                            continue;
                        }
                        hits.push((sc, i as u32));
                    }
                }
                Level::Files => {
                    for (i, (f, e)) in self.files.iter().zip(&self.file_entries).enumerate() {
                        if !self.file_ok(&resolved, f, e) {
                            continue;
                        }
                        push_score(&compiled, e, i, &mut hits);
                    }
                }
            }
        }
        let (total, window) = window(hits, off, limit);
        let out: Vec<Hit> = window
            .iter()
            .map(|&(_, i)| match req.level {
                Level::Assets => Hit::Asset(self.asset_hit(i as usize, compiled.as_ref())),
                Level::Files => Hit::File(self.file_hit(i as usize, compiled.as_ref())),
            })
            .collect();
        let next_cursor = (off + out.len() < total).then(|| {
            format!(
                "g{}.{}:{}:{}",
                self.epoch,
                self.generation,
                off + out.len(),
                qh
            )
        });
        Ok(SearchPage {
            total,
            hits: out,
            next_cursor,
            hidden_excluded,
        })
    }

    fn parse_cursor(&self, cursor: Option<&str>, qh: &str) -> Result<usize, CoreError> {
        let Some(c) = cursor else { return Ok(0) };
        let bad = || CoreError::Invalid("malformed cursor".into());
        let c = c.strip_prefix('g').ok_or_else(bad)?;
        let (epoch, rest) = c.split_once('.').ok_or_else(bad)?;
        let mut it = rest.splitn(3, ':');
        let (gen, off, hash) = (
            it.next().ok_or_else(bad)?,
            it.next().ok_or_else(bad)?,
            it.next().ok_or_else(bad)?,
        );
        let gen: i64 = gen.parse().map_err(|_| bad())?;
        let off: usize = off.parse().map_err(|_| bad())?;
        if epoch != self.epoch || gen != self.generation {
            return Err(CoreError::Query(STALE_CURSOR.to_owned()));
        }
        if hash != qh {
            return Err(CoreError::Invalid(
                "cursor belongs to another search".into(),
            ));
        }
        Ok(off)
    }

    fn matched(
        &self,
        e: &Entry,
        cq: Option<&CompiledQuery>,
        name: &str,
        paths: &str,
    ) -> Option<MatchInfo> {
        let cq = cq?;
        let f = e.fields();
        let field = cq.primary_field(&f)?;
        let snippet = match field {
            MatchField::Filename => name.to_owned(),
            MatchField::Path => {
                let terms: Vec<&str> = cq.plain_terms().collect();
                paths
                    .split('\n')
                    .find(|l| {
                        let lc = key_of(l);
                        terms.iter().any(|t| lc.contains(t))
                    })
                    .or_else(|| paths.split('\n').next())
                    .unwrap_or("")
                    .to_owned()
            }
            other => f.content(other).to_owned(),
        };
        Some(MatchInfo {
            field,
            snippet: truncate(&snippet, SNIPPET_MAX_CHARS),
        })
    }

    fn asset_hit(&self, i: usize, cq: Option<&CompiledQuery>) -> AssetHit {
        let a = &self.assets[i];
        let e = &self.asset_entries[i];
        AssetHit {
            id: a.id.to_string(),
            handle: a.handle.to_string(),
            name: a.name.to_string(),
            kind: self.dict.kinds.val(a.kind).to_owned(),
            media: self.dict.media.val(a.media).to_owned(),
            pack: self.packs[a.pack as usize].slug.clone(),
            subpack: (a.subpack != NONE).then(|| self.subpacks[a.subpack as usize].slug.clone()),
            category: (a.category != NONE).then(|| self.dict.cats.val(a.category).to_owned()),
            tags: a
                .tags
                .iter()
                .map(|&t| self.dict.tags.val(t).to_owned())
                .collect(),
            formats: {
                let mut v: Vec<String> = a
                    .formats
                    .iter()
                    .map(|&f| self.dict.formats.val(f).to_owned())
                    .collect();
                crate::formats::sort_formats(&mut v);
                v
            },
            status: if a.active {
                Status::Active
            } else {
                Status::Tombstoned
            },
            matched: self.matched(e, cq, &a.name, &a.paths),
        }
    }

    fn file_hit(&self, i: usize, cq: Option<&CompiledQuery>) -> FileHit {
        let f = &self.files[i];
        let e = &self.file_entries[i];
        let name = f.path.rsplit('/').next().unwrap_or(&f.path);
        FileHit {
            pack: self.packs[f.pack as usize].slug.clone(),
            path: f.path.to_string(),
            hash: f.hash.to_string(),
            size: f.size,
            media: self.dict.media.val(f.media).to_owned(),
            roles: f.roles,
            asset_id: if f.owns && f.owner != NONE {
                Some(self.assets[f.owner as usize].id.to_string())
            } else {
                None
            },
            matched: self.matched(e, cq, name, &f.path),
        }
    }
}

/// The score of an entry under the compiled query (`0` with no query), `None` when it does not
/// match.
fn score_of(compiled: &Option<CompiledQuery>, e: &Entry) -> Option<i64> {
    match compiled {
        Some(cq) => cq.score(&e.fields(), i64::from(e.penalty)),
        None => Some(0),
    }
}

fn push_score(compiled: &Option<CompiledQuery>, e: &Entry, i: usize, hits: &mut Vec<(i64, u32)>) {
    match compiled {
        Some(cq) => {
            if let Some(s) = cq.score(&e.fields(), i64::from(e.penalty)) {
                hits.push((s, i as u32));
            }
        }
        None => hits.push((0, i as u32)),
    }
}

fn under_folder(path_lc: &str, folder: &str) -> bool {
    path_lc == folder
        || (path_lc.len() > folder.len()
            && path_lc.starts_with(folder)
            && path_lc.as_bytes()[folder.len()] == b'/')
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_owned();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('\u{2026}');
    out
}

#[derive(Default, Debug)]
struct Resolved {
    nothing: bool,
    packs: Option<Vec<u32>>,
    lic_packs: Option<Vec<u32>>,
    subpacks: Option<Vec<u32>>,
    kinds: Option<Vec<u32>>,
    cats: Option<Vec<u32>>,
    tags: Vec<u32>,
    formats: Option<Vec<u32>>,
    format_exts: Option<Vec<u32>>,
    rigged: Option<bool>,
    animated: Option<bool>,
    folder: Option<String>,
    tile: Option<u32>,
    facets: Vec<(u32, Vec<u32>)>,
    status: StatusFilter,
    /// Effective hidden formats (sorted format IDs, §19.25.6); empty: nothing hidden.
    excluded: Vec<u32>,
}

impl Resolved {
    fn has_asset_props(&self) -> bool {
        self.kinds.is_some()
            || self.cats.is_some()
            || !self.tags.is_empty()
            || self.rigged.is_some()
            || self.animated.is_some()
            || self.tile.is_some()
            || !self.facets.is_empty()
    }
}

/// First 8 hex characters of BLAKE3(normalized query, filters, level): a cursor is bound to
/// the search that issued it.
fn query_hash(q: &str, f: &Filters, level: Level) -> String {
    fn sorted(v: &[String]) -> String {
        let mut v: Vec<String> = v.iter().map(|s| s.trim().to_lowercase()).collect();
        v.sort();
        v.dedup();
        v.join("\u{1f}")
    }
    let mut facets: Vec<String> = f
        .facets
        .iter()
        .map(|(n, v)| format!("{}={}", n.trim().to_lowercase(), v.trim().to_lowercase()))
        .collect();
    facets.sort();
    facets.dedup();
    let canon = [
        q.trim().to_owned(),
        format!("{level:?}"),
        sorted(&f.packs),
        sorted(&f.subpacks),
        sorted(&f.kinds),
        sorted(&f.categories),
        sorted(&f.tags),
        sorted(&f.formats),
        format!("{:?}", f.rigged),
        format!("{:?}", f.animated),
        f.folder.clone().unwrap_or_default(),
        sorted(&f.licenses),
        format!("{:?}", f.tile_size),
        facets.join("\u{1f}"),
        format!("{:?}", f.status),
    ]
    .join("\u{1e}");
    // Hidden formats (contract v5 §19.25.6) bind the cursor only when there are some, so a
    // search without them keeps the cursors it always had (CLI scripts and oracles).
    let canon = if f.exclude_formats.is_empty() {
        canon
    } else {
        format!("{canon}\u{1e}hide={}", sorted(&f.exclude_formats))
    };
    blake3::hash(canon.as_bytes()).to_hex()[..8].to_owned()
}

/// `hits` = (score, rank); order: score desc, rank asc. Returns the total and the window.
fn window(mut hits: Vec<(i64, u32)>, off: usize, limit: usize) -> (usize, Vec<(i64, u32)>) {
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

// ---------------------------------------------------------------- snapshot cell

/// The current snapshot, swapped only forward: to a higher generation, whether of the same epoch
/// or of a rebuilt one (a rebuild continues the generation). An equal or older generation is
/// refused, so a slow refresh can never roll a reader back (§7 [H8]).
pub struct CatalogCell {
    cur: RwLock<Arc<Catalog>>,
}

impl CatalogCell {
    pub fn new(c: Catalog) -> Self {
        Self {
            cur: RwLock::new(Arc::new(c)),
        }
    }

    pub fn open(db: &Path) -> Result<Self, CoreError> {
        Ok(Self::new(Catalog::open(db)?))
    }

    pub fn current(&self) -> Arc<Catalog> {
        self.cur.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Install `c` when it is a forward move. Returns whether it was installed.
    pub fn swap_forward(&self, c: Catalog) -> bool {
        let mut g = self.cur.write().unwrap_or_else(|e| e.into_inner());
        // A rebuild continues the generation of the file it replaces, so "newer" is a higher
        // generation across epochs too; a stale snapshot from a lost race cannot win by having
        // a different epoch.
        let forward = c.generation > g.generation;
        if forward {
            *g = Arc::new(c);
        }
        forward
    }

    /// Reload from `db` when its epoch or generation differs from the current snapshot.
    pub fn refresh(&self, db: &Path) -> Result<bool, CoreError> {
        let _read_lock = crate::index::build::lock_for_read(db)?;
        let conn = schema::open_reader(db)?;
        let Some(m) = schema::read_meta(&conn)? else {
            return Ok(false);
        };
        {
            let cur = self.current();
            if m.epoch == cur.epoch && m.generation == cur.generation {
                return Ok(false);
            }
        }
        let fresh = Catalog::load(&conn)?;
        Ok(self.swap_forward(fresh))
    }

    pub fn search(&self, req: &SearchRequest) -> Result<SearchPage<Hit>, CoreError> {
        self.current().search(req)
    }
}

// ---------------------------------------------------------------- app gallery (contract v5 §19.5.4)

/// Every matching asset, ranked, as row numbers into this snapshot (WP-44). A row number is valid
/// only for the snapshot's `(epoch, generation)`; the app sends both back with `hits_for_rows`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedRows {
    pub epoch: String,
    pub generation: i64,
    pub rows: Vec<u32>,
    /// Matching assets left out because every representation format is in
    /// `Filters::exclude_formats` (contract v5 §19.25.6).
    pub hidden_excluded: usize,
}

/// Counts of the current result set per facet value (WP-44). `values` sorted by count desc, then
/// value; at most `max_values` per facet plus `other`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FacetCounts {
    pub total: usize,
    /// Facet name (`pack`, `kind`, `category`, `format`, `tag`, `rigged`, `animated`, `tile_size`,
    /// `license`, `status`, and taxonomy facets such as `theme`) -> `(value, count)`.
    pub facets: Vec<(String, Vec<(String, usize)>)>,
    /// Values beyond `max_values`, per facet.
    pub other: Vec<(String, usize)>,
    /// Matching assets left out because every representation format is in
    /// `Filters::exclude_formats` (contract v5 §19.25.6): counted in the `format` group only.
    pub hidden_excluded: usize,
}

/// The `format` facet group is never cut below this many values (contract v5 §19.25.6).
pub const MIN_FORMAT_VALUES: usize = 200;

impl Catalog {
    /// Asset level only, no limit or cursor; same grammar, filters, ranking and ties as
    /// [`Catalog::search`] (its first page equals the first rows here). 250k assets: p95 <= the
    /// §7 bars plus 10 ms.
    pub fn ranked_rows(&self, query: &str, filters: &Filters) -> Result<RankedRows, CoreError> {
        if !self.levels.assets {
            return Err(CoreError::Invalid(
                "the Assets level is not loaded in this snapshot".into(),
            ));
        }
        let q = normalize_query(query);
        let parsed = parse(&q);
        let compiled = CompiledQuery::compile(&parsed)?;
        let (mut hits, hidden) = self.matching_assets(&compiled, filters);
        hits.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        Ok(RankedRows {
            epoch: self.epoch.clone(),
            generation: self.generation,
            rows: hits.into_iter().map(|(_, i)| i).collect(),
            hidden_excluded: hidden.len(),
        })
    }

    /// `(score, row)` of every asset that passes `filters` and the compiled query, unsorted, and
    /// the rows of those among them whose formats are all hidden (contract v5 §19.25.6), which
    /// the first list leaves out. Matching runs once, without the exclusion.
    fn matching_assets(
        &self,
        compiled: &Option<CompiledQuery>,
        filters: &Filters,
    ) -> (Vec<(i64, u32)>, Vec<u32>) {
        let resolved = self.resolve(filters);
        let mut hits: Vec<(i64, u32)> = Vec::new();
        let mut hidden: Vec<u32> = Vec::new();
        if resolved.nothing {
            return (hits, hidden);
        }
        if resolved.excluded.is_empty() {
            for (i, (a, e)) in self.assets.iter().zip(&self.asset_entries).enumerate() {
                if !self.asset_ok(&resolved, a, e) {
                    continue;
                }
                push_score(compiled, e, i, &mut hits);
            }
            return (hits, hidden);
        }
        for (i, (a, e)) in self.assets.iter().zip(&self.asset_entries).enumerate() {
            if !self.asset_ok(&resolved, a, e) {
                continue;
            }
            let Some(sc) = score_of(compiled, e) else {
                continue;
            };
            if Self::hidden(&resolved, a) {
                hidden.push(i as u32);
            } else {
                hits.push((sc, i as u32));
            }
        }
        (hits, hidden)
    }

    /// Hits for rows of this snapshot, in the given order; `None` for an out-of-range row.
    /// `matched` is computed against `query` when given (snippet for the card tooltip).
    pub fn hits_for_rows(&self, rows: &[u32], query: Option<&str>) -> Vec<Option<AssetHit>> {
        // A query that does not compile gives hits without `matched` (the caller ran it already).
        let compiled = query.and_then(|q| {
            let q = normalize_query(q);
            CompiledQuery::compile(&parse(&q)).ok().flatten()
        });
        rows.iter()
            .map(|&r| {
                ((r as usize) < self.assets.len())
                    .then(|| self.asset_hit(r as usize, compiled.as_ref()))
            })
            .collect()
    }

    /// Row of an asset ID in this snapshot.
    pub fn row_of(&self, asset_id: &str) -> Option<u32> {
        self.assets
            .iter()
            .position(|a| &*a.id == asset_id)
            .map(|i| i as u32)
    }

    /// Facet counts over the result set of `query` + `filters` (asset level). A value's count is
    /// the number of result assets that have it, which equals `ranked_rows` with that value
    /// added as a filter when the filter field is not already constrained; `kind` counts include
    /// the kinds below it (a `sheet` counts for `image`), like the filter.
    pub fn facet_counts(
        &self,
        query: &str,
        filters: &Filters,
        max_values: usize,
    ) -> Result<FacetCounts, CoreError> {
        if !self.levels.assets {
            return Err(CoreError::Invalid(
                "the Assets level is not loaded in this snapshot".into(),
            ));
        }
        let q = normalize_query(query);
        let compiled = CompiledQuery::compile(&parse(&q))?;
        let (rows, hidden) = self.matching_assets(&compiled, filters);

        const FIXED: [&str; 10] = [
            "pack",
            "kind",
            "category",
            "tag",
            "format",
            "rigged",
            "animated",
            "tile_size",
            "license",
            "status",
        ];
        let mut maps: BTreeMap<String, HashMap<String, usize>> = FIXED
            .iter()
            .map(|n| ((*n).to_owned(), HashMap::new()))
            .collect();
        // Look up first: a value seen before costs no allocation (FE-4 L5).
        let mut add = |name: &str, value: &str| {
            if !maps.contains_key(name) {
                maps.insert(name.to_owned(), HashMap::new());
            }
            let m = maps.get_mut(name).expect("inserted above");
            match m.get_mut(value) {
                Some(n) => *n += 1,
                None => {
                    m.insert(value.to_owned(), 1);
                }
            }
        };
        let model_media = self.dict.media.get("model");
        let tile_id = self.dict.facet_names.get("tile_size");
        let rigged_id = self.dict.facet_names.get("rigged");
        let animated_id = self.dict.facet_names.get("animated");
        for &(_, i) in &rows {
            let a = &self.assets[i as usize];
            let pack = &self.packs[a.pack as usize];
            add("pack", &pack.slug);
            // The kind and every ancestor kind (bounded: the tree is small and acyclic by use).
            let mut k = self.dict.kinds.val(a.kind).to_owned();
            add("kind", &k);
            for _ in 0..8 {
                match self.kind_tree.parent.get(&k.to_lowercase()) {
                    Some(p) => {
                        add("kind", p);
                        k = p.clone();
                    }
                    None => break,
                }
            }
            if a.category != NONE {
                add("category", self.dict.cats.val(a.category));
            }
            for &t in a.tags.iter() {
                add("tag", self.dict.tags.val(t));
            }
            for &f in a.formats.iter() {
                add("format", self.dict.formats.val(f));
            }
            // Rigging and animation are facts of models: counting `false` for every image,
            // sound and font would bury the real values (FE-4 L5).
            if Some(a.media) == model_media {
                add("rigged", if a.rigged { "true" } else { "false" });
                add("animated", if a.animated { "true" } else { "false" });
            }
            if a.tile != NONE {
                add("tile_size", &a.tile.to_string());
            }
            if let Some(l) = &pack.license {
                add("license", l);
            }
            add("status", if a.active { "active" } else { "tombstoned" });
            for &(n, v) in a.facets.iter() {
                if Some(n) == tile_id || Some(n) == rigged_id || Some(n) == animated_id {
                    continue;
                }
                add(self.dict.facet_names.val(n), self.dict.facet_values.val(v));
            }
        }
        // Fully hidden rows count in the `format` group only, so hidden formats still list
        // with their counts (contract v5 §19.25.6).
        for &i in &hidden {
            for &f in self.assets[i as usize].formats.iter() {
                add("format", self.dict.formats.val(f));
            }
        }

        let mut facets: Vec<(String, Vec<(String, usize)>)> = Vec::new();
        let mut other: Vec<(String, usize)> = Vec::new();
        let mut names: Vec<String> = FIXED.iter().map(|n| (*n).to_owned()).collect();
        let mut extra: Vec<String> = maps
            .keys()
            .filter(|k| !FIXED.contains(&k.as_str()))
            .cloned()
            .collect();
        extra.sort();
        names.extend(extra);
        for name in names {
            let Some(m) = maps.remove(&name) else {
                continue;
            };
            if m.is_empty() {
                continue;
            }
            let mut v: Vec<(String, usize)> = m.into_iter().collect();
            // Formats are listed alphabetically and never cut below MIN_FORMAT_VALUES
            // (contract v5 §19.25.6); every other group by count.
            let cap = if name == "format" {
                v.sort_by(|a, b| crate::formats::format_order(&a.0, &b.0));
                max_values.max(MIN_FORMAT_VALUES)
            } else {
                v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                max_values
            };
            if v.len() > cap {
                other.push((name.clone(), v.len() - cap));
                v.truncate(cap);
            }
            facets.push((name, v));
        }
        Ok(FacetCounts {
            total: rows.len(),
            facets,
            other,
            hidden_excluded: hidden.len(),
        })
    }
}
