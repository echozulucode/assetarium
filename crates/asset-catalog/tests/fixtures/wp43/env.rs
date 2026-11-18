//! WP-43 catalog-test environment: a catalog, an index and a roots file in a tempdir, packs built
//! from generated files, and helpers to find assets and read the cache. The asset folders of the
//! machine are never touched.
#![allow(dead_code)]

use std::fs;
use std::path::{Path, PathBuf};

use asset_catalog::config::{Config, Flags};
use asset_catalog::ingest::{self, PackAddRequest};
use asset_catalog::reader::CatalogReader;
use asset_core::clock::FixedClock;
use asset_core::id::IdMinter;
use asset_core::index::schema;
use asset_core::search::catalog::{Filters, Hit, SearchRequest};

pub struct Env {
    pub tmp: tempfile::TempDir,
    pub cfg: Config,
}

impl Env {
    pub fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let t = tmp.path().canonicalize().unwrap();
        let flags = Flags {
            catalog: Some(t.join("catalog")),
            index: Some(t.join("data/index.sqlite3")),
            roots: Some(t.join("data/roots.toml")),
        };
        let cfg = Config::resolve_with(&flags, &t.join("data"), &|_| None).unwrap();
        Env { tmp, cfg }
    }

    pub fn base(&self) -> PathBuf {
        self.tmp.path().canonicalize().unwrap()
    }

    /// `<tmp>/src/<name>`: where the files of pack `name` live.
    pub fn pack_dir(&self, name: &str) -> PathBuf {
        self.base().join("src").join(name)
    }

    pub fn write(&self, pack: &str, rel: &str, bytes: &[u8]) {
        let p = self.pack_dir(pack).join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }

    /// Write `files` and add the folder as pack `pack`.
    pub fn add_pack(&self, pack: &str, files: &[(&str, Vec<u8>)]) {
        for (rel, bytes) in files {
            self.write(pack, rel, bytes);
        }
        ingest::pack_add_with(
            &self.cfg,
            &PackAddRequest {
                pack: pack.parse().unwrap(),
                from: self.pack_dir(pack),
                version: "1.0.0".parse().unwrap(),
                title: Some(format!("{pack} title")),
                publisher: None,
                license: Some("CC0-1.0".into()),
                rules: None,
                sha256: false,
                ignore: vec![],
            },
            &FixedClock("2026-01-01T00:00:00Z".into()),
            &mut IdMinter::seeded(7),
        )
        .unwrap();
    }

    pub fn reader(&self) -> CatalogReader {
        CatalogReader::open(&self.cfg).unwrap()
    }

    /// Every asset of `pack` as (id, name, media).
    pub fn assets(&self, reader: &CatalogReader, pack: &str) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        let mut cursor = None;
        loop {
            let page = reader
                .search(&SearchRequest {
                    filters: Filters {
                        packs: vec![pack.to_owned()],
                        ..Default::default()
                    },
                    limit: 100,
                    cursor: cursor.take(),
                    ..Default::default()
                })
                .unwrap();
            for h in page.hits {
                if let asset_catalog::dto::Hit::Asset(a) = h {
                    out.push((a.id, a.name, a.media));
                }
            }
            match page.next_cursor {
                Some(c) => cursor = Some(c),
                None => break,
            }
        }
        let _ = Hit::Asset; // keep the import used when the loop above changes
        out
    }

    pub fn id_of(&self, reader: &CatalogReader, pack: &str, name: &str) -> String {
        self.assets(reader, pack)
            .into_iter()
            .find(|a| a.1 == name)
            .unwrap_or_else(|| panic!("no asset {name} in pack {pack}"))
            .0
    }

    /// `SELECT count(*)` over the cache with at most one text parameter.
    pub fn cache_count(&self, sql: &str, param: Option<&str>) -> i64 {
        let conn = schema::open_cache(&self.cfg.cache).unwrap();
        match param {
            Some(p) => conn
                .query_row(sql, [p.to_owned()], |r| r.get::<_, i64>(0))
                .unwrap(),
            None => conn.query_row(sql, (), |r| r.get::<_, i64>(0)).unwrap(),
        }
    }

    /// First column of a query, as text.
    pub fn cache_strings(&self, sql: &str) -> Vec<String> {
        let conn = schema::open_cache(&self.cfg.cache).unwrap();
        let mut st = conn.prepare(sql).unwrap();
        let rows = st.query_map((), |r| r.get::<_, String>(0)).unwrap();
        rows.map(Result::unwrap).collect()
    }

    pub fn analysis_rows(&self, analyzer: &str) -> i64 {
        self.cache_count(
            "SELECT count(*) FROM analysis WHERE analyzer = ?1",
            Some(analyzer),
        )
    }

    pub fn thumbs_dir(&self) -> PathBuf {
        self.cfg.index.parent().unwrap().join("thumbs")
    }
}

pub fn count_files(dir: &Path) -> usize {
    fn go(p: &Path, n: &mut usize) {
        if let Ok(rd) = fs::read_dir(p) {
            for e in rd.flatten() {
                if e.path().is_dir() {
                    go(&e.path(), n);
                } else {
                    *n += 1;
                }
            }
        }
    }
    let mut n = 0;
    go(dir, &mut n);
    n
}
