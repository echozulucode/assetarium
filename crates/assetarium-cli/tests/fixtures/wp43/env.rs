//! WP-43 CLI/MCP test environment: a catalog built through the real binary from generated files.
#![allow(dead_code)]

#[path = "../../../../asset-catalog/tests/fixtures/wp43/synth.rs"]
pub mod synth;

use std::fs;
use std::path::PathBuf;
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
        serde_json::from_str(&self.stdout).unwrap_or_else(|e| {
            panic!(
                "stdout is not JSON ({e}): {:?} / {:?}",
                self.stdout, self.stderr
            )
        })
    }
}

impl Env {
    pub fn new() -> Env {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("data")).unwrap();
        Env { _tmp: tmp, root }
    }

    pub fn apply_env(&self, c: &mut Command) {
        c.env("ASSETARIUM_CATALOG", self.root.join("catalog"))
            .env("ASSETARIUM_INDEX", self.root.join("data/index.sqlite3"))
            .env("ASSETARIUM_ROOTS", self.root.join("data/roots.toml"))
            .env("ASSETARIUM_TEST_SEED", "1")
            .env("ASSETARIUM_TEST_CLOCK", "2026-01-01T00:00:00Z")
            .env("XDG_DATA_HOME", self.root.join("xdg"))
            .env("HOME", &self.root)
            .env_remove("ASSETARIUM_LOG");
    }

    pub fn run(&self, args: &[&str]) -> Out {
        let mut c = Command::new(env!("CARGO_BIN_EXE_assetarium-cli"));
        c.args(args).current_dir(&self.root);
        self.apply_env(&mut c);
        let o = c.output().unwrap();
        Out {
            code: o.status.code().unwrap_or(-1),
            stdout: String::from_utf8(o.stdout).unwrap(),
            stderr: String::from_utf8(o.stderr).unwrap(),
        }
    }

    /// Pack `fixture`: a plain and a skinned GLB, two images, an FBX-only model, a WAV.
    pub fn build(&self) {
        let src = self.root.join("src/fixture");
        let files: Vec<(&str, Vec<u8>)> = vec![
            ("Models/plain.glb", synth::model_glb("plain", 0)),
            ("Models/rigged.glb", synth::model_glb("skin", 3)),
            ("Art/tile_a.png", synth::swatch(1)),
            ("Art/tile_b.png", synth::swatch(2)),
            ("Models/only.fbx", b"Kaydara FBX Binary  \0junk".to_vec()),
            ("Audio/tone.wav", synth::wav(0.5)),
        ];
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
            "--json",
        ]);
        assert_eq!(o.code, 0, "pack add: {} {}", o.stdout, o.stderr);
    }

    pub fn id_of(&self, name: &str) -> String {
        let o = self.run(&["search", "--json", "--limit", "100", "-p", "fixture"]);
        o.json()["hits"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["name"] == name)
            .unwrap_or_else(|| panic!("no asset {name} in {}", o.stdout))["id"]
            .as_str()
            .unwrap()
            .to_owned()
    }
}
