//! Tier-2 rules engine (§19.4.3): S4 `Rules.category`, `tokenize`, `resolve` ported to Rust,
//! with the plan §5 precedence: multi-word phrases, then the head noun, then single tokens, then
//! folder roles; a name token always beats a folder role. Owner: WP-51.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use regex::Regex;

use super::schema::ClassRules;
use super::Label;
use crate::facts::IndexFacts;
use crate::search::lists::Taxonomy;
use crate::search::related::family_key as related_family_key;

/// Tokens of a name after the stop list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tokens {
    pub content: Vec<String>,
    pub colours: Vec<String>,
    pub variants: Vec<String>,
}

/// What the engine sees of one asset. All strings are untrusted publisher data.
#[derive(Clone, Debug)]
pub struct Unit<'a> {
    pub asset: &'a str,
    pub name: &'a str,
    pub media: &'a str,
    /// Tier-0 kind from the index (media, or `animation`, or `sheet` from facts).
    pub tier0_kind: &'a str,
    /// Top folder of the sub-pack (the "pack" of S4 regex keys).
    pub subpack_folder: &'a str,
    /// Folders between the sub-pack folder and the file, format folders removed.
    pub folders: Vec<&'a str>,
    pub ext: Option<&'a str>,
    pub facts: Option<&'a IndexFacts>,
    pub blob: Option<&'a str>,
}

/// Kinds that have no category: units of these kinds are kind-only (S4), outside the denominators.
const KIND_ONLY: &[&str] = &[
    "sheet", "texture", "font", "source", "document", "archive", "other",
];

/// Compiled `regex -> value` table. The rule-pack maps are `BTreeMap`s, so the keys are in sorted
/// order and the first matching key wins; this is deterministic and documented behaviour
/// (lead ruling, WP-52). Keys that must beat each other should be written as one alternation.
type RegexTable = Vec<(Regex, String)>;
/// Ordered `regex -> (token -> category)` table.
type RegexMaps = Vec<(Regex, BTreeMap<String, String>)>;

fn re(what: &str, pat: &str, anchor_start: bool) -> Result<Regex, crate::CoreError> {
    let src = if anchor_start {
        format!("^(?:{pat})")
    } else {
        pat.to_owned()
    };
    regex::RegexBuilder::new(&src)
        .size_limit(1 << 20)
        .build()
        .map_err(|e| crate::CoreError::Yaml {
            file: "rules".into(),
            msg: format!("{what}: bad regex {pat:?}: {e}"),
        })
}

fn table(what: &str, m: &BTreeMap<String, String>) -> Result<RegexTable, crate::CoreError> {
    m.iter()
        .map(|(k, v)| Ok((re(what, k, false)?, v.clone())))
        .collect()
}

fn first<'a>(t: &'a RegexTable, text: &str) -> Option<&'a str> {
    t.iter()
        .find(|(r, _)| r.is_match(text))
        .map(|(_, v)| v.as_str())
}

/// S4 `resolve`: `(value, confidence, rule id)`; `None` value when there is no evidence.
type Resolved = (Option<String>, f32, String);

fn resolve(
    hits: &[(String, String)],
    roles: &[(String, String)],
    mixed: &HashSet<String>,
) -> Resolved {
    let vals: BTreeSet<&str> = hits.iter().map(|(_, v)| v.as_str()).collect();
    if vals.len() == 1 {
        let toks: BTreeSet<&str> = hits.iter().map(|(t, _)| t.as_str()).collect();
        let toks: Vec<&str> = toks.into_iter().collect();
        return (
            Some(hits[0].1.clone()),
            0.9,
            format!("dict:{}", toks.join(",")),
        );
    }
    if vals.len() > 1 {
        let v: Vec<&str> = vals.into_iter().collect();
        return (
            Some(hits[0].1.clone()),
            0.5,
            format!("conflict:{}", v.join(",")),
        );
    }
    if !roles.is_empty() {
        let rv: BTreeSet<&str> = roles.iter().map(|(v, _)| v.as_str()).collect();
        if rv.len() == 1 {
            let srcs: BTreeSet<&str> = roles
                .iter()
                .filter(|(_, s)| {
                    !mixed.contains(&s.split_once(':').map_or(s.as_str(), |x| x.1).to_lowercase())
                })
                .map(|(_, s)| s.split(':').next().unwrap_or(""))
                .collect();
            let conf = if srcs.len() >= 2 { 0.9 } else { 0.7 };
            let all: BTreeSet<&str> = roles.iter().map(|(_, s)| s.as_str()).collect();
            let all: Vec<&str> = all.into_iter().collect();
            return (
                Some(roles[0].0.clone()),
                conf,
                format!("role:{}", all.join("+")),
            );
        }
        let v: Vec<&str> = rv.into_iter().collect();
        return (
            Some(roles[0].0.clone()),
            0.5,
            format!("roleconflict:{}", v.join(",")),
        );
    }
    (None, 0.0, String::new())
}

