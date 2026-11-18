//! The `classification:` section of a rule pack (`$rules: 1`), frozen in v5 (§19.4.2).
//! Ported from spike S4 (`spikes/s4-rules/rules/*.yaml`, `classify_rules.py`). Owner: WP-51.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Field-by-field the S4 keys, now under `classification:` in `rules/<publisher>.yaml`.
/// `default.yaml` carries the S4 `common.yaml` + `stop.yaml` content; a publisher pack extends it:
/// maps merge key by key (publisher wins), lists append, scalars replace.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ClassRules {
    /// `<publisher>@<n>`, recorded in `tags.rules.ndjson` headers (`rules_version`).
    pub version: String,
    // --- tokens (S4 stop.yaml)
    pub stop: Vec<String>,
    pub stop_regex: Vec<String>,
    pub variant_words: Vec<String>,
    pub colours: Vec<String>,
    pub colour_aliases: BTreeMap<String, String>,
    // --- dictionaries (S4 common.yaml): category -> tokens, per domain `visual` / `audio`
    pub dictionary: BTreeMap<String, BTreeMap<String, Vec<String>>>,
    pub head_last: BTreeMap<String, String>,
    pub head_first: BTreeMap<String, String>,
    /// "a b" -> category
    pub phrases: BTreeMap<String, String>,
    pub ground_tokens: Vec<String>,
    /// kind -> token -> category
    pub by_kind: BTreeMap<String, BTreeMap<String, String>>,
    // --- publisher keys (S4 kaykit/kenney/limezu.yaml); regex keys match the sub-pack folder name
    pub folder_roles: BTreeMap<String, String>,
    pub pack_roles: BTreeMap<String, String>,
    pub pack_theme: BTreeMap<String, String>,
    pub dictionary_overrides: BTreeMap<String, BTreeMap<String, String>>,
    pub head_first_pack: BTreeMap<String, BTreeMap<String, String>>,
    pub mixed_folders: Vec<String>,
    pub ground_folders: Vec<String>,
    pub ground_packs: Option<String>,
    pub colour_folders: Vec<String>,
    pub style_folders: BTreeMap<String, String>,
    pub role_folders_dropped: Vec<String>,
    pub kind_folder_roles: BTreeMap<String, String>,
    pub pack_kind: BTreeMap<String, String>,
    pub kind_tokens: BTreeMap<String, String>,
    pub pack_force: BTreeMap<String, String>,
    pub folder_force: BTreeMap<String, String>,
    pub tile_sizes: Vec<u32>,
    pub excluded_names: Vec<String>,
    pub excluded_exts: Vec<String>,
}

impl ClassRules {
    /// Parse the `classification:` section of one rule-pack file (`{}` or absent = empty).
    /// Unknown keys are refused (`CoreError::Yaml`), so a typo cannot silently disable a rule.
    pub fn parse(file: &str, text: &str) -> Result<Self, CoreError> {
        let _ = (file, text);
        todo!("WP-51")
    }

    /// `default` extended by `publisher` (maps merge, lists append, scalars replace).
    pub fn extended_by(&self, publisher: &ClassRules) -> ClassRules {
        let _ = publisher;
        todo!("WP-51")
    }

    /// The embedded rule packs' classification for `publisher` (default alone for "default"),
    /// or the files in `rules_dir` when given (same override rule as `RulePacks::load_dir`).
    pub fn resolve(
        publisher: &str,
        rules_dir: Option<&std::path::Path>,
    ) -> Result<ClassRules, CoreError> {
        let _ = (publisher, rules_dir);
        todo!("WP-51")
    }

    /// Check every category / kind / facet value against the taxonomy; returns problems.
    pub fn validate(&self, taxonomy: &crate::search::lists::Taxonomy) -> Vec<String> {
        let _ = taxonomy;
        todo!("WP-51")
    }
}
