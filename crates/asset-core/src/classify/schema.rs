//! The `classification:` section of a rule pack (`$rules: 1`), frozen in v5 (§19.4.2).
//! Ported from spike S4 (`spikes/s4-rules/rules/*.yaml`, `classify_rules.py`). Owner: WP-51.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::CoreError;

/// Field-by-field the S4 keys, now under `classification:` in `rules/<publisher>.yaml`.
/// `default.yaml` carries the S4 `common.yaml` + `stop.yaml` content; a publisher pack extends it:
/// maps merge key by key (publisher wins), lists append, scalars replace.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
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

const MAX_PACK_BYTES: u64 = 1024 * 1024;

fn yaml_err(file: &str, msg: impl ToString) -> CoreError {
    CoreError::Yaml {
        file: file.to_owned(),
        msg: msg.to_string(),
    }
}

/// Append `extra` to `base`, skipping nothing (lists append).
fn append(base: &mut Vec<String>, extra: &[String]) {
    base.extend(extra.iter().cloned());
}

/// Merge `extra` into `base` key by key; `extra` wins.
fn merge_map<V: Clone>(base: &mut BTreeMap<String, V>, extra: &BTreeMap<String, V>) {
    for (k, v) in extra {
        base.insert(k.clone(), v.clone());
    }
}

fn merge_map2(
    base: &mut BTreeMap<String, BTreeMap<String, String>>,
    extra: &BTreeMap<String, BTreeMap<String, String>>,
) {
    for (k, v) in extra {
        merge_map(base.entry(k.clone()).or_default(), v);
    }
}