/// Compiled rules (regexes built once per run).
pub struct Engine {
    rules: ClassRules,
    stop: HashSet<String>,
    stop_re: Vec<Regex>,
    variant_words: HashSet<String>,
    colours: HashSet<String>,
    visual: HashMap<String, String>,
    audio: HashMap<String, String>,
    pack_roles: RegexTable,
    pack_theme: RegexTable,
    pack_kind: RegexTable,
    pack_force: RegexTable,
    style_folders: RegexTable,
    dict_overrides: RegexMaps,
    head_first_pack: RegexMaps,
    ground_packs: Option<Regex>,
    mixed: HashSet<String>,
    ground_folders: HashSet<String>,
    colour_folders: HashSet<String>,
    excluded_names: HashSet<String>,
    excluded_exts: HashSet<String>,
    /// Category -> kinds it allows (taxonomy).
    allowed: HashMap<String, HashSet<String>>,
    /// Kind -> media (taxonomy).
    kind_media: HashMap<String, String>,
    re_camel1: Regex,
    re_camel2: Regex,
    re_split: Regex,
    re_size: Regex,
    re_colorn: Regex,
    re_alpha_digits: Regex,
    re_digits_alpha: Regex,
}

impl Engine {
    pub fn new(rules: &ClassRules, taxonomy: &Taxonomy) -> Result<Engine, crate::CoreError> {
        let mut stop_re = Vec::new();
        for r in &rules.stop_regex {
            stop_re.push(re("stop_regex", r, true)?);
        }
        let dict = |d: &str| -> HashMap<String, String> {
            let mut m = HashMap::new();
            if let Some(cats) = rules.dictionary.get(d) {
                for (c, toks) in cats {
                    for t in toks {
                        m.insert(t.clone(), c.clone());
                    }
                }
            }
            m
        };
        let regex_maps = |what: &str,
                          m: &BTreeMap<String, BTreeMap<String, String>>|
         -> Result<RegexMaps, crate::CoreError> {
            m.iter()
                .map(|(k, v)| Ok((re(what, k, false)?, v.clone())))
                .collect()
        };
        let lower =
            |v: &[String]| -> HashSet<String> { v.iter().map(|s| s.to_lowercase()).collect() };
        Ok(Engine {
            stop: rules.stop.iter().cloned().collect(),
            stop_re,
            variant_words: rules.variant_words.iter().cloned().collect(),
            colours: rules.colours.iter().cloned().collect(),
            visual: dict("visual"),
            audio: dict("audio"),
            pack_roles: table("pack_roles", &rules.pack_roles)?,
            pack_theme: table("pack_theme", &rules.pack_theme)?,
            pack_kind: table("pack_kind", &rules.pack_kind)?,
            pack_force: table("pack_force", &rules.pack_force)?,
            style_folders: table("style_folders", &rules.style_folders)?,
            dict_overrides: regex_maps("dictionary_overrides", &rules.dictionary_overrides)?,
            head_first_pack: regex_maps("head_first_pack", &rules.head_first_pack)?,
            ground_packs: match &rules.ground_packs {
                Some(p) => Some(re("ground_packs", p, false)?),
                None => None,
            },
            mixed: lower(&rules.mixed_folders),
            ground_folders: lower(&rules.ground_folders),
            colour_folders: lower(&rules.colour_folders),
            excluded_names: lower(&rules.excluded_names),
            excluded_exts: rules
                .excluded_exts
                .iter()
                .map(|s| s.trim_start_matches('.').to_lowercase())
                .collect(),
            allowed: taxonomy
                .categories
                .iter()
                .map(|c| (c.name.clone(), c.kinds.iter().cloned().collect()))
                .collect(),
            kind_media: taxonomy
                .kinds
                .iter()
                .map(|k| (k.name.clone(), k.media.clone()))
                .collect(),
            re_camel1: Regex::new(r"([a-z])([A-Z])").expect("static"),
            re_camel2: Regex::new(r"([A-Z]+)([A-Z][a-z])").expect("static"),
            re_split: Regex::new(r"[^A-Za-z0-9]+").expect("static"),
            re_size: Regex::new(r"^\d+(x\d+)+$").expect("static"),
            re_colorn: Regex::new(r"^color\d+$").expect("static"),
            re_alpha_digits: Regex::new(r"^([a-z]{3,})(\d+)$").expect("static"),
            re_digits_alpha: Regex::new(r"^(\d+)([a-z]{3,})$").expect("static"),
            rules: rules.clone(),
        })
    }

