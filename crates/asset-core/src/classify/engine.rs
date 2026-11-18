//! Tier-2 rules engine (§19.4.3): S4 `Rules.category`, `tokenize`, `resolve` ported to Rust,
//! with the plan §5 precedence: multi-word phrases, then the head noun, then single tokens, then
//! folder roles; a name token always beats a folder role. Owner: WP-51.

use super::schema::ClassRules;
use super::Label;
use crate::facts::IndexFacts;
use crate::search::lists::Taxonomy;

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

/// S4 `tokenize`: camelCase and digit splits, stop list, colour aliases, variants.
pub fn tokenize(rules: &ClassRules, name: &str) -> Tokens {
    let _ = (rules, name);
    todo!("WP-51")
}

/// Compiled rules (regexes built once per run).
pub struct Engine {
    _private: (),
}

impl Engine {
    pub fn new(rules: &ClassRules, taxonomy: &Taxonomy) -> Result<Engine, crate::CoreError> {
        let _ = (rules, taxonomy);
        todo!("WP-51")
    }

    /// One label. Never fails: an asset nothing matches gets `conf` 0 and no category.
    /// `provisional` is true when the category came from a folder or pack role alone.
    pub fn classify(&self, unit: &Unit<'_>) -> Label {
        let _ = unit;
        todo!("WP-51")
    }

    /// `true` when the rule pack excludes the asset from classification (`excluded_names`,
    /// `excluded_exts`): it keeps its Tier-0 kind and gets no rules line.
    pub fn excluded(&self, unit: &Unit<'_>) -> bool {
        let _ = unit;
        todo!("WP-51")
    }
}