impl ClassRules {
    /// Parse the `classification:` section of one rule-pack file (`{}` or absent = empty).
    /// `text` is the whole file; a document without `$rules` / `classification` keys is read as
    /// the section itself. Unknown keys are refused (`CoreError::Yaml`), so a typo cannot
    /// silently disable a rule.
    pub fn parse(file: &str, text: &str) -> Result<Self, CoreError> {
        let v: serde_json::Value = serde_saphyr::from_str(text).map_err(|e| yaml_err(file, e))?;
        let section = match &v {
            serde_json::Value::Object(m)
                if m.contains_key("$rules") || m.contains_key("classification") =>
            {
                m.get("classification")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null)
            }
            serde_json::Value::Null => serde_json::Value::Null,
            other => other.clone(),
        };
        if section.is_null() {
            return Ok(ClassRules::default());
        }
        serde_json::from_value(section).map_err(|e| yaml_err(file, e))
    }

    /// `default` extended by `publisher` (maps merge, lists append, scalars replace).
    pub fn extended_by(&self, publisher: &ClassRules) -> ClassRules {
        let mut o = self.clone();
        if !publisher.version.is_empty() {
            o.version = publisher.version.clone();
        }
        append(&mut o.stop, &publisher.stop);
        append(&mut o.stop_regex, &publisher.stop_regex);
        append(&mut o.variant_words, &publisher.variant_words);
        append(&mut o.colours, &publisher.colours);
        merge_map(&mut o.colour_aliases, &publisher.colour_aliases);
        // Dictionary: a token lives under one category per domain; the publisher's wins.
        for (domain, cats) in &publisher.dictionary {
            let dom = o.dictionary.entry(domain.clone()).or_default();
            let moved: std::collections::BTreeSet<&String> = cats.values().flatten().collect();
            for list in dom.values_mut() {
                list.retain(|t| !moved.contains(t));
            }
            for (cat, toks) in cats {
                dom.entry(cat.clone())
                    .or_default()
                    .extend(toks.iter().cloned());
            }
        }
        merge_map(&mut o.head_last, &publisher.head_last);
        merge_map(&mut o.head_first, &publisher.head_first);
        merge_map(&mut o.phrases, &publisher.phrases);
        append(&mut o.ground_tokens, &publisher.ground_tokens);
        merge_map2(&mut o.by_kind, &publisher.by_kind);
        merge_map(&mut o.folder_roles, &publisher.folder_roles);
        merge_map(&mut o.pack_roles, &publisher.pack_roles);
        merge_map(&mut o.pack_theme, &publisher.pack_theme);
        merge_map2(&mut o.dictionary_overrides, &publisher.dictionary_overrides);
        merge_map2(&mut o.head_first_pack, &publisher.head_first_pack);
        append(&mut o.mixed_folders, &publisher.mixed_folders);
        append(&mut o.ground_folders, &publisher.ground_folders);
        if publisher.ground_packs.is_some() {
            o.ground_packs = publisher.ground_packs.clone();
        }
        append(&mut o.colour_folders, &publisher.colour_folders);
        merge_map(&mut o.style_folders, &publisher.style_folders);
        append(&mut o.role_folders_dropped, &publisher.role_folders_dropped);
        merge_map(&mut o.kind_folder_roles, &publisher.kind_folder_roles);
        merge_map(&mut o.pack_kind, &publisher.pack_kind);
        merge_map(&mut o.kind_tokens, &publisher.kind_tokens);
        merge_map(&mut o.pack_force, &publisher.pack_force);
        merge_map(&mut o.folder_force, &publisher.folder_force);
        o.tile_sizes.extend(publisher.tile_sizes.iter().copied());
        append(&mut o.excluded_names, &publisher.excluded_names);
        append(&mut o.excluded_exts, &publisher.excluded_exts);
        o
    }

    /// The embedded rule packs' classification for `publisher` (default alone for "default"),
    /// or the files in `rules_dir` when given (same override rule as `RulePacks::load_dir`).
    pub fn resolve(
        publisher: &str,
        rules_dir: Option<&std::path::Path>,
    ) -> Result<ClassRules, CoreError> {
        let mut found: BTreeMap<String, ClassRules> = BTreeMap::new();
        for (label, text) in crate::rules::EMBEDDED_SOURCES {
            let name = pack_name(label, text)?;
            found.insert(name, ClassRules::parse(label, text)?);
        }
        if let Some(dir) = rules_dir {
            let mut names: Vec<_> = std::fs::read_dir(dir)?
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                        e.eq_ignore_ascii_case("yaml") || e.eq_ignore_ascii_case("yml")
                    })
                })
                .collect();
            names.sort();
            for p in names {
                let label = p.display().to_string();
                if std::fs::metadata(&p)?.len() > MAX_PACK_BYTES {
                    return Err(yaml_err(&label, "rule pack larger than 1 MiB"));
                }
                let text = std::fs::read_to_string(&p)?;
                let name = pack_name(&label, &text)?;
                found.insert(name, ClassRules::parse(&label, &text)?);
            }
        }
        let default = found.get("default").cloned().unwrap_or_default();
        match found.get(publisher) {
            _ if publisher == "default" => Ok(default),
            Some(p) => Ok(default.extended_by(p)),
            None => Err(CoreError::invalid(format!(
                "unknown rule pack {:?}",
                publisher.chars().take(64).collect::<String>()
            ))),
        }
    }

    /// Check every category / kind / facet value against the taxonomy; returns problems.
    pub fn validate(&self, taxonomy: &crate::search::lists::Taxonomy) -> Vec<String> {
        let mut out = Vec::new();
        let cat_ok = |c: &str| taxonomy.categories.iter().any(|x| x.name == c);
        let kind_ok = |k: &str| taxonomy.kinds.iter().any(|x| x.name == k);
        let cat = |what: &str, key: &str, c: &str, out: &mut Vec<String>| {
            if !cat_ok(c) {
                out.push(format!("{what} {key:?}: {c:?} is not a taxonomy category"));
            }
        };
        for (dom, cats) in &self.dictionary {
            if dom != "visual" && dom != "audio" {
                out.push(format!("dictionary: unknown domain {dom:?}"));
            }
            let mut seen: BTreeMap<&str, &str> = BTreeMap::new();
            for (c, toks) in cats {
                cat("dictionary", dom, c, &mut out);
                for t in toks {
                    if let Some(prev) = seen.insert(t, c) {
                        if prev != c {
                            out.push(format!(
                                "dictionary.{dom}: token {t:?} under {prev} and {c}"
                            ));
                        }
                    }
                }
            }
        }
        for (k, c) in &self.head_last {
            cat("head_last", k, c, &mut out);
        }
        for (k, c) in &self.head_first {
            cat("head_first", k, c, &mut out);
        }
        for (k, c) in &self.phrases {
            cat("phrases", k, c, &mut out);
        }
        for (kind, m) in &self.by_kind {
            if !kind_ok(kind) {
                out.push(format!("by_kind: {kind:?} is not a taxonomy kind"));
            }
            for (t, c) in m {
                cat("by_kind", t, c, &mut out);
            }
        }
        for (k, c) in &self.folder_roles {
            cat("folder_roles", k, c, &mut out);
        }
        for (k, c) in &self.pack_roles {
            cat("pack_roles", k, c, &mut out);
        }
        for (k, c) in &self.folder_force {
            cat("folder_force", k, c, &mut out);
        }
        for (k, c) in &self.pack_force {
            cat("pack_force", k, c, &mut out);
        }
        for (k, m) in self
            .dictionary_overrides
            .iter()
            .chain(&self.head_first_pack)
        {
            for (t, c) in m {
                cat(
                    "dictionary_overrides/head_first_pack",
                    &format!("{k}/{t}"),
                    c,
                    &mut out,
                );
            }
        }
        for (what, m) in [
            ("kind_folder_roles", &self.kind_folder_roles),
            ("pack_kind", &self.pack_kind),
            ("kind_tokens", &self.kind_tokens),
        ] {
            for (k, v) in m {
                if !kind_ok(v) {
                    out.push(format!("{what} {k:?}: {v:?} is not a taxonomy kind"));
                }
            }
        }
        let facet_ok = |name: &str, v: &str| match taxonomy.facets.iter().find(|f| f.name == name) {
            None => false,
            Some(f) if f.values.is_empty() => true,
            Some(f) => facet_value_in(&f.values, v),
        };
        for (k, v) in &self.pack_theme {
            if !facet_ok("theme", v) {
                out.push(format!("pack_theme {k:?}: {v:?} is not a theme value"));
            }
        }
        for (k, v) in &self.style_folders {
            if !facet_ok("style", v) {
                out.push(format!("style_folders {k:?}: {v:?} is not a style value"));
            }
        }
        for c in &self.colours {
            if !facet_ok("colour", c) {
                out.push(format!("colours: {c:?} is not a colour value"));
            }
        }
        for (a, c) in &self.colour_aliases {
            if !facet_ok("colour", c) {
                out.push(format!("colour_aliases {a:?}: {c:?} is not a colour value"));
            }
        }
        out
    }
}

/// `value` is in an enum vocabulary; the literal `colorN` stands for `color1`, `color2`, ...
pub(crate) fn facet_value_in(vocab: &[String], value: &str) -> bool {
    vocab.iter().any(|v| {
        v == value
            || (v.ends_with('N')
                && value
                    .strip_prefix(&v[..v.len() - 1])
                    .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())))
    })
}

fn pack_name(label: &str, text: &str) -> Result<String, CoreError> {
    let v: serde_json::Value = serde_saphyr::from_str(text).map_err(|e| yaml_err(label, e))?;
    v.get("publisher")
        .and_then(|p| p.as_str())
        .map(str::to_owned)
        .ok_or_else(|| yaml_err(label, "missing publisher"))
}