    /// S4 `tokenize` with this engine's lists.
    pub fn tokens(&self, name: &str) -> Tokens {
        let s = self.re_camel1.replace_all(name, "${1}_${2}");
        let s = self.re_camel2.replace_all(&s, "${1}_${2}");
        let mut raw: Vec<String> = Vec::new();
        for t in self.re_split.split(&s) {
            if t.is_empty() {
                continue;
            }
            let t = t.to_lowercase();
            if self.re_size.is_match(&t) || self.re_colorn.is_match(&t) {
                raw.push(t);
                continue;
            }
            if let Some(c) = self
                .re_alpha_digits
                .captures(&t)
                .or_else(|| self.re_digits_alpha.captures(&t))
            {
                raw.push(c[1].to_owned());
                raw.push(c[2].to_owned());
                continue;
            }
            raw.push(t);
        }
        let mut out = Tokens::default();
        for t in raw {
            if self.stop.contains(&t) || self.stop_re.iter().any(|r| r.is_match(&t)) {
                continue;
            }
            let t = self.rules.colour_aliases.get(&t).cloned().unwrap_or(t);
            if self.colours.contains(&t) || self.re_colorn.is_match(&t) {
                out.colours.push(t);
            } else if t.bytes().all(|b| b.is_ascii_digit())
                || t.chars().count() == 1
                || self.variant_words.contains(&t)
                || self.re_size.is_match(&t)
            {
                out.variants.push(t);
            } else {
                out.content.push(t);
            }
        }
        out
    }

    fn media_of_kind(&self, kind: &str) -> Option<&str> {
        self.kind_media.get(kind).map(String::as_str)
    }

    /// Kind refinement of an unrefined image (`image` -> sprite / tile / ui / icon / ...), only
    /// within the image media. `(kind, confidence, rule)`. An image no rule refines is a `sprite`
    /// at 0.7 (S4's `group_kind` default, an engine default and not a schema key).
    fn refine_kind(&self, unit: &Unit<'_>, tk: &Tokens) -> Option<(String, f32, String)> {
        if unit.media != "image" || unit.tier0_kind != "image" {
            return None;
        }
        let r = &self.rules;
        let hits: Vec<(String, String)> = tk
            .content
            .iter()
            .chain(&tk.variants)
            .filter_map(|t| r.kind_tokens.get(t).map(|k| (t.clone(), k.clone())))
            .collect();
        let mut roles: Vec<(String, String)> = Vec::new();
        let by_folder = unit
            .folders
            .iter()
            .rev()
            .chain(std::iter::once(&unit.subpack_folder))
            .find_map(|f| {
                r.kind_folder_roles
                    .get(&f.to_lowercase())
                    .map(|k| (k.clone(), format!("folder:{}", f.to_lowercase())))
            });
        roles.extend(by_folder);
        if let Some(k) = first(&self.pack_kind, unit.subpack_folder) {
            roles.push((k.to_owned(), "pack".to_owned()));
        }
        let (k, conf, rule) = resolve(&hits, &roles, &HashSet::new());
        match k {
            Some(k) if conf >= 0.7 && k != "image" && self.media_of_kind(&k) == Some("image") => {
                Some((k, conf, rule))
            }
            _ => Some(("sprite".to_owned(), 0.7, "default:sprite".to_owned())),
        }
    }

