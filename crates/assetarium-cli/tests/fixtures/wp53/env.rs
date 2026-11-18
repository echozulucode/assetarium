//! WP-53 test environment: a catalog built through the real binary from generated images.
#![allow(dead_code)]

#[path = "../../../../asset-catalog/tests/fixtures/wp43/synth.rs"]
pub mod synth;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

pub struct Env {
    pub _tmp: tempfile::TempDir,
    pub root: PathBuf,
}

pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Out {
    pub fn json(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {:?} / {:?}", self.stdout, self.stderr))
    }
}

impl Env {
    pub fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("data")).unwrap();
        Env { _tmp: tmp, root }
    }

    pub fn catalog(&self) -> PathBuf {
        self.root.join("catalog")
    }

    pub fn data(&self) -> PathBuf {
        self.root.join("xdg")
    }

    pub fn apply_env(&self, c: &mut Command) {
        c.env("ASSETARIUM_CATALOG", self.catalog())
            .env("ASSETARIUM_INDEX", self.root.join("data/index.sqlite3"))
            .env("ASSETARIUM_ROOTS", self.root.join("data/roots.toml"))
            .env("ASSETARIUM_TEST_SEED", "1")
            .env("ASSETARIUM_TEST_CLOCK", "2026-01-01T00:00:00Z")
            .env("XDG_DATA_HOME", self.data())
            .env("HOME", &self.root)
            .env_remove("ASSETARIUM_LOG");
    }

    pub fn run(&self, args: &[&str]) -> Out {
        self.run_env(args, &[])
    }

    pub fn run_env(&self, args: &[&str], extra: &[(&str, &str)]) -> Out {
        let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
        c.args(args).current_dir(&self.root);
        self.apply_env(&mut c);
        for (k, v) in extra {
            c.env(k, v);
        }
        let o = c.output().unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8(o.stdout).unwrap(),
            stderr: String::from_utf8(o.stderr).unwrap(),
        }
    }

    /// Pack `fixture` from `files` (relative path, bytes), rule pack `default`.
    pub fn build_with(&self, files: &[(String, Vec<u8>)]) {
        let src = self.root.join("src/fixture");
        for (rel, b) in files {
            let p = src.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b).unwrap();
        }
        let o = self.run(&[
            "pack",
            "add",
            "fixture",
            "--from",
            src.to_str().unwrap(),
            "--version",
            "1.0.0",
            "--title",
            "Fixture",
            "--license",
            "CC0-1.0",
            "--rules",
            "default",
            "--json",
        ]);
        assert_eq!(o.code, 0, "pack add: {} {}", o.stdout, o.stderr);
    }

    /// 24 banners (sign-decor), 40 `zzq_NNNN` tiles nothing classifies, one torch.
    pub fn build(&self) {
        let mut files: Vec<(String, Vec<u8>)> = Vec::new();
        for (i, c) in ('a'..='x').enumerate() {
            files.push((
                format!("Art/Props/banner_{c}.png"),
                synth::swatch(i as u32 + 1),
            ));
        }
        for i in 1..=40 {
            files.push((format!("Art/Tiles/zzq_{i:04}.png"), synth::swatch(100 + i)));
        }
        files.push(("Art/Props/torch.png".into(), synth::swatch(200)));
        self.build_with(&files);
    }

    pub fn id_of(&self, name: &str) -> String {
        let o = self.run(&["search", "--json", "--limit", "100", "-p", "fixture", name]);
        o.json()["hits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["name"] == name)
            .unwrap_or_else(|| panic!("no asset {name}"))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    /// BLAKE3 over every file of the catalog folder (path and bytes), for "nothing written".
    pub fn catalog_hash(&self) -> String {
        fn walk(d: &Path, h: &mut Vec<u8>) {
            let mut v: Vec<_> = fs::read_dir(d).unwrap().flatten().collect();
            v.sort_by_key(|e| e.file_name());
            for e in v {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, h);
                } else if e.file_name() != ".assetarium.lock" {
                    h.extend_from_slice(p.to_string_lossy().as_bytes());
                    h.extend_from_slice(&fs::read(&p).unwrap());
                }
            }
        }
        let mut h = Vec::new();
        walk(&self.catalog(), &mut h);
        asset_core::types::BlobHash::of(&h).to_string()
    }
}
