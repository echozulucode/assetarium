//! Rule packs (`$rules: 1`), embedded with include_str!. Owner: WP-13. Contract: implementation-plan §5.2.

use std::collections::BTreeMap;
use std::path::Path;

use globset::{Glob, GlobBuilder, GlobMatcher, GlobSet, GlobSetBuilder};
use serde::{Deserialize, Serialize};

use crate::error::CoreError;
use crate::relpath::RelPath;
use crate::types::{FormatId, Media};

const DEFAULT_YAML: &str = include_str!("../../../rules/default.yaml");
const KAYKIT_YAML: &str = include_str!("../../../rules/kaykit.yaml");
const KENNEY_YAML: &str = include_str!("../../../rules/kenney.yaml");
const LIMEZU_YAML: &str = include_str!("../../../rules/limezu.yaml");

/// The embedded rule-pack files: `(label, text)`. The default pack comes first.
pub(crate) const EMBEDDED_SOURCES: [(&str, &str); 4] = [
    ("rules/default.yaml", DEFAULT_YAML),
    ("rules/kaykit.yaml", KAYKIT_YAML),
    ("rules/kenney.yaml", KENNEY_YAML),
    ("rules/limezu.yaml", LIMEZU_YAML),
];
const MAX_PACK_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct RawCompanion {
    rep: String,
    files: String,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Family {
    #[serde(default)]
    pub strip_suffix_tokens: Vec<String>,
    #[serde(default)]
    pub colour_folders: Vec<String>,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
struct RawGrouping {
    #[serde(default)]
    format_dirs: Vec<String>,
    /// Optional (v5b): format folder (lower case) -> `FormatId`, for folders whose whitespace-free
    /// name is not the id (`"glb format"` -> `glb`). Serialized only when present, so the digest
    /// of a pack without it does not change.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    format_dir_ids: BTreeMap<String, String>,
    #[serde(default)]
    extensions: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    companions: Vec<RawCompanion>,
    #[serde(default)]
    standalone_overrides: Vec<String>,
    #[serde(default)]
    family: Option<Family>,
}

/// Unknown keys (notably `classification`, Phase 5) are ignored.
#[derive(Clone, Debug, Deserialize, Serialize)]
struct RawPack {
    #[serde(rename = "$rules")]
    rules: u32,
    publisher: String,
    #[serde(default)]
    grouping: RawGrouping,
}

/// One `via: rule` pair: `rep` globs the representation's `RelPath`, `files` globs a path
/// relative to that representation's folder.
#[derive(Clone, Debug)]
pub struct CompanionRule {
    rep: GlobMatcher,
    files: GlobMatcher,
}

impl CompanionRule {
    pub fn matches_rep(&self, path: &RelPath) -> bool {
        self.rep.is_match(path.as_str())
    }
    /// `rel` is the candidate's path relative to the representation's folder.
    pub fn matches_file(&self, rel: &str) -> bool {
        self.files.is_match(rel)
    }
}

#[derive(Clone, Debug)]
pub struct RulePack {
    pub publisher: String,
    format_dirs: Vec<String>,
    format_dir_ids: BTreeMap<String, FormatId>,
    extensions: BTreeMap<String, Media>,
    companions: Vec<CompanionRule>,
    standalone: GlobSet,
    family: Option<Family>,
    raw: RawPack,
}

fn yaml_err(file: &str, msg: impl ToString) -> CoreError {
    CoreError::Yaml {
        file: file.to_owned(),
        msg: msg.to_string(),
    }
}

fn glob(file: &str, pat: &str) -> Result<Glob, CoreError> {
    GlobBuilder::new(pat)
        .case_insensitive(true)
        .literal_separator(true)
        .build()
        .map_err(|e| yaml_err(file, format!("bad glob {pat:?}: {e}")))
}

fn media_by_name(name: &str) -> Option<Media> {
    Some(match name {
        "model" => Media::Model,
        "image" => Media::Image,
        "audio" => Media::Audio,
        "font" => Media::Font,
        "source" => Media::Source,
        "document" => Media::Document,
        "archive" => Media::Archive,
        _ => return None,
    })
}

/// Built-in format folder: `^(fbx\s*\(unity\)|fbx|gltf|obj)$`, case-insensitive.
fn builtin_format_dir(seg: &str) -> Option<&'static str> {
    let l = seg.to_lowercase();
    match l.as_str() {
        "fbx" => Some("fbx"),
        "gltf" => Some("gltf"),
        "obj" => Some("obj"),
        _ => {
            let rest = l.strip_prefix("fbx")?;
            (rest.trim_start() == "(unity)").then_some("fbx-unity")
        }
    }
}

impl RulePack {
    pub fn parse(file: &str, text: &str) -> Result<Self, CoreError> {
        let raw: RawPack = serde_saphyr::from_str(text).map_err(|e| yaml_err(file, e))?;
        Self::compile(file, raw)
    }

    fn compile(file: &str, raw: RawPack) -> Result<Self, CoreError> {
        if raw.rules != 1 {
            return Err(yaml_err(
                file,
                format!("unsupported $rules version {} (supported: 1)", raw.rules),
            ));
        }
        let g = &raw.grouping;
        let mut format_dir_ids = BTreeMap::new();
        for (dir, id) in &g.format_dir_ids {
            let id: FormatId = id.parse().map_err(|_| {
                yaml_err(
                    file,
                    format!("format_dir_ids: {id:?} is not a valid format id"),
                )
            })?;
            format_dir_ids.insert(dir.to_lowercase(), id);
        }
        let mut extensions = BTreeMap::new();
        for (name, exts) in &g.extensions {
            let Some(media) = media_by_name(name) else {
                continue; // unknown media names are ignored, like unknown classification
            };
            for e in exts {
                extensions.insert(e.trim_start_matches('.').to_lowercase(), media);
            }
        }
        let mut companions = Vec::new();
        for c in &g.companions {
            companions.push(CompanionRule {
                rep: glob(file, &c.rep)?.compile_matcher(),
                files: glob(file, &c.files)?.compile_matcher(),
            });
        }
        let mut sb = GlobSetBuilder::new();
        for p in &g.standalone_overrides {
            sb.add(glob(file, p)?);
        }
        let standalone = sb.build().map_err(|e| yaml_err(file, e))?;
        Ok(Self {
            publisher: raw.publisher.clone(),
            format_dirs: g.format_dirs.iter().map(|s| s.to_lowercase()).collect(),
            format_dir_ids,
            extensions,
            companions,
            standalone,
            family: g.family.clone(),
            raw,
        })
    }

    pub fn default_pack() -> Self {
        Self::parse("rules/default.yaml", DEFAULT_YAML)
            .expect("embedded default rule pack is valid")
    }

    /// `publisher` extends `self`: lists are concatenated, `self` first.
    pub fn extended_by(&self, publisher: &RulePack) -> Result<RulePack, CoreError> {
        let mut raw = publisher.raw.clone();
        let base = &self.raw.grouping;
        let g = &mut raw.grouping;
        let mut fd = base.format_dirs.clone();
        fd.append(&mut g.format_dirs);
        g.format_dirs = fd;
        let mut ids = base.format_dir_ids.clone();
        ids.append(&mut g.format_dir_ids); // the publisher wins per key
        g.format_dir_ids = ids;
        for (k, v) in &base.extensions {
            let mut all = v.clone();
            all.extend(g.extensions.remove(k).unwrap_or_default());
            g.extensions.insert(k.clone(), all);
        }
        let mut cs = base.companions.clone();
        cs.append(&mut g.companions);
        g.companions = cs;
        let mut so = base.standalone_overrides.clone();
        so.append(&mut g.standalone_overrides);
        g.standalone_overrides = so;
        if g.family.is_none() {
            g.family = base.family.clone();
        }
        Self::compile(&publisher.publisher, raw)
    }

    /// Format of a non-final path segment, if it is a format folder (built-in or listed).
    /// Built-ins give `fbx`, `fbx-unity`, `gltf`, `obj`; a folder in `format_dir_ids` gives its
    /// mapped id; other listed folders give their lowercased name with whitespace removed (when
    /// that is a valid `FormatId`).
    pub fn format_dir(&self, seg: &str) -> Option<FormatId> {
        if let Some(b) = builtin_format_dir(seg) {
            return b.parse().ok();
        }
        let l = seg.to_lowercase();
        if let Some(id) = self.format_dir_ids.get(&l) {
            return Some(id.clone());
        }
        if self.format_dirs.contains(&l) {
            let id: String = l.chars().filter(|c| !c.is_whitespace()).collect();
            return id.parse().ok();
        }
        None
    }

    /// Media claimed by this pack for an extension the built-in table calls `other`.
    pub fn extra_media(&self, ext: &str) -> Option<Media> {
        self.extensions.get(ext).copied()
    }

    pub fn companion_rules(&self) -> &[CompanionRule] {
        &self.companions
    }

    pub fn is_standalone_override(&self, path: &RelPath) -> bool {
        self.standalone.is_match(path.as_str())
    }

    pub fn family(&self) -> Option<&Family> {
        self.family.as_ref()
    }

    /// Digest of the effective grouping rules (contract v4 §18.7, report input `rules`): BLAKE3 of
    /// the compact JSON of the merged `$rules` document (publisher, then grouping keys in declared
    /// order, lists in their merged order). Unknown YAML keys, comments and layout do not count;
    /// any change that can change grouping does.
    pub fn digest(&self) -> crate::types::BlobHash {
        let json = serde_json::to_vec(&self.raw).expect("rule pack serializes");
        crate::types::BlobHash::of(&json)
    }
}

/// The embedded packs plus any loaded from a directory (a loaded pack replaces an embedded one
/// of the same `publisher`).
#[derive(Clone, Debug)]
pub struct RulePacks {
    packs: BTreeMap<String, RulePack>,
}

impl RulePacks {
    pub fn embedded() -> Self {
        let mut packs = BTreeMap::new();
        for (name, text) in EMBEDDED_SOURCES {
            let p = RulePack::parse(name, text).expect("embedded rule pack is valid");
            packs.insert(p.publisher.clone(), p);
        }
        Self { packs }
    }

    /// Load every `*.yaml` / `*.yml` file in `dir`, in file-name order. Returns how many loaded.
    pub fn load_dir(&mut self, dir: &Path) -> Result<usize, CoreError> {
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
        let mut n = 0;
        for p in names {
            let label = p.display().to_string();
            if std::fs::metadata(&p)?.len() > MAX_PACK_BYTES {
                return Err(yaml_err(&label, "rule pack larger than 1 MiB"));
            }
            let text = std::fs::read_to_string(&p)?;
            let pack = RulePack::parse(&label, &text)?;
            self.packs.insert(pack.publisher.clone(), pack);
            n += 1;
        }
        Ok(n)
    }

    pub fn get(&self, publisher: &str) -> Option<&RulePack> {
        self.packs.get(publisher)
    }

    /// The default pack extended by `publisher`'s pack. `"default"` is the default pack alone; any
    /// other name that no loaded pack has is refused (`CoreError::Invalid`), not silently defaulted.
    pub fn resolve(&self, publisher: &str) -> Result<RulePack, CoreError> {
        let default = self
            .packs
            .get("default")
            .cloned()
            .unwrap_or_else(RulePack::default_pack);
        match self.packs.get(publisher) {
            Some(p) if p.publisher != "default" => default.extended_by(p),
            Some(_) => Ok(default),
            None if publisher == "default" => Ok(default),
            None => Err(CoreError::invalid(format!(
                "unknown rule pack {:?}",
                publisher.chars().take(64).collect::<String>()
            ))),
        }
    }
}