    /// One label. Never fails: an asset nothing matches gets `conf` 0 and no category.
    /// `provisional` is true when the category came from a folder or pack role alone.
    pub fn classify(&self, unit: &Unit<'_>) -> Label {
        let tk = self.tokens(unit.name);
        let mut label = Label {
            a: unit.asset.to_owned(),
            blob: unit.blob.map(str::to_owned),
            family: Some(related_family_key(unit.name, None)),
            ..Label::default()
        };
        let refined = self.refine_kind(unit, &tk);
        let kind: String = refined
            .as_ref()
            .map_or_else(|| unit.tier0_kind.to_owned(), |r| r.0.clone());
        let kind_conf = refined.as_ref().map_or(1.0, |r| r.1);
        label.kind = refined.as_ref().map(|r| r.0.clone());
        if KIND_ONLY.contains(&kind.as_str()) {
            label.rule = Some(format!("kind-only:{kind}"));
            label.facets = self.facets(unit, &tk);
            return label;
        }
        let (cat, cat_conf, mut rule, hit_tokens) = self.category(unit, &kind, &tk);
        label.facets = self.facets(unit, &tk);
        label.tags = hit_tokens
            .iter()
            .filter_map(|t| super::overlay::normalize_tag(t))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect();
        let Some(cat) = cat else {
            label.conf = 0.0;
            return label;
        };
        let mut cat_conf = cat_conf;
        let compat = if kind == "image" {
            "sprite"
        } else {
            kind.as_str()
        };
        if let Some(ok) = self.allowed.get(&cat) {
            if !ok.contains(compat) {
                cat_conf = cat_conf.min(0.5);
                rule.push_str("|kind-mismatch");
            }
        }
        label.provisional = rule.starts_with("role:")
            || rule.starts_with("force:")
            || rule.starts_with("roleconflict:");
        label.conf = kind_conf.min(cat_conf);
        label.category = Some(cat);
        label.rule = Some(rule);
        label
    }

    /// S4 `Rules.category`: `(category, conf, rule, matched whole tokens)`.
    fn category(
        &self,
        unit: &Unit<'_>,
        kind: &str,
        tk: &Tokens,
    ) -> (Option<String>, f32, String, Vec<String>) {
        let r = &self.rules;
        let low: Vec<String> = unit.folders.iter().map(|f| f.to_lowercase()).collect();
        let pack = unit.subpack_folder;
        if let Some(c) = first(&self.pack_force, pack) {
            return (Some(c.to_owned()), 0.7, "force:pack".into(), vec![]);
        }
        for f in &low {
            if let Some(c) = r.folder_force.get(f) {
                return (Some(c.clone()), 0.7, format!("force:folder:{f}"), vec![]);
            }
        }
        let content = &tk.content;
        if let Some(last) = content.last() {
            if let Some(c) = r.head_last.get(last) {
                return (
                    Some(c.clone()),
                    0.9,
                    format!("headlast:{last}"),
                    vec![last.clone()],
                );
            }
        }
        if let Some(first_tok) = content.first() {
            let mut hf = r.head_first.clone();
            for (rx, tab) in &self.head_first_pack {
                if rx.is_match(pack) {
                    hf.extend(tab.clone());
                }
            }
            if let Some(c) = hf.get(first_tok) {
                return (
                    Some(c.clone()),
                    0.9,
                    format!("headfirst:{first_tok}"),
                    vec![first_tok.clone()],
                );
            }
        }
        // dictionary for the domain, with pack / folder overrides, per-kind overlay, ground context
        let mut d: HashMap<&str, &str> = if unit.media == "audio" {
            &self.audio
        } else {
            &self.visual
        }
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
        for (rx, tab) in &self.dict_overrides {
            if rx.is_match(pack) || unit.folders.iter().any(|f| rx.is_match(f)) {
                d.extend(tab.iter().map(|(k, v)| (k.as_str(), v.as_str())));
            }
        }
        if let Some(tab) = r.by_kind.get(kind) {
            d.extend(tab.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        }
        let ground = kind == "tile"
            || low.iter().any(|f| self.ground_folders.contains(f))
            || self.ground_packs.as_ref().is_some_and(|g| g.is_match(pack));
        if ground {
            for t in &r.ground_tokens {
                d.insert(t.as_str(), "terrain");
            }
        }
        let mut hits: Vec<(String, String)> = Vec::new();
        let mut i = 0;
        while i < content.len() {
            if i + 1 < content.len() {
                let key = format!("{} {}", content[i], content[i + 1]);
                if let Some(c) = r.phrases.get(&key) {
                    hits.push((format!("{}_{}", content[i], content[i + 1]), c.clone()));
                    i += 2;
                    continue;
                }
            }
            if let Some(c) = d.get(content[i].as_str()) {
                hits.push((content[i].clone(), (*c).to_owned()));
            }
            i += 1;
        }
        // roles: deepest folder with a role, then the pack role, then facts
        let mut roles: Vec<(String, String)> = Vec::new();
        if let Some((f, c)) = low
            .iter()
            .rev()
            .find_map(|f| r.folder_roles.get(f).map(|c| (f, c)))
        {
            roles.push((c.clone(), format!("folder:{f}")));
        }
        if let Some(c) = first(&self.pack_roles, pack) {
            roles.push((c.to_owned(), "pack".to_owned()));
        }
        if let Some((c, _)) = roles.first().cloned() {
            let rigged = unit.facts.is_some_and(|f| f.rig.is_some());
            if (c == "character" || c == "creature") && rigged && unit.tier0_kind == "model" {
                roles.push((c.clone(), "fact:skin".into()));
            }
            if c == "character" && unit.tier0_kind == "animation" {
                roles.push((c, "fact:anim".into()));
            }
        }
        let toks: Vec<String> = hits.iter().map(|(t, _)| t.clone()).collect();
        let (cat, conf, rule) = resolve(&hits, &roles, &self.mixed);
        (cat, conf, rule, toks)
    }

    fn facets(&self, unit: &Unit<'_>, tk: &Tokens) -> BTreeMap<String, String> {
        let mut f = BTreeMap::new();
        if let Some(t) = first(&self.pack_theme, unit.subpack_folder) {
            f.insert("theme".to_owned(), t.to_owned());
        }
        let folder_colour = unit
            .folders
            .iter()
            .map(|x| x.to_lowercase())
            .find(|x| self.colour_folders.contains(x));
        let colour = tk.colours.first().cloned().or_else(|| {
            folder_colour.map(|c| self.rules.colour_aliases.get(&c).cloned().unwrap_or(c))
        });
        if let Some(c) = colour {
            f.insert("colour".to_owned(), c);
        }
        for fo in unit.folders.iter().rev() {
            if let Some(s) = first(&self.style_folders, fo) {
                f.insert("style".to_owned(), s.to_owned());
                break;
            }
        }
        if !tk.variants.is_empty() {
            f.insert("variant".to_owned(), tk.variants.join("_"));
        }
        f
    }

    /// `true` when the rule pack excludes the asset from classification (`excluded_names`,
    /// `excluded_exts`): it keeps its Tier-0 kind and gets no rules line.
    pub fn excluded(&self, unit: &Unit<'_>) -> bool {
        self.excluded_names.contains(&unit.name.to_lowercase())
            || unit.ext.is_some_and(|e| {
                self.excluded_exts
                    .contains(&e.trim_start_matches('.').to_lowercase())
            })
    }

    /// Colour-folder names of this pack (lower case), for callers that build `Unit::folders`.
    #[allow(dead_code)]
    pub(crate) fn colour_folders(&self) -> &HashSet<String> {
        &self.colour_folders
    }
}

/// S4 `tokenize` with the rules' own lists (builds a throwaway engine-free tokenizer).
pub fn tokenize(rules: &ClassRules, name: &str) -> Tokens {
    match Engine::new(rules, &Taxonomy::v1()) {
        Ok(e) => e.tokens(name),
        Err(_) => Tokens::default(),
    }
}
